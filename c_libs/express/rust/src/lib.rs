//! Bindings for writing VESC Express native libraries in Rust.
//!
//! The RISC-V chips run a library in place from flash, with no relocation. That
//! rules out writable statics and statics that hold pointers (`&str`, `&CStr`,
//! function or trait object tables): they compile, but contain link-time
//! addresses. ../rust.mk fails the build when either ends up in a library, and
//! when a panic is reachable, since there is nothing useful to do in one.

#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_arch = "xtensa", feature(asm_experimental_arch))]

mod interface;

pub use interface::{vesc, Extension, Handle, Interface, VERSION};

use core::cell::UnsafeCell;
use core::ffi::{c_char, c_void, CStr};
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

// ---- Lisp values ----------------------------------------------------------

#[repr(transparent)]
#[derive(Clone, Copy, PartialEq)]
pub struct Value(pub usize);

#[repr(C)]
struct ArrayHeader {
    size: usize,
    data: *mut u8,
}

impl Value {
    pub fn is_number(self) -> bool {
        unsafe { (vesc().lbm_is_number)(self) }
    }
    pub fn is_cons(self) -> bool {
        unsafe { (vesc().lbm_is_cons)(self) }
    }
    pub fn i32(self) -> i32 {
        unsafe { (vesc().lbm_dec_as_i32)(self) }
    }
    pub fn u32(self) -> u32 {
        unsafe { (vesc().lbm_dec_as_u32)(self) }
    }
    pub fn f32(self) -> f32 {
        unsafe { (vesc().lbm_dec_as_float)(self) }
    }
    pub fn car(self) -> Value {
        unsafe { (vesc().lbm_car)(self) }
    }
    pub fn cdr(self) -> Value {
        unsafe { (vesc().lbm_cdr)(self) }
    }

    /// The start and size of a byte array. A pointer rather than a slice, as
    /// one call may be given the same array twice.
    fn array(self) -> Result<(*mut u8, usize), Error> {
        unsafe {
            if !(vesc().lbm_is_byte_array)(self) {
                return Err(Error::Type);
            }
            let header = self.car().0 as *const ArrayHeader;
            match header.as_ref() {
                Some(h) if !h.data.is_null() => Ok((h.data, h.size)),
                Some(_) => Ok((NonNull::dangling().as_ptr(), 0)),
                None => Err(Error::Type),
            }
        }
    }

    pub fn bytes(&self) -> Result<&[u8], Error> {
        let (data, size) = self.array()?;
        Ok(unsafe { core::slice::from_raw_parts(data, size) })
    }

    /// Safety: no other slice of the same array may be alive.
    pub unsafe fn bytes_mut(&self) -> Result<&mut [u8], Error> {
        let (data, size) = self.array()?;
        Ok(core::slice::from_raw_parts_mut(data, size))
    }

    pub fn from_i(v: i32) -> Value {
        unsafe { (vesc().lbm_enc_i)(v as isize) }
    }
    pub fn from_u(v: u32) -> Value {
        unsafe { (vesc().lbm_enc_u)(v as usize) }
    }
    pub fn from_i32(v: i32) -> Value {
        unsafe { (vesc().lbm_enc_i32)(v) }
    }
    pub fn from_f32(v: f32) -> Value {
        unsafe { (vesc().lbm_enc_float)(v) }
    }
}

/// How an extension fails
pub enum Error {
    Type,
    Eval,
    Memory,
}

impl Error {
    /// A type error with a text for the user
    pub fn r#type(reason: &'static CStr) -> Error {
        set_reason(reason.as_ptr());
        Error::Type
    }
    /// An eval error with a text for the user
    pub fn eval(reason: &'static CStr) -> Error {
        set_reason(reason.as_ptr());
        Error::Eval
    }
}

#[inline(never)]
fn set_reason(text: *const c_char) {
    unsafe { (vesc().lbm_set_error_reason)(text) };
}

/// What an extension can return. `Ok(())` is `t`.
pub trait Reply {
    fn reply(self) -> Value;
}

impl Reply for Result<Value, Error> {
    fn reply(self) -> Value {
        match self {
            Ok(v) => v,
            Err(Error::Type) => vesc().sym_terror,
            Err(Error::Eval) => vesc().sym_eerror,
            Err(Error::Memory) => vesc().sym_merror,
        }
    }
}

impl Reply for Value {
    fn reply(self) -> Value {
        self
    }
}

impl Reply for Result<bool, Error> {
    fn reply(self) -> Value {
        self.map(Reply::reply).reply()
    }
}

impl Reply for Result<(), Error> {
    fn reply(self) -> Value {
        self.map(|_| vesc().sym_true).reply()
    }
}

/// `t` or `nil`
impl Reply for bool {
    fn reply(self) -> Value {
        if self {
            vesc().sym_true
        } else {
            vesc().sym_nil
        }
    }
}

pub fn all_numbers(args: &[Value]) -> Result<(), Error> {
    if args.iter().all(|v| v.is_number()) {
        Ok(())
    } else {
        Err(Error::Type)
    }
}

// ---- Extensions -----------------------------------------------------------

/// Used by `extensions!`.
#[doc(hidden)]
#[inline(always)]
pub fn call<R: Reply>(f: impl FnOnce(&[Value]) -> R, args: *const Value, count: usize) -> Value {
    // Safety: the evaluator passes a pointer into its stack, never null.
    f(unsafe { core::slice::from_raw_parts(args, count) }).reply()
}

#[doc(hidden)]
pub struct Entry(pub *const c_char, pub Extension);
unsafe impl Sync for Entry {}

impl Entry {
    #[inline(always)]
    pub fn add(&self) {
        unsafe { (vesc().lbm_add_extension)(self.0, self.1) };
    }
}

/// Defines `fn $register()`, which adds the listed extensions. Each function or
/// closure takes `&[Value]` and returns a `Reply`.
///
/// Xtensa chips are short of executable RAM, so there the list is a table in
/// data RAM. The others cannot hold pointers in a table (see the crate docs).
#[macro_export]
macro_rules! extensions {
    ($vis:vis fn $register:ident() { $($name:literal => $f:expr),* $(,)? }) => {
        $vis fn $register() {
            macro_rules! entry {
                ($n:literal, $g:expr) => {{
                    extern "C" fn ext(args: *const $crate::Value, count: usize) -> $crate::Value {
                        $crate::call($g, args, count)
                    }
                    $crate::Entry($n.as_ptr(), ext)
                }};
            }
            #[cfg(target_arch = "xtensa")]
            {
                static TABLE: &[$crate::Entry] = &[$(entry!($name, $f)),*];
                TABLE.iter().for_each($crate::Entry::add);
            }
            #[cfg(not(target_arch = "xtensa"))]
            { $(entry!($name, $f).add();)* }
        }
    };
}

// ---- Library state ----------------------------------------------------------

#[repr(C)]
pub struct LibInfo {
    pub stop: Option<extern "C" fn(*mut c_void)>,
    pub arg: *mut c_void,
    pub base: u32,
}

/// Defines `fn $name() -> &'static $state`, the state init stored in
/// `LibInfo::arg`. Use once per library, only if no C source has HEADER.
#[macro_export]
macro_rules! library_state {
    (fn $name:ident() -> $state:ty) => {
        #[inline(never)]
        fn $name() -> &'static $state {
            #[link_section = ".program_ptr"]
            static PROG_PTR: core::sync::atomic::AtomicI32 =
                core::sync::atomic::AtomicI32::new(0);
            // Safety: extensions only run between init and stop.
            unsafe {
                let address = &PROG_PTR as *const _ as usize as u32;
                &*(*($crate::vesc().get_arg)(address)).cast()
            }
        }
    };
}

// ---- Memory -----------------------------------------------------------------

/// Safety: all zero bytes must be a valid value.
pub unsafe trait Zeroed {}
unsafe impl Zeroed for u8 {}
unsafe impl Zeroed for u32 {}

/// Drop the value and leave all zeros.
pub fn zero<T: Zeroed>(value: &mut T) {
    unsafe {
        core::ptr::drop_in_place(value);
        core::ptr::write_bytes(value, 0, 1);
    }
}

fn alloc_zeroed<T: Zeroed>(count: usize) -> Option<*mut T> {
    unsafe {
        let p = (vesc().malloc)(count * size_of::<T>()) as *mut T;
        if p.is_null() {
            return None;
        }
        core::ptr::write_bytes(p, 0, count);
        Some(p)
    }
}

/// A heap buffer. Empty until allocated.
pub struct Buffer<T> {
    data: *mut T,
    len: usize,
}

impl<T: Zeroed> Buffer<T> {
    pub const EMPTY: Self = Buffer { data: core::ptr::null_mut(), len: 0 };

    pub fn zeroed(len: usize) -> Result<Self, Error> {
        match alloc_zeroed(len) {
            Some(data) => Ok(Buffer { data, len }),
            None => Err(Error::Memory),
        }
    }
}

impl<T> Deref for Buffer<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        if self.data.is_null() {
            return &[];
        }
        unsafe { core::slice::from_raw_parts(self.data, self.len) }
    }
}

impl<T> DerefMut for Buffer<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        if self.data.is_null() {
            return &mut [];
        }
        unsafe { core::slice::from_raw_parts_mut(self.data, self.len) }
    }
}

impl<T> Drop for Buffer<T> {
    fn drop(&mut self) {
        free(self.data.cast());
    }
}

#[inline(never)]
fn free(data: *mut c_void) {
    if !data.is_null() {
        unsafe { (vesc().free)(data) };
    }
}

/// A value behind a firmware mutex. Lives on the heap until `free`.
#[repr(C)]
pub struct Mutex<T> {
    handle: Handle,
    value: UnsafeCell<T>,
}
unsafe impl<T: Zeroed> Zeroed for Mutex<T> {}

impl<T: Zeroed> Mutex<T> {
    /// A zeroed value.
    pub fn new() -> Option<&'static Mutex<T>> {
        let p: *mut Mutex<T> = alloc_zeroed(1)?;
        unsafe {
            (*p).handle = (vesc().mutex_create)();
            if (*p).handle.is_null() {
                (vesc().free)(p.cast());
                return None;
            }
            Some(&*p)
        }
    }
}

impl<T> Mutex<T> {
    #[inline(never)]
    pub fn lock(&self) -> Guard<'_, T> {
        unsafe { (vesc().mutex_lock)(self.handle) };
        Guard(self)
    }

    pub fn as_ptr(&self) -> *mut c_void {
        self as *const _ as *mut c_void
    }

    /// Does not drop the value, as that costs more code than a library's own cleanup.
    ///
    /// Safety: nothing may use the mutex during or after this.
    pub unsafe fn free(&self) {
        (vesc().free)(self.handle);
        (vesc().free)(self.as_ptr());
    }
}

pub struct Guard<'a, T>(&'a Mutex<T>);

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.0.value.get() }
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.0.value.get() }
    }
}

impl<T> Drop for Guard<'_, T> {
    #[inline(never)]
    fn drop(&mut self) {
        unsafe { (vesc().mutex_unlock)(self.0.handle) };
    }
}
