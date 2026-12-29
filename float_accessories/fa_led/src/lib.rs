//! Decides what Float Accessories' lights show. ../../lib/led.lisp calls this once per
//! tick with the board's state, and passes on what changed to the LED strip library.

#![cfg_attr(target_os = "none", no_std)]

#[path = "../../../lib_esp_led_strip_rs/esp_led_strip/src/defs.rs"]
mod defs;
mod lights;

use core::ffi::c_void;
use lights::{Inputs, Lights, Output, Settings, FLOATS, INTS};
use vesc_express::{extensions, library_state, vesc, Error, LibInfo, Mutex, Value, Zeroed};

struct State {
    settings: Settings,
    lights: Lights,
    /// Time of the last tick
    ticked: u32,
}
// Safety: numbers, bools and options of numbers
unsafe impl Zeroed for State {}

library_state!(fn state() -> Mutex<State>);

/// (ext-fa-led-setup settings) -> t. Call after setting up the LED strip library, with
/// the values listed at lights::Settings.
fn setup(args: &[Value]) -> Result<(), Error> {
    let [list] = args else { return Err(Error::Type) };
    let mut state = state().lock();
    // Safety: i32 and then f32, of the same total size
    let words: &mut [u32; INTS + FLOATS] = unsafe { core::mem::transmute(&mut state.settings) };
    let mut list = *list;
    for (i, word) in words.iter_mut().enumerate() {
        if !list.is_cons() {
            return Err(Error::Type);
        }
        let value = list.car();
        *word = if i < INTS { value.i32() as u32 } else { value.f32().to_bits() };
        list = list.cdr();
    }
    state.lights.resend = true;
    Ok(())
}

/// (ext-fa-led-tick output fresh selected battery-fresh handtest charging
///     charger-just-plugged led-on highbeam-on state footpad saturation erpm pitch current
///     duty battery brightness brightness-idle brightness-status brightness-highbeam)
/// -> bits of what changed, as described at led-apply in led.lisp. led-on and highbeam-on
/// are 0 or 1, the flags before them nil or not.
fn tick(args: &[Value]) -> Result<Value, Error> {
    let args: &[Value; 21] = args.try_into().map_err(|_| Error::Type)?;
    let flag = |i: usize| args[i] != vesc().sym_nil;
    let mut ints = [0; 5];
    for (v, arg) in ints.iter_mut().zip(&args[7..]) {
        *v = arg.i32();
    }
    let mut floats = [0.0; 9];
    for (v, arg) in floats.iter_mut().zip(&args[12..]) {
        *v = arg.f32();
    }
    let [led_on, highbeam_on, state_id, footpad, saturation] = ints;
    let [erpm, pitch, current, duty, battery, riding_brightness, idle_brightness, status_brightness, highbeam_brightness] =
        floats;
    let mut input = Inputs {
        fresh: flag(1),
        selected: flag(2),
        battery_fresh: flag(3),
        handtest: flag(4),
        charging: flag(5),
        charger_just_plugged: flag(6),
        led_on: led_on == 1,
        highbeam_on: highbeam_on == 1,
        state: state_id,
        footpad,
        saturation,
        erpm,
        pitch,
        current,
        duty,
        battery,
        riding_brightness,
        idle_brightness,
        status_brightness,
        highbeam_brightness,
    };
    // Safety: the only array argument
    let output = unsafe { args[0].bytes_mut()? };
    if output.len() < size_of::<Output>() {
        return Err(Error::Type);
    }

    let mut state = state().lock();
    let state = &mut *state;
    let (dt, uptime) = unsafe {
        let dt = (vesc().timer_seconds_elapsed_since)(state.ticked);
        state.ticked = (vesc().timer_time_now)();
        (dt, (vesc().system_time)())
    };
    let lights = &mut state.lights;
    let changes = lights.tick(&state.settings, &mut input, dt, uptime);

    // In the chip's byte order
    // Safety: whole words without padding, and the size is checked above
    let words: &[u32; size_of::<Output>() / 4] = unsafe { core::mem::transmute(&lights.output) };
    for (out, word) in output.chunks_exact_mut(4).zip(words) {
        out.copy_from_slice(&word.to_ne_bytes());
    }
    Ok(Value::from_i(changes as i32))
}

extensions! {
    fn register() {
        c"ext-fa-led-setup" => setup,
        c"ext-fa-led-tick" => tick,
    }
}

extern "C" fn stop(arg: *mut c_void) {
    // Safety: the firmware passes the state from init, once, with extensions gone.
    unsafe { (*(arg as *const Mutex<State>)).free() };
}

#[cfg_attr(target_os = "none", no_mangle)]
#[cfg_attr(target_os = "none", link_section = ".init_fun")]
unsafe extern "C" fn init(info: *mut LibInfo) -> bool {
    if vesc().if_version != vesc_express::VERSION {
        return false;
    }
    let Some(state) = Mutex::<State>::new() else { return false };
    {
        let mut state = state.lock();
        state.ticked = (vesc().timer_time_now)();
        state.lights.face(1);
    }
    (*info).arg = state.as_ptr();
    (*info).stop = Some(stop);
    register();
    true
}

/// For the Lisp tests, which also link the config library
#[cfg(not(target_os = "none"))]
#[no_mangle]
unsafe extern "C" fn fa_led_init(info: *mut LibInfo) -> bool {
    init(info)
}
