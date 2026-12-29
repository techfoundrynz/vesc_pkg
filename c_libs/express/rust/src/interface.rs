//! The firmware's function table. Mirrors `vesc_c_if` in ../../vesc_c_if.h slot
//! for slot; slots are only ever appended there, and must be appended here in
//! the same order.

use crate::Value;
use core::ffi::{c_char, c_int, c_uint, c_void};

pub type Extension = extern "C" fn(*const Value, usize) -> Value;
pub type Handle = *mut c_void;

#[repr(C)]
pub struct FlatValue {
    pub buf: *mut u8,
    pub size: usize,
    pub pos: usize,
}

#[repr(C)]
pub struct Interface {
    pub if_version: u32,

    pub lbm_add_extension: unsafe extern "C" fn(*const c_char, Extension) -> bool,
    pub lbm_set_error_reason: unsafe extern "C" fn(*const c_char) -> c_int,
    pub lbm_add_symbol_const: unsafe extern "C" fn(*const c_char, *mut usize) -> c_int,
    pub lbm_get_symbol_by_name: unsafe extern "C" fn(*const c_char, *mut usize) -> c_int,

    pub lbm_block_ctx_from_extension: unsafe extern "C" fn(),
    pub lbm_unblock_ctx: unsafe extern "C" fn(usize, *mut FlatValue) -> bool,
    pub lbm_unblock_ctx_unboxed: unsafe extern "C" fn(usize, Value) -> bool,
    pub lbm_get_current_cid: unsafe extern "C" fn() -> usize,
    pub lbm_send_message: unsafe extern "C" fn(usize, Value) -> c_int,
    pub lbm_pause_eval_with_gc: unsafe extern "C" fn(u32),
    pub lbm_continue_eval: unsafe extern "C" fn(),
    pub lbm_eval_is_paused: unsafe extern "C" fn() -> bool,

    pub lbm_cons: unsafe extern "C" fn(Value, Value) -> Value,
    pub lbm_car: unsafe extern "C" fn(Value) -> Value,
    pub lbm_cdr: unsafe extern "C" fn(Value) -> Value,
    pub lbm_list_destructive_reverse: unsafe extern "C" fn(Value) -> Value,
    pub lbm_create_byte_array: unsafe extern "C" fn(*mut Value, usize) -> bool,

    pub lbm_enc_i: unsafe extern "C" fn(isize) -> Value,
    pub lbm_enc_u: unsafe extern "C" fn(usize) -> Value,
    pub lbm_enc_char: unsafe extern "C" fn(u8) -> Value,
    pub lbm_enc_float: unsafe extern "C" fn(f32) -> Value,
    pub lbm_enc_u32: unsafe extern "C" fn(u32) -> Value,
    pub lbm_enc_i32: unsafe extern "C" fn(i32) -> Value,
    pub lbm_enc_sym: unsafe extern "C" fn(usize) -> Value,

    pub lbm_dec_as_float: unsafe extern "C" fn(Value) -> f32,
    pub lbm_dec_as_u32: unsafe extern "C" fn(Value) -> u32,
    pub lbm_dec_as_i32: unsafe extern "C" fn(Value) -> i32,
    pub lbm_dec_char: unsafe extern "C" fn(Value) -> u8,
    pub lbm_dec_str: unsafe extern "C" fn(Value) -> *mut c_char,
    pub lbm_dec_sym: unsafe extern "C" fn(Value) -> usize,

    pub lbm_is_byte_array: unsafe extern "C" fn(Value) -> bool,
    pub lbm_is_cons: unsafe extern "C" fn(Value) -> bool,
    pub lbm_is_number: unsafe extern "C" fn(Value) -> bool,
    pub lbm_is_char: unsafe extern "C" fn(Value) -> bool,
    pub lbm_is_symbol: unsafe extern "C" fn(Value) -> bool,
    pub lbm_is_symbol_nil: unsafe extern "C" fn(Value) -> bool,
    pub lbm_is_symbol_true: unsafe extern "C" fn(Value) -> bool,

    pub sym_nil: Value,
    pub sym_true: Value,
    pub sym_terror: Value,
    pub sym_eerror: Value,
    pub sym_merror: Value,

    pub lbm_start_flatten: unsafe extern "C" fn(*mut FlatValue, usize) -> bool,
    pub lbm_finish_flatten: unsafe extern "C" fn(*mut FlatValue) -> bool,
    pub f_cons: unsafe extern "C" fn(*mut FlatValue) -> bool,
    pub f_sym: unsafe extern "C" fn(*mut FlatValue, usize) -> bool,
    pub f_i: unsafe extern "C" fn(*mut FlatValue, isize) -> bool,
    pub f_b: unsafe extern "C" fn(*mut FlatValue, u8) -> bool,
    pub f_i32: unsafe extern "C" fn(*mut FlatValue, i32) -> bool,
    pub f_u32: unsafe extern "C" fn(*mut FlatValue, u32) -> bool,
    pub f_float: unsafe extern "C" fn(*mut FlatValue, f32) -> bool,
    pub f_i64: unsafe extern "C" fn(*mut FlatValue, i64) -> bool,
    pub f_u64: unsafe extern "C" fn(*mut FlatValue, u64) -> bool,
    pub f_lbm_array: unsafe extern "C" fn(*mut FlatValue, u32, *mut u8) -> bool,

    pub sleep_ms: unsafe extern "C" fn(u32),
    pub sleep_us: unsafe extern "C" fn(u32),
    pub system_time: unsafe extern "C" fn() -> f32,
    pub ts_to_age_s: unsafe extern "C" fn(u32) -> f32,
    pub system_time_ticks: unsafe extern "C" fn() -> u32,
    pub sleep_ticks: unsafe extern "C" fn(u32),
    pub timer_time_now: unsafe extern "C" fn() -> u32,
    pub timer_seconds_elapsed_since: unsafe extern "C" fn(u32) -> f32,
    pub timer_sleep: unsafe extern "C" fn(f32),

    pub printf: unsafe extern "C" fn(*const c_char, ...) -> c_int,
    pub malloc: unsafe extern "C" fn(usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),

    pub spawn: unsafe extern "C" fn(
        extern "C" fn(*mut c_void),
        usize,
        *const c_char,
        *mut c_void,
    ) -> Handle,
    pub request_terminate: unsafe extern "C" fn(Handle),
    pub should_terminate: unsafe extern "C" fn() -> bool,
    pub thread_set_priority: unsafe extern "C" fn(c_int),
    pub get_arg: unsafe extern "C" fn(u32) -> *mut *mut c_void,

    pub mutex_create: unsafe extern "C" fn() -> Handle,
    pub mutex_lock: unsafe extern "C" fn(Handle),
    pub mutex_unlock: unsafe extern "C" fn(Handle),

    pub sem_create: unsafe extern "C" fn() -> Handle,
    pub sem_wait: unsafe extern "C" fn(Handle),
    pub sem_signal: unsafe extern "C" fn(Handle),
    pub sem_wait_to: unsafe extern "C" fn(Handle, u32) -> bool,
    pub sem_reset: unsafe extern "C" fn(Handle),

    pub can_transmit_sid: unsafe extern "C" fn(u32, *const u8, u8),
    pub can_transmit_eid: unsafe extern "C" fn(u32, *const u8, u8),
    pub can_send_buffer: unsafe extern "C" fn(u8, *mut u8, c_uint, u8),
    pub can_set_sid_rx_callback:
        unsafe extern "C" fn(Option<extern "C" fn(u32, *mut u8, u8) -> bool>),
    pub can_set_eid_rx_callback:
        unsafe extern "C" fn(Option<extern "C" fn(u32, *mut u8, u8) -> bool>),

    pub send_app_data: unsafe extern "C" fn(*mut u8, c_uint),
    pub set_app_data_handler:
        unsafe extern "C" fn(Option<extern "C" fn(*mut u8, c_uint)>) -> bool,

    pub store_eeprom_var: unsafe extern "C" fn(*mut u32, c_int, c_int) -> bool,
    pub read_eeprom_var: unsafe extern "C" fn(*mut u32, c_int, c_int) -> bool,

    pub conf_custom_add_config: unsafe extern "C" fn(
        extern "C" fn(*mut u8, bool) -> c_int,
        extern "C" fn(*mut u8) -> bool,
        extern "C" fn(*mut *mut u8) -> c_int,
    ),
    pub conf_custom_clear_configs: unsafe extern "C" fn(),

    pub gpio_configure: unsafe extern "C" fn(c_int, c_int, c_int),
    pub gpio_write: unsafe extern "C" fn(c_int, bool),
    pub gpio_read: unsafe extern "C" fn(c_int) -> bool,

    pub i2c_tx_rx: unsafe extern "C" fn(u8, *const u8, usize, *mut u8, usize) -> c_int,

    // Null on firmware without LED strip support.
    pub rgbled_init: Option<unsafe extern "C" fn(c_int, c_uint) -> bool>,
    pub rgbled_deinit: Option<unsafe extern "C" fn(c_int)>,
    pub rgbled_update: Option<unsafe extern "C" fn(c_int, *const u8, usize)>,

    pub lbm_bc_format: u32,
    pub lbm_global_env_lookup: Option<unsafe extern "C" fn(*mut Value, Value) -> bool>,
    pub lbm_create_lisp_array: Option<unsafe extern "C" fn(*mut Value, usize) -> c_int>,
    pub lbm_get_name_by_symbol: Option<unsafe extern "C" fn(usize) -> *const c_char>,
    pub lbm_dyn_lib_find: Option<unsafe extern "C" fn(*const c_char, *mut *const c_char) -> bool>,
}

pub const VERSION: u32 = 1;

/// Where each chip's firmware places the table, from ../../vesc_c_if.h.
#[cfg(target_os = "none")]
const ADDRESS: usize = match env!("ESP_TARGET").as_bytes() {
    b"esp32" => 0x3FFFF800,
    b"esp32c3" => 0x3FCDBE00,
    b"esp32c6" => 0x4087B800,
    b"esp32s3" => 0x3FCE8800,
    b"esp32p4" => 0x4FF3A000,
    b"esp32s31" => 0x2F07A000,
    _ => panic!("unknown ESP_TARGET"),
};

#[cfg(target_os = "none")]
#[inline(always)]
pub fn vesc() -> &'static Interface {
    #[allow(unused_mut)]
    let mut table = ADDRESS as *const Interface;
    // Hide the constant. Otherwise every slot used becomes a literal of its own rather
    // than an offset, and code space is tight on these chips.
    #[cfg(target_arch = "xtensa")]
    unsafe {
        core::arch::asm!("/* {0} */", inout(reg) table, options(pure, nomem, nostack))
    };
    // Safety: the firmware keeps a table of this layout here; init checks its version.
    unsafe { &*table }
}

/// Host tests provide the table.
#[cfg(not(target_os = "none"))]
pub fn vesc() -> &'static Interface {
    extern "C" {
        static test_if: *const Interface;
    }
    unsafe { &*test_if }
}
