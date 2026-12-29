//! The config as VESC Tool sends it and the flash stores it: a signature, then every
//! field big endian and unpadded. The generated table says where each one is.

use crate::protocol::encode_f32;

// Sizes and VALID_PINS
include!(concat!(env!("FA_CONFIG"), "/config.rs"));

pub type Wire = [u8; CONFIG_LEN];

/// config.bin. Bytes only, as it has no alignment in flash.
#[repr(C)]
pub struct Data {
    defaults: Wire,
    fields: [Field; FIELD_COUNT],
    pub xml: [u8; XML_LEN],
}

#[repr(C)]
pub struct Field {
    kind: u8,
    offset: [u8; 2],
    /// Padded with at least one zero
    pub name: [u8; NAME_LEN],
}

const FLOAT: u8 = 0;
const INT: u8 = 1;
const PIN: u8 = 3;

/// The value of a field. Pins are apart from other integers as they are checked.
#[derive(Clone, Copy)]
pub enum Slot<T> {
    Float(T),
    Int(T),
    Pin(T),
    Byte(T),
}

pub fn valid_pin(pin: i32) -> bool {
    (0..64).contains(&pin) && VALID_PINS >> pin & 1 != 0
}

fn assignable(pin: i32) -> bool {
    pin == -1 || valid_pin(pin)
}

impl Field {
    pub fn get(&self, wire: &Wire) -> Slot<[u8; 4]> {
        let at = u16::from_le_bytes(self.offset) as usize;
        let word = wire.get(at..at + 4).and_then(|b| b.try_into().ok()).unwrap_or_default();
        match self.kind {
            FLOAT => Slot::Float(word),
            INT => Slot::Int(word),
            PIN => Slot::Pin(word),
            _ => Slot::Byte([0, 0, 0, wire.get(at).copied().unwrap_or(0)]),
        }
    }

    fn put(&self, wire: &mut Wire, bytes: &[u8]) {
        let at = u16::from_le_bytes(self.offset) as usize;
        if let Some(place) = wire.get_mut(at..at + bytes.len()) {
            place.copy_from_slice(bytes);
        }
    }

    pub fn set_int(&self, wire: &mut Wire, v: i32) {
        match self.kind {
            INT | PIN => self.put(wire, &v.to_be_bytes()),
            _ => self.put(wire, &[v as u8]),
        }
    }

    pub fn set_float(&self, wire: &mut Wire, v: f32) {
        self.put(wire, &encode_f32(v));
    }

    fn matches(&self, name: &[u8]) -> bool {
        let dash = |b: u8| if b == b'-' { b'_' } else { b };
        let end = |s: &[u8], i: usize| s.get(i).map_or(0, |&b| dash(b));
        for i in 0..NAME_LEN {
            let c = end(&self.name, i);
            if c != end(name, i) {
                return false;
            }
            if c == 0 {
                return true;
            }
        }
        false
    }
}

/// The pin in a number from Lisp, if it is one this chip has or -1
pub fn pin_from(v: f32) -> Option<i32> {
    let pin = v as i32;
    // Not equal for fractions, NaN and anything out of range
    (pin as f32 == v && assignable(pin)).then_some(pin)
}

impl Data {
    /// By name, where '-' and '_' are the same and a zero ends it
    pub fn find(&self, name: &[u8]) -> Option<&Field> {
        self.fields.iter().find(|f| f.matches(name))
    }

    /// The first field with a pin this chip does not have
    pub fn invalid_pin(&self, wire: &Wire) -> Option<&Field> {
        self.fields.iter().find(|f| match f.get(wire) {
            Slot::Pin(pin) => !assignable(i32::from_be_bytes(pin)),
            _ => false,
        })
    }

    /// Whether this has the layout of this version
    pub fn accepts(&self, wire: &Wire) -> bool {
        wire[..4] == self.defaults[..4]
    }

    /// The defaults are shared by all chips. Unassign the pins this one cannot use, or a
    /// fresh config could not be saved until each was corrected.
    pub fn defaults(&self) -> Wire {
        let mut wire = self.defaults;
        for field in &self.fields {
            if let Slot::Pin(pin) = field.get(&wire) {
                if !assignable(i32::from_be_bytes(pin)) {
                    field.set_int(&mut wire, -1);
                }
            }
        }
        wire
    }
}
