//! Float Accessories package configuration as a VESC custom config, and its BMS
//! helpers.
//!
//! The config is described by ../conf/gen_conf.py, edited in VESC Tool's standard
//! parameter UI (Float Accessories) and persisted in the firmware's eeprom-var storage.
//! LispBM reads and writes the same config through the ext-facfg-* extensions, which
//! take the parameter names with either '-' or '_'.

#![cfg_attr(target_os = "none", no_std)]

mod bms;
mod config;
mod protocol;

use config::{pin_from, valid_pin, Data, Field, Slot, Wire, CONFIG_LEN, XML_LEN};
use core::ffi::{c_int, c_void};
use vesc_express::{extensions, library_state, vesc, Error, LibInfo, Mutex, Value, Zeroed};

/// The firmware copies the library to RAM on these chips. The build appends the config
/// data to the library file instead, so that stays in flash.
const APPENDED: bool = matches!(env!("ESP_TARGET").as_bytes(), b"esp32" | b"esp32s3");

struct Config {
    /// None until ext-facfg-flash on the chips above
    data: Option<&'static Data>,
    wire: Wire,
    /// VESC Tool wrote the config
    changed: bool,
}
// Safety: None, an empty config and false
unsafe impl Zeroed for Config {}

library_state!(fn state() -> Mutex<Config>);

// ---- Storage ----------------------------------------------------------------

const WORDS: usize = CONFIG_LEN.div_ceil(4);

#[repr(C, align(4))]
struct Stored {
    wire: Wire,
    padding: [u8; WORDS * 4 - CONFIG_LEN],
}

/// The place of the config in the eeprom storage
fn eeprom(stored: &mut Stored) -> (*mut u32, c_int, c_int) {
    (stored as *mut Stored as *mut u32, 0, WORDS as c_int)
}

fn report_pin(field: &Field) {
    let text = c"facfg: invalid GPIO for this target: %s (use -1 to unassign)";
    unsafe { (vesc().printf)(text.as_ptr(), field.name.as_ptr()) };
}

fn store(data: &Data, wire: &Wire) -> bool {
    if let Some(field) = data.invalid_pin(wire) {
        report_pin(field);
        return false;
    }
    let mut stored = Stored { wire: *wire, padding: [0; WORDS * 4 - CONFIG_LEN] };
    let (words, base, count) = eeprom(&mut stored);
    let ok = unsafe { (vesc().store_eeprom_var)(words, base, count) };
    if !ok {
        unsafe { (vesc().printf)(c"facfg: eeprom write failed".as_ptr()) };
    }
    ok
}

/// Load the stored config and offer it to VESC Tool.
fn start(state: &Mutex<Config>, data: &'static Data) {
    let mut stored = Stored { wire: [0; CONFIG_LEN], padding: [0; WORDS * 4 - CONFIG_LEN] };
    let (words, base, count) = eeprom(&mut stored);
    let found = unsafe { (vesc().read_eeprom_var)(words, base, count) };
    // Stored configs from a different layout must be restored from an XML backup in VESC
    // Tool, which matches fields by name.
    if !found || !data.accepts(&stored.wire) {
        unsafe { (vesc().printf)(c"facfg: no stored config, using defaults".as_ptr()) };
        stored.wire = data.defaults();
    }
    // Keep stored values visible for correction, but ext-facfg-get maps invalid pins to
    // unassigned. Loading never silently rewrites the backup.
    if let Some(field) = data.invalid_pin(&stored.wire) {
        report_pin(field);
    }
    {
        let mut config = state.lock();
        config.data = Some(data);
        config.wire = stored.wire;
    }
    unsafe { (vesc().conf_custom_add_config)(get_config, set_config, get_xml) };
}

// ---- Custom config interface (VESC Tool) --------------------------------------

extern "C" fn get_config(buffer: *mut u8, defaults: bool) -> c_int {
    let config = state().lock();
    let Some(data) = config.data else { return 0 };
    // Safety: the buffer has room for the longest packet
    let out = unsafe { &mut *(buffer as *mut Wire) };
    *out = if defaults { data.defaults() } else { config.wire };
    CONFIG_LEN as c_int
}

extern "C" fn set_config(buffer: *mut u8) -> bool {
    // Safety: as above
    let wire = unsafe { &*(buffer as *const Wire) };
    let Some(data) = state().lock().data else { return false };
    if !data.accepts(wire) {
        return false;
    }
    // Reject the entire update without partially replacing the running config.
    if let Some(field) = data.invalid_pin(wire) {
        report_pin(field);
        return false;
    }
    state().lock().wire = *wire;
    store(data, wire);
    state().lock().changed = true;
    true
}

extern "C" fn get_xml(buffer: *mut *mut u8) -> c_int {
    let Some(data) = state().lock().data else { return 0 };
    unsafe { *buffer = data.xml.as_ptr() as *mut u8 };
    XML_LEN as c_int
}

// ---- LispBM access --------------------------------------------------------------

fn data() -> Result<&'static Data, Error> {
    state().lock().data.ok_or(Error::Eval)
}

fn find(name: &Value) -> Result<&'static Field, Error> {
    let field = data()?.find(name.bytes().unwrap_or(&[]));
    field.ok_or_else(|| Error::eval(c"Unknown config parameter"))
}

/// (ext-facfg-get name-str) -> value
fn get(args: &[Value]) -> Result<Value, Error> {
    let [name] = args else { return Err(Error::Type) };
    let field = find(name)?;
    let slot = field.get(&state().lock().wire);
    Ok(match slot {
        Slot::Float(v) => Value::from_f32(f32::from_be_bytes(v)),
        Slot::Int(v) => Value::from_i32(i32::from_be_bytes(v)),
        Slot::Pin(v) => {
            let pin = i32::from_be_bytes(v);
            Value::from_i32(if valid_pin(pin) { pin } else { -1 })
        }
        Slot::Byte(v) => Value::from_i(i32::from_be_bytes(v)),
    })
}

/// (ext-facfg-set name-str value) -> t. RAM only; persist with (ext-facfg-store).
fn set(args: &[Value]) -> Result<(), Error> {
    let [name, value] = args else { return Err(Error::Type) };
    let field = find(name)?;
    if !value.is_number() {
        return Err(Error::Type);
    }
    let mut config = state().lock();
    match field.get(&config.wire) {
        Slot::Float(_) => field.set_float(&mut config.wire, value.f32()),
        Slot::Pin(_) => match pin_from(value.f32()) {
            Some(pin) => field.set_int(&mut config.wire, pin),
            None => {
                report_pin(field);
                return Err(Error::eval(c"Invalid GPIO for this target (use -1 to unassign)"));
            }
        },
        _ => field.set_int(&mut config.wire, value.i32()),
    }
    Ok(())
}

/// (ext-facfg-flash lib) -> t. lib is the import this library was loaded from. Must be
/// called before the other extensions.
fn flash(args: &[Value]) -> Result<(), Error> {
    let [lib] = args else { return Err(Error::Type) };
    let lib = lib.bytes()?;
    // The library file up to the data (mkreloc.py): magic, version, code size, data size,
    // entry, relocation count, then the relocations, code and data
    let word = |i: usize| -> Option<usize> {
        let bytes = lib.get(i * 4..i * 4 + 4)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes) as usize)
    };
    let data = (|| {
        let start = 24usize.wrapping_add(word(5)?.wrapping_mul(4));
        let start = start.wrapping_add(word(2)?).wrapping_add(word(3)?);
        lib.get(start..)?.get(..size_of::<Data>())
    })();
    let Some(data) = data else { return Err(Error::Type) };
    // Safety: bytes only, of the right size, in flash that stays mapped
    start(state(), unsafe { &*(data.as_ptr() as *const Data) });
    Ok(())
}

extensions! {
    fn register_flash() {
        c"ext-facfg-flash" => flash,
    }
}

extensions! {
    fn register() {
        c"ext-facfg-get" => get,
        c"ext-facfg-set" => set,
        // Persist the current config
        c"ext-facfg-store" => |_| {
            let (data, wire) = (data()?, state().lock().wire);
            Ok::<_, Error>(store(data, &wire))
        },
        // Reset to defaults and persist
        c"ext-facfg-restore" => |_| {
            let data = data()?;
            let wire = data.defaults();
            {
                let mut config = state().lock();
                config.wire = wire;
                config.changed = true;
            }
            store(data, &wire);
            Ok::<_, Error>(())
        },
        // t once after VESC Tool wrote the config, then nil
        c"ext-facfg-changed" => |_| core::mem::take(&mut state().lock().changed),
    }
}

// ---- Lifecycle --------------------------------------------------------------------

extern "C" fn stop(arg: *mut c_void) {
    // Safety: the firmware passes the state from init, once, with extensions gone.
    unsafe {
        (vesc().conf_custom_clear_configs)();
        (*(arg as *const Mutex<Config>)).free();
        (vesc().printf)(c"facfg stopped".as_ptr());
    }
}

#[no_mangle]
#[link_section = ".init_fun"]
unsafe extern "C" fn init(info: *mut LibInfo) -> bool {
    if vesc().if_version != vesc_express::VERSION {
        return false;
    }
    let Some(state) = Mutex::<Config>::new() else { return false };
    // Through the raw pointer, as the firmware asks for the XML before this returns
    (*info).arg = state.as_ptr();
    (*info).stop = Some(stop);
    if APPENDED {
        register_flash();
    } else {
        // Safety: Data is bytes only
        static DATA: Data =
            unsafe { core::mem::transmute(*include_bytes!(concat!(env!("FA_CONFIG"), "/config.bin"))) };
        start(state, &DATA);
    }
    register();
    bms::register();
    true
}

/// Only the BMS helpers, for the Lisp tests. They have a config of their own.
#[cfg(not(target_os = "none"))]
#[no_mangle]
extern "C" fn bms_extensions_init() {
    bms::register();
}
