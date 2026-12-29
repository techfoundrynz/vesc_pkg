// Copyright 2026 VESC project
//
// This file is part of the VESC firmware.
//
// The VESC firmware is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// The VESC firmware is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

//! ext-esp_led-*: segmented addressable-LED strip engine as a native library.
//!
//! Lisp sets segment and effect state; a render thread animates, applies brightness
//! and auto-white, and pushes pixels through the firmware's LED driver. The driver
//! sends one strip at a time, so a frame's wire time is the sum over the chains that
//! changed. That is the ceiling a high frame rate hits first.

#![cfg_attr(target_os = "none", no_std)]

mod defs;
mod effects;
mod strip;

use core::ffi::{c_int, c_uint, c_void};
use defs::{FX_CUSTOM, FX_SOLID, TYPE_WRGB};
use strip::{Chain, Frame, Segment, State, OVERLAYS, SEGMENTS};
use vesc_express::{extensions, library_state, vesc};
use vesc_express::{Buffer, Error, LibInfo, Mutex, Reply, Value};

type Done = Result<(), Error>;

library_state!(fn state() -> Mutex<State>);

// ---- Render thread ----------------------------------------------------------

/// A late frame advances the animation by the time it missed, up to this: a long
/// stall should resume it, not teleport it.
const CATCH_UP_MS: u32 = 250;

/// Animations advance by measured time, so they keep their speed at any frame rate
/// and when the loop falls behind.
extern "C" fn render_thread(arg: *mut c_void) {
    // Safety: stop() waits for this thread before freeing the state.
    let state = unsafe { &*(arg as *const Mutex<State>) };
    let v = vesc();
    let now = || unsafe { (v.system_time_ticks)() };
    let mut prev = now();

    while !unsafe { (v.should_terminate)() } {
        let start = now();
        let elapsed = start.wrapping_sub(prev).min(CATCH_UP_MS);
        prev = start;

        let (segments, chains, master) = {
            let mut st = state.lock();
            st.advance(elapsed);
            (st.segment_count as usize, st.chain_count as usize, st.master_cur)
        };

        for chain in 0..chains {
            // One lock per segment, so Lisp does not wait for the whole frame
            let mut drawn = false;
            for i in 0..segments {
                drawn |= state.lock().draw(i, chain, master);
            }
            if drawn {
                let frame = state.lock().finish(chain, elapsed);
                // Outside the lock: the driver can block on the previous frame
                if let Some(frame) = frame {
                    send(frame);
                }
            }
        }

        let frame_ms = state.lock().frame_ms as u32;
        let spent = now().wrapping_sub(start);
        // At least 1 ms, so a slow frame does not starve the other threads
        unsafe { (v.sleep_ms)(frame_ms.saturating_sub(spent).max(1)) };
    }
}

fn send(frame: Frame) {
    if let Some(update) = vesc().rgbled_update {
        unsafe { update(frame.pin as c_int, frame.data, frame.len) };
    }
}

fn release_pins<'a>(chains: impl Iterator<Item = &'a mut Chain>) {
    if let Some(deinit) = vesc().rgbled_deinit {
        chains.for_each(|c| unsafe { deinit(c.pin as c_int) });
    }
}

// ---- Commands ---------------------------------------------------------------

/// What a command accepts. Kept to one register.
#[derive(Clone, Copy)]
struct Takes {
    least: u8,
    most: u8,
    segment: bool, // the first is a segment index
    field: Field,  // for set()
}

const fn takes(least: u8, most: u8) -> Takes {
    Takes { least, most, segment: false, field: Field::None }
}

const fn on_segment(least: u8, most: u8) -> Takes {
    Takes { least, most, segment: true, field: Field::None }
}

/// What set() writes
#[derive(Clone, Copy, PartialEq)]
enum Field {
    None,
    Pixels, // not a field: the last argument is a list, not a number
    Palette,
    Brightness,
    Speed,
    Size,
    Cycle,
    Value,
    ColorFade,
    Color,
    On,
    Reverse,
    AutoWhite,
}

const MOST_ARGS: usize = 1 + OVERLAYS;

struct Call<'a> {
    st: &'a mut State,
    takes: Takes,
    count: usize,
    args: [Value; MOST_ARGS],
    ints: [i32; MOST_ARGS], // 0 when left out
}

impl Call<'_> {
    fn segment(&mut self) -> &mut Segment {
        // command() has checked the index
        &mut self.st.segments[self.ints[0] as usize % SEGMENTS]
    }
}

/// Check the arguments and run a command with the state locked. Shared by nearly every
/// extension, as the S3 has under 8 KB of executable RAM for the library.
#[inline(never)]
fn command(args: &[Value], takes: Takes, run: fn(&mut Call) -> Done) -> Value {
    let checked = || {
        if args.len() < takes.least as usize || args.len() > takes.most as usize {
            return Err(Error::Type);
        }
        let mut st = state().lock();
        let mut call = Call {
            st: &mut st,
            takes,
            count: args.len(),
            args: [Value(0); MOST_ARGS],
            ints: [0; MOST_ARGS],
        };
        for (i, (&arg, (to, int))) in
            args.iter().zip(call.args.iter_mut().zip(&mut call.ints)).enumerate()
        {
            *to = arg;
            if i < 2 || takes.field != Field::Pixels {
                if !arg.is_number() {
                    return Err(Error::Type);
                }
                *int = arg.i32();
            }
        }
        if takes.segment && !(0..SEGMENTS as i32).contains(&call.ints[0]) {
            return Err(Error::Type);
        }
        run(&mut call)
    };
    checked().reply()
}

// ---- Setup and shutdown -------------------------------------------------------

fn redefinable(st: &State) -> Done {
    if st.thread.is_null() {
        return Ok(());
    }
    Err(Error::eval(c"Stop with ext-esp_led-deinit before redefining segments"))
}

/// (ext-esp_led-seg-def i pin type len [offset] [timing]) - define segment i before
/// ext-esp_led-init. Segments on one pin form a chain; offset is the position in it.
/// Redefining resets everything about the segment.
fn seg_def(c: &mut Call) -> Done {
    let &mut Call { ints: [_, pin, kind, len, offset, timing, ..], .. } = c;
    if !(0..=255).contains(&pin)
        || !(0..=TYPE_WRGB as i32).contains(&kind)
        || !(1..=1024).contains(&len)
        || !(0..=1024).contains(&offset)
        || !(0..=4).contains(&timing)
    {
        return Err(Error::Type);
    }
    redefinable(c.st)?;
    let s = c.segment();
    s.reset();
    s.pin = pin as u8;
    s.kind = kind as u8;
    s.timing = timing as u8;
    s.len = len as u16;
    s.offset = offset as u16;
    Ok(())
}

/// (ext-esp_led-seg-overlay-def i idx0 idx1 ...) - up to 8 overlay positions for
/// segment i, before ext-esp_led-init. No positions clears the overlay.
fn seg_overlay_def(c: &mut Call) -> Done {
    if !c.segment().defined {
        return Err(Error::Type);
    }
    redefinable(c.st)?;
    let count = c.count - 1;
    let end = c.segment().len as i32 + count as i32;
    let positions = c.ints.iter().skip(1).take(count);
    if positions.clone().any(|p| !(0..end).contains(p)) {
        return Err(Error::r#type(c"Overlay index outside the strip"));
    }
    let s = &mut c.st.segments[c.ints[0] as usize % SEGMENTS];
    s.ov_count = count as u8;
    for (at, &p) in s.ov_idx.iter_mut().zip(positions) {
        *at = p as u8;
    }
    Ok(())
}

/// Group the first `n` segments into chains by pin.
fn build_chains(st: &mut State, n: usize) -> Done {
    let State { segments, chains, .. } = st;
    let mut count = 0;
    for s in segments.iter_mut().take(n) {
        let known = chains.iter_mut().take(count).enumerate().find(|(_, c)| c.pin == s.pin);
        if let Some((at, chain)) = known {
            if chain.colors != s.colors() {
                return Err(Error::eval(c"Segments on one pin must have the same color depth"));
            }
            if chain.timing != s.timing {
                return Err(Error::eval(c"Segments on one pin must have the same timing preset"));
            }
            chain.len = chain.len.max(s.end() as u16);
            s.chain = at as u8;
        } else if let Some(chain) = chains.get_mut(count) {
            chain.start(s, st.refresh_ms);
            s.chain = count as u8;
            count += 1;
        }
    }

    // Overlapping segments would silently overwrite each other
    for (k, a) in segments.iter().take(n).enumerate() {
        let overlaps = |b: &Segment| {
            a.pin == b.pin && (a.offset as u32) < b.end() && (b.offset as u32) < a.end()
        };
        if segments.iter().take(k).any(overlaps) {
            return Err(Error::eval(c"Segments on one pin overlap - check the offsets"));
        }
    }
    st.chain_count = count as u8;
    st.segment_count = n as u8;
    Ok(())
}

fn claim_pins(st: &mut State) -> Done {
    let v = vesc();
    let (Some(claim), Some(_), Some(_)) = (v.rgbled_init, v.rgbled_deinit, v.rgbled_update) else {
        return Err(Error::eval(c"This firmware has no LED strip support"));
    };
    let refused = st
        .active_chains()
        .position(|c| !unsafe { claim(c.pin as c_int, c.timing as c_uint) });
    if let Some(at) = refused {
        for c in st.active_chains().skip(at).take(1) {
            let pin = c.pin as c_int;
            unsafe { (v.printf)(c"esp_led: strip init failed on pin %d".as_ptr(), pin) };
        }
        release_pins(st.active_chains().take(at));
        return Err(Error::eval(c"Could not start a strip - check the pin numbers"));
    }
    Ok(())
}

/// (ext-esp_led-init n) - start rendering the first n segments.
fn init_strips(c: &mut Call) -> Done {
    let n = c.ints[0] as usize;
    let st = &mut *c.st;
    if n < 1 || n > SEGMENTS {
        return Err(Error::Type);
    }
    if !st.thread.is_null() {
        return Err(Error::eval(c"Already running"));
    }
    if st.segments.iter().take(n).any(|s| !s.defined) {
        return Err(Error::eval(c"Segment not defined"));
    }
    build_chains(st, n)?;
    let started = start(st);
    if started.is_err() {
        st.free_buffers();
    }
    started
}

fn start(st: &mut State) -> Done {
    for c in st.active_chains() {
        let bytes = c.len as usize * c.colors as usize;
        for tx in &mut c.tx {
            *tx = Buffer::zeroed(bytes)?;
        }
    }
    claim_pins(st)?;
    // The thread waits for the lock until the command returns
    st.thread = unsafe {
        (vesc().spawn)(render_thread, 3072, c"esp_led_render".as_ptr(), state().as_ptr())
    };
    if st.thread.is_null() {
        release_pins(st.active_chains());
        return Err(Error::Memory);
    }
    Ok(())
}

/// Stop rendering, blank the strips and free everything but the segment setup.
fn stop_strips(state: &Mutex<State>) {
    let thread = core::mem::replace(&mut state.lock().thread, core::ptr::null_mut());
    if thread.is_null() {
        return;
    }
    // Waits for the thread to end, so the lock must be free
    unsafe { (vesc().request_terminate)(thread) };

    let mut st = state.lock();
    for c in st.active_chains() {
        c.current().fill(0);
        send(c.frame());
    }
    release_pins(st.active_chains());
    st.free_buffers();
    st.free_pixels();
}

// ---- Appearance -----------------------------------------------------------------

fn seg_fx(c: &mut Call) -> Done {
    c.st.set_effect(c.ints[0] as usize, c.ints[1] as u8);
    Ok(())
}

/// Set one field, on one segment: (ext i value), or on all: (ext value)
fn set(c: &mut Call) -> Done {
    let last = c.takes.segment as usize;
    let (int, value) = (c.ints[last], c.args[last]);
    for (i, s) in c.st.segments.iter_mut().enumerate() {
        if c.takes.segment && i != c.ints[0] as usize {
            continue;
        }
        match c.takes.field {
            Field::Palette => s.pal = int as u8,
            Field::Brightness => s.bri = int as u8,
            Field::Speed => s.spd = int as u8,
            Field::Size => s.size = int as u8,
            Field::Cycle => s.cycle_ms = (int as u32).min(0xFFFF) as u16,
            Field::Value => s.fx_val = int as u8,
            Field::ColorFade => s.color_fade = (int as u32).min(32) as u8,
            Field::Color => s.color = value.u32(),
            Field::On => s.on = int != 0,
            Field::Reverse => s.reverse = int != 0,
            Field::AutoWhite => s.auto_white = int != 0,
            Field::None | Field::Pixels => {}
        }
    }
    Ok(())
}

fn set_one(args: &[Value], field: Field) -> Value {
    command(args, Takes { field, ..on_segment(2, 2) }, set)
}

fn set_all(args: &[Value], field: Field) -> Value {
    command(args, Takes { field, ..takes(1, 1) }, set)
}

/// (ext-esp_led-seg-look i fx pal color spd bri [cycle-ms]) - full appearance in one
/// call. Leaving cycle-ms off keeps what the segment had.
fn seg_look(c: &mut Call) -> Done {
    let color = c.args[3].u32();
    let &mut Call { ints: [_, _, pal, _, spd, bri, cycle, ..], count, .. } = c;
    let s = c.segment();
    s.pal = pal as u8;
    s.color = color;
    s.spd = spd as u8;
    s.bri = bri as u8;
    // Before the effect, so that lines up with the segments on this cycle time
    if count > 6 {
        s.cycle_ms = (cycle as u32).min(0xFFFF) as u16;
    }
    seg_fx(c)
}

/// (ext-esp_led-seg-overlay i color bri) - overlay colour; bri 0 is off.
fn seg_overlay(c: &mut Call) -> Done {
    let (color, bri) = (c.args[1].u32(), c.ints[2]);
    let s = c.segment();
    s.ov_color = color;
    s.ov_bri = bri as u8;
    Ok(())
}

/// (ext-esp_led-seg-palette i c0 c1 c2 c3) - set and select the custom palette.
fn seg_palette(c: &mut Call) -> Done {
    let s = &mut c.st.segments[c.ints[0] as usize % SEGMENTS];
    for (anchor, color) in s.custom_palette.iter_mut().zip(c.args.iter().skip(1)) {
        *anchor = color.u32();
    }
    s.pal = 0;
    Ok(())
}

/// (ext-esp_led-col-rgb r g b) / (ext-esp_led-col-rgbw r g b w) - one solid colour on
/// every segment.
fn col_rgbw(c: &mut Call) -> Done {
    let mut color = 0;
    for (&v, shift) in c.ints.iter().zip([16, 8, 0, 24]) {
        color |= (v as u32 & 0xFF) << shift;
    }
    for s in &mut c.st.segments {
        s.color = color;
        s.fx = FX_SOLID;
    }
    Ok(())
}

// ---- Custom pixels --------------------------------------------------------------

/// Put the segment in custom mode, with a blank buffer the first time.
fn custom<'a>(c: &'a mut Call) -> Result<&'a mut [u32], Error> {
    let s = c.segment();
    if s.manual.is_empty() {
        s.manual = Buffer::zeroed(s.len as usize)?;
    }
    s.fx = FX_CUSTOM;
    Ok(&mut s.manual)
}

/// (ext-esp_led-seg-pixel i index color) - positions outside the segment are ignored.
fn seg_pixel(c: &mut Call) -> Done {
    let (at, color) = (c.ints[1] as usize, c.args[2].u32());
    if let Some(px) = custom(c)?.get_mut(at) {
        *px = color;
    }
    Ok(())
}

/// (ext-esp_led-seg-pixels i start colors) - set consecutive pixels from a list.
/// Positions outside the segment are ignored.
fn seg_pixels(c: &mut Call) -> Done {
    let (mut at, mut list) = (c.ints[1], c.args[2]);
    let pixels = custom(c)?;
    while at < pixels.len() as i32 && list.is_cons() {
        if let Some(px) = pixels.get_mut(at as usize) {
            *px = list.car().u32();
        }
        at += 1;
        list = list.cdr();
    }
    Ok(())
}

// ---- Library ----------------------------------------------------------------------

extensions! {
    fn register() {
        c"ext-esp_led-seg-def" => |a| command(a, on_segment(4, 6), seg_def),
        c"ext-esp_led-seg-overlay-def" => |a| command(a, on_segment(1, 9), seg_overlay_def),
        c"ext-esp_led-seg-overlay" => |a| command(a, on_segment(3, 3), seg_overlay),
        c"ext-esp_led-init" => |a| command(a, takes(1, 1), init_strips),
        // Not a command: it has to wait for the thread without the lock
        c"ext-esp_led-deinit" => |_| {
            stop_strips(state());
            vesc().sym_true
        },
        c"ext-esp_led-seg-look" => |a| command(a, on_segment(6, 7), seg_look),
        c"ext-esp_led-seg-fx" => |a| command(a, on_segment(2, 2), seg_fx),
        c"ext-esp_led-fx" => |a| command(a, takes(1, 1), |c| {
            (0..SEGMENTS).for_each(|i| c.st.set_effect(i, c.ints[0] as u8));
            Ok(())
        }),
        c"ext-esp_led-seg-pal" => |a| set_one(a, Field::Palette),
        c"ext-esp_led-pal" => |a| set_all(a, Field::Palette),
        c"ext-esp_led-seg-bri" => |a| set_one(a, Field::Brightness),
        c"ext-esp_led-seg-spd" => |a| set_one(a, Field::Speed),
        // Chase head / comet tail length
        c"ext-esp_led-seg-size" => |a| set_one(a, Field::Size),
        // Fix the time of one effect cycle in ms, for strips of different lengths; 0
        // goes back to the speed
        c"ext-esp_led-seg-cycle" => |a| set_one(a, Field::Cycle),
        c"ext-esp_led-cycle" => |a| set_all(a, Field::Cycle),
        c"ext-esp_led-seg-fx-val" => |a| set_one(a, Field::Value),
        // How fast the colour follows a change, like ext-esp_led-fade; 0 (the
        // default) is instant. Per segment, as a colour can be an alarm.
        c"ext-esp_led-seg-color-fade" => |a| set_one(a, Field::ColorFade),
        c"ext-esp_led-seg-col" => |a| set_one(a, Field::Color),
        c"ext-esp_led-col" => |a| set_all(a, Field::Color),
        c"ext-esp_led-seg-on" => |a| set_one(a, Field::On),
        c"ext-esp_led-seg-reverse" => |a| set_one(a, Field::Reverse),
        // Restart every animation together. They stay in step while their speeds match.
        c"ext-esp_led-sync" => |a| command(a, takes(0, 0), |c| {
            c.st.segments.iter_mut().for_each(Segment::restart);
            Ok(())
        }),
        c"ext-esp_led-seg-sync" => |a| command(a, on_segment(1, 1), |c| {
            c.segment().restart();
            Ok(())
        }),
        c"ext-esp_led-seg-custom" => |a| command(a, on_segment(1, 1), |c| custom(c).map(|_| ())),
        c"ext-esp_led-seg-pixel" => |a| command(a, on_segment(3, 3), seg_pixel),
        c"ext-esp_led-seg-pixels" => |a| {
            command(a, Takes { field: Field::Pixels, ..on_segment(3, 3) }, seg_pixels)
        },
        c"ext-esp_led-seg-palette" => |a| command(a, on_segment(5, 5), seg_palette),
        c"ext-esp_led-col-rgb" => |a| command(a, takes(3, 4), col_rgbw),
        c"ext-esp_led-col-rgbw" => |a| command(a, takes(3, 4), col_rgbw),
        // Master brightness 0..255
        c"ext-esp_led-bri" => |a| command(a, takes(1, 1), |c| {
            c.st.master_bri = c.ints[0] as u8;
            Ok(())
        }),
        // Brightness easing: 32nds of the gap closed per 33 ms, 0 = instant
        c"ext-esp_led-fade" => |a| command(a, takes(1, 1), |c| {
            c.st.fade = c.ints[0] as u8;
            Ok(())
        }),
        // Clamped to 5..200: the Lisp VM, wifi and bluetooth share a core on some chips
        c"ext-esp_led-fps" => |a| command(a, takes(1, 1), |c| {
            if c.ints[0] < 1 {
                return Err(Error::Type);
            }
            c.st.frame_ms = (1000 / c.ints[0] as u32).clamp(5, 200) as u16;
            Ok(())
        }),
        // Resend an unchanged frame after this many ms, 0 = send every frame
        c"ext-esp_led-refresh" => |a| command(a, takes(1, 1), |c| {
            if !(0..=60000).contains(&c.ints[0]) {
                return Err(Error::Type);
            }
            c.st.refresh_ms = c.ints[0] as u32;
            Ok(())
        }),
        // Per segment only: it depends on the strip's colour order
        c"ext-esp_led-seg-auto-white" => |a| set_one(a, Field::AutoWhite),
    }
}

extern "C" fn stop(arg: *mut c_void) {
    // Safety: the firmware passes the state from init, once, with extensions gone.
    unsafe {
        let state = &*(arg as *const Mutex<State>);
        stop_strips(state);
        state.lock().free_pixels(); // set before a strip was started
        state.free();
        (vesc().printf)(c"esp_led-strip lib stopped".as_ptr());
    }
}

#[no_mangle]
#[link_section = ".init_fun"]
extern "C" fn init(info: &mut LibInfo) -> bool {
    if vesc().if_version != vesc_express::VERSION {
        return false;
    }
    let Some(state) = Mutex::<State>::new() else { return false };
    {
        let mut st = state.lock();
        st.master_bri = 255;
        st.master_cur = 255;
        st.fade = 15; // ~0.2 s to settle
        st.frame_ms = 33;
        st.refresh_ms = 2000;
    }
    info.arg = state.as_ptr();
    info.stop = Some(stop);
    register();
    unsafe { (vesc().printf)(c"esp_led-strip lib loaded".as_ptr()) };
    true
}
