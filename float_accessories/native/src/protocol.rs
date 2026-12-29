//! SSBMS and Onewheel BMS framing, and the VESC float encoding. No firmware calls, so the tests below run on any
//! computer: rustc --test src/protocol.rs

pub const MAX_CELLS: u32 = 32;
pub const RX_CAPACITY: usize = 256;

/// Like the firmware's buffer_append_float32_auto, which cannot encode subnormals
pub fn encode_f32(v: f32) -> [u8; 4] {
    if v.abs() < 1.5e-38 { [0; 4] } else { v.to_be_bytes() }
}

/// XMODEM CRC
fn crc(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= (byte as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

fn valid(register: u32, count: u32) -> bool {
    register <= 0xFFFF && (1..=MAX_CELLS).contains(&count)
}

/// Build a read request, the only kind sent. Returns its size.
pub fn read_request(out: &mut [u8], register: u32, count: u32) -> Option<usize> {
    let out: &mut [u8; 8] = out.get_mut(..8)?.try_into().ok()?;
    if !valid(register, count) {
        return None;
    }
    let [_, _, r1, r0] = register.to_be_bytes();
    let [_, _, c1, c0] = count.to_be_bytes();
    let [lo, hi] = crc(&[0x16, 0x03, r1, r0, c1, c0]).to_le_bytes();
    *out = [0x16, 0x03, r1, r0, c1, c0, lo, hi];
    Some(8)
}

/// Find a complete reply with a valid CRC to exactly this read, skipping noise. None
/// for incomplete data too: the caller keeps it until the rest arrives or times out.
pub fn find_reply(data: &[u8], register: u32, count: u32) -> Option<usize> {
    if data.len() > RX_CAPACITY || !valid(register, count) {
        return None;
    }
    let [_, _, r1, r0] = register.to_be_bytes();
    let head = [0x16, 0x03, r1, r0, 2 * count as u8];
    data.windows(2 * count as usize + 7).position(|frame| match frame {
        [body @ .., lo, hi] => body.starts_with(&head) && u16::from_le_bytes([*lo, *hi]) == crc(body),
        _ => false,
    })
}

pub fn ow_checksum(data: &[u8]) -> u32 {
    data.iter().map(|&b| b as u32).sum()
}

/// The first marker at or after `start`
pub fn ow_find_magic(data: &[u8], start: usize, magic: &[u8]) -> Option<usize> {
    let magic = magic.get(..3)?;
    Some(start + data.get(start..)?.windows(3).position(|w| w == magic)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    fn seal(mut body: Vec<u8>) -> Vec<u8> {
        let sum = crc(&body);
        body.extend(sum.to_le_bytes());
        body
    }

    #[test]
    fn crc_of_captured_frames() {
        for (body, sum) in [
            ("16100001000000", "6EFA"),
            ("160302100E109A103603E805DC1068000000C8", "7E27"),
            (
                "16030020280FF10F060FED0FF00FF00FF00FF00FF00FF10FF10FF40FF40FF40FF40FF40FF30FF40FF40FF40FF4",
                "321A",
            ),
        ] {
            assert_eq!(crc(&hex(body)).to_le_bytes().to_vec(), hex(sum));
        }
    }

    #[test]
    fn floats() {
        for (v, bytes) in [
            (1.0, [0x3F, 0x80, 0, 0]),
            (-2.5, [0xC0, 0x20, 0, 0]),
            (0.1, [0x3D, 0xCC, 0xCC, 0xCD]),
            (-f32::MAX, [0xFF, 0x7F, 0xFF, 0xFF]),
            (1.5e-38, [0x00, 0xA3, 0x55, 0xE6]),
            (1.4e-38, [0; 4]),
            (-1e-40, [0; 4]),
            (-0.0, [0; 4]),
        ] {
            assert_eq!(encode_f32(v), bytes, "{v}");
        }
    }

    #[test]
    fn requests() {
        for (register, count, frame) in [
            (0x20, 20, "160300200014C4AD"),
            (0x200, 1, "160302000001FE84"),
            (0, 16, "160300000010866B"),
            (0x210, 7, "1603021000075BA7"),
        ] {
            let mut out = [0xAA; 9];
            assert_eq!(read_request(&mut out, register, count), Some(8));
            assert_eq!(out[..8], hex(frame));
            assert_eq!(out[8], 0xAA);
        }
        assert_eq!(read_request(&mut [0; 7], 0, 1), None);
        for (register, count) in [(0, 0), (0, 33), (0x10000, 1), (0, u32::MAX)] {
            assert_eq!(read_request(&mut [0; 8], register, count), None);
        }
    }

    #[test]
    fn replies() {
        for count in [12u32, 20, 32] {
            let mut body = hex("16030020");
            body.push(2 * count as u8);
            body.extend(hex("0FF1").repeat(count as usize));
            let frame = seal(body);
            let find = |data: &[u8]| find_reply(data, 0x20, count);
            assert_eq!(find(&frame), Some(0));
            for n in 0..frame.len() {
                assert_eq!(find(&frame[..n]), None);
            }
            assert_eq!(find(&[b"junk", &frame[..], b"trailer"].concat()), Some(4));
            assert_eq!(find_reply(&frame, 0x200, count), None);
            assert_eq!(find_reply(&frame, 0x20, count - 1), None);
            for i in 0..frame.len() {
                let mut broken = frame.clone();
                broken[i] ^= 1;
                assert_eq!(find(&broken), None);
                assert_eq!(find(&[&broken[..], &frame].concat()), Some(frame.len()));
            }
            let mut late = vec![0; RX_CAPACITY - frame.len()];
            late.extend(&frame);
            assert_eq!(find(&late), Some(RX_CAPACITY - frame.len()));
            late.insert(0, 0);
            assert_eq!(find(&late), None);
        }
    }

    #[test]
    fn onewheel() {
        let data = [1, 0xFF, 0x55, 0xAA, 0xFF, 0xFF, 0x55, 0xAA, 0xFF, 0x55];
        let find = |start| ow_find_magic(&data, start, &[0xFF, 0x55, 0xAA]);
        assert_eq!((find(0), find(1), find(2), find(6)), (Some(1), Some(1), Some(5), None));
        assert_eq!((find(10), find(11)), (None, None));
        assert_eq!(ow_find_magic(&data, 0, &[0xFF, 0x55]), None);
        assert_eq!(ow_checksum(&data), 1 + 0xFF * 4 + 0x55 * 3 + 0xAA * 2);
        assert_eq!(ow_checksum(&[0xFF; 1024]), 0xFF * 1024);
    }
}
