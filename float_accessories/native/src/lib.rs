//! BMS helpers, linked into the config library (../fa_cfg). Stateless: UART and backend
//! ownership remain with Lisp, and loading these never opens hardware.

#![cfg_attr(target_os = "none", no_std)]

mod protocol;

use protocol::{find_reply, ow_checksum, ow_find_magic, read_request, RX_CAPACITY};
use vesc_express::{all_numbers, extensions, Error, Value};

extern "C" {
    // ../fa_cfg/buffer.c
    fn buffer_append_float32_auto(buffer: *mut u8, number: f32, index: *mut i32);
}

/// Longest Onewheel stream buffer
const OW_CAPACITY: usize = 1024;

/// (ext-bms-can-pair buffer a b) - two floats, encoded like the firmware's CAN code.
fn can_pair(args: &[Value]) -> Result<Value, Error> {
    let [buffer, a, b] = args else { return Err(Error::Type) };
    all_numbers(&args[1..])?;
    // Safety: the only array argument
    let bytes = unsafe { buffer.bytes_mut()? };
    if bytes.len() < 8 {
        return Err(Error::Type);
    }
    let mut index = 0;
    for v in [a, b] {
        // Safety: writes 4 bytes at index, which there is room for twice
        unsafe { buffer_append_float32_auto(bytes.as_mut_ptr(), v.f32(), &mut index) };
    }
    Ok(Value::from_u(8))
}

/// (ext-ow-checksum buffer start end)
fn ow_sum(args: &[Value]) -> Result<Value, Error> {
    let [buffer, start, end] = args else { return Err(Error::Type) };
    all_numbers(&args[1..])?;
    let part = buffer.bytes()?.get(start.u32() as usize..end.u32() as usize);
    match part {
        Some(data) if data.len() <= OW_CAPACITY => Ok(Value::from_i(ow_checksum(data) as i32)),
        _ => Err(Error::Eval),
    }
}

/// (ext-ow-find-magic buffer length start magic) - length when there is none.
fn ow_magic(args: &[Value]) -> Result<Value, Error> {
    let [buffer, length, start, magic] = args else { return Err(Error::Type) };
    all_numbers(&args[1..3])?;
    let (buffer, magic) = (buffer.bytes()?, magic.bytes()?);
    if magic.len() < 3 {
        return Err(Error::Type);
    }
    let (length, start) = (length.u32(), start.u32());
    match buffer.get(..length as usize) {
        Some(data) if data.len() <= OW_CAPACITY && start <= length => {
            let found = ow_find_magic(data, start as usize, magic);
            Ok(Value::from_u(found.map_or(length, |at| at as u32)))
        }
        _ => Err(Error::Eval),
    }
}

/// (ext-ssbms-request buffer register count) - the size of the request.
fn ssbms_request(args: &[Value]) -> Result<Value, Error> {
    let [buffer, register, count] = args else { return Err(Error::Type) };
    all_numbers(&args[1..])?;
    // Safety: the only array argument
    let out = unsafe { buffer.bytes_mut()? };
    match read_request(out, register.u32(), count.u32()) {
        Some(size) => Ok(Value::from_u(size as u32)),
        None => Err(Error::Eval),
    }
}

/// (ext-ssbms-scan buffer length register count) - where the reply is, or -1.
fn ssbms_scan(args: &[Value]) -> Result<Value, Error> {
    let [buffer, length, register, count] = args else { return Err(Error::Type) };
    all_numbers(&args[1..])?;
    match buffer.bytes()?.get(..length.u32() as usize) {
        Some(data) if data.len() <= RX_CAPACITY => {
            let found = find_reply(data, register.u32(), count.u32());
            Ok(Value::from_i(found.map_or(-1, |at| at as i32)))
        }
        _ => Err(Error::Eval),
    }
}

extensions! {
    fn register() {
        c"ext-bms-can-pair" => can_pair,
        c"ext-ow-checksum" => ow_sum,
        c"ext-ow-find-magic" => ow_magic,
        c"ext-ssbms-request" => ssbms_request,
        c"ext-ssbms-scan" => ssbms_scan,
    }
}

#[no_mangle]
extern "C" fn bms_extensions_init() {
    register();
}
