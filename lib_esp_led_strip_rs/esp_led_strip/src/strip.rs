//! Segments, the pin chains they render into, and one frame of rendering.

use crate::defs::*;
use crate::effects::scale;
use vesc_express::{zero, Buffer, Handle, Zeroed};

pub const SEGMENTS: usize = 8;
pub const OVERLAYS: usize = 8;

/// Phase and fades are counted per this much real time, so a speed means the same
/// at any frame rate.
const REFERENCE_MS: u32 = 33;

/// Starting speed, and what speed 0 means: a segment never given a speed still
/// animates.
const DEFAULT_SPEED: u8 = 32;

pub struct Segment {
    pub defined: bool,
    pub on: bool,
    pub reverse: bool,
    /// Derive the white channel from the common RGB part
    pub auto_white: bool,
    pub pin: u8,
    pub kind: u8, // TYPE_*
    pub timing: u8,
    pub len: u16,
    pub offset: u16, // within the pin's chain

    pub fx: u8,
    pub pal: u8,
    pub spd: u8,
    pub size: u8,
    /// Per-effect parameter: gauge fill, turn-signal mode
    pub fx_val: u8,
    /// Brightness and colour ease from the `_cur` values, which are what is
    /// shown, towards these
    pub bri: u8,
    pub bri_cur: u8,
    pub color: u32,
    pub color_cur: u32,
    pub color_fade: u8,
    pub custom_palette: [u32; 4],

    pub phase: u32,
    pub phase_rem: u16, // carried between frames
    /// Fixed cycle time in ms, the alternative to `spd` when not 0
    pub cycle_ms: u16,

    /// LEDs at fixed positions (e.g. embedded highbeams) showing their own colour
    /// while the effect flows around them. They extend the footprint.
    pub ov_count: u8,
    pub ov_idx: [u8; OVERLAYS],
    pub ov_color: u32,
    pub ov_bri: u8,

    /// FX_CUSTOM pixels. Empty until custom mode is entered.
    pub manual: Buffer<u32>,

    pub chain: u8, // assigned at init
}

/// Segments sharing a pin, rendered into one buffer and sent once per frame. The
/// driver transmits from our memory in the background, so a long chain can still be
/// on the wire when the next frame renders: hence two buffers.
pub struct Chain {
    pub pin: u8,
    pub colors: u8, // bytes per pixel
    pub timing: u8,
    pub len: u16,
    pub tx: [Buffer<u8>; 2],
    cur: bool, // buffer being rendered
    pub quiet_ms: u32, // since the last transmission
}

/// Small fields first: Xtensa reaches those in one instruction.
#[repr(C)]
pub struct State {
    pub thread: Handle, // null unless rendering
    /// Unchanged frames are sent again after this long, so a pixel corrupted by
    /// line noise heals. 0 sends every frame.
    pub refresh_ms: u32,
    pub frame_ms: u16,
    pub segment_count: u8,
    pub chain_count: u8,
    pub master_bri: u8,
    pub master_cur: u8,
    /// Part of the gap closed per REFERENCE_MS in 32nds, 0 = instant
    pub fade: u8,
    pub segments: [Segment; SEGMENTS],
    pub chains: [Chain; SEGMENTS],
}
// Safety: integers, bools, null handles and empty buffers.
unsafe impl Zeroed for State {}
unsafe impl Zeroed for Segment {}

/// A buffer to transmit. It stays valid while the render thread runs.
pub struct Frame {
    pub pin: u8,
    pub data: *const u8,
    pub len: usize,
}

/// Steps at least 1, so a fade always finishes.
#[inline(never)]
fn ease(cur: u8, target: u8, fade: u8, elapsed: u32) -> u8 {
    if fade == 0 || cur == target {
        return target;
    }
    let gap = cur.abs_diff(target) as u32;
    let step = (gap * fade as u32 * elapsed / (32 * REFERENCE_MS)).clamp(1, gap) as u8;
    if target > cur { cur + step } else { cur - step }
}

/// Colour 0 means "from the palette", so a fade is only meaningful between two real
/// colours.
fn ease_color(cur: u32, target: u32, fade: u8, elapsed: u32) -> u32 {
    if fade == 0 || cur == 0 || target == 0 || cur == target {
        return target;
    }
    let mut out = 0;
    for shift in [0, 8, 16, 24] {
        let (c, t) = ((cur >> shift) as u8, (target >> shift) as u8);
        out |= (ease(c, t, fade, elapsed) as u32) << shift;
    }
    out
}

impl Segment {
    /// Drop everything about the segment, custom pixels and overlays included.
    pub fn reset(&mut self) {
        zero(self);
        self.defined = true;
        self.on = true;
        self.fx = FX_SOLID;
        self.pal = 1;
        self.spd = DEFAULT_SPEED;
        self.size = 8;
        self.fx_val = 255;
    }

    pub fn colors(&self) -> u8 {
        if self.kind >= TYPE_GRBW { 4 } else { 3 }
    }

    /// Past the last pixel in the chain
    pub fn end(&self) -> u32 {
        self.offset as u32 + self.len as u32 + self.ov_count as u32
    }

    pub fn speed(&self) -> u32 {
        if self.spd != 0 { self.spd as u32 } else { DEFAULT_SPEED as u32 }
    }

    pub fn restart(&mut self) {
        self.phase = 0;
        self.phase_rem = 0;
    }

    /// Both speeds accumulate, so a change takes effect in place. `spd` is pixel
    /// velocity: a travelling effect crosses a longer strip slower. A cycle time
    /// makes strips of different lengths finish together.
    #[inline(never)]
    fn advance(&mut self, fade: u8, elapsed: u32) {
        self.bri_cur = ease(self.bri_cur, self.bri, fade, elapsed);
        self.color_cur = ease_color(self.color_cur, self.color, self.color_fade, elapsed);
        let (rate, per) = match self.cycle_ms {
            0 => (self.speed(), REFERENCE_MS),
            ms => (self.period(), ms as u32),
        };
        let units = rate * elapsed + self.phase_rem as u32;
        self.phase = self.phase.wrapping_add(units / per);
        self.phase_rem = (units % per) as u16;
    }

    /// Render into the segment's place in the chain buffer, black when off.
    #[inline(never)]
    fn draw(&self, chain: &mut [u8], master: u8) {
        // Channel shifts for each wire format
        static SHIFTS: [[u8; 4]; 5] = [
            [8, 16, 0, 24], // GRB
            [16, 8, 0, 24], // RGB
            [8, 16, 0, 24], // GRBW
            [16, 8, 0, 24], // RGBW
            [24, 16, 8, 0], // WRGB
        ];
        let colors = if self.colors() == 4 { 4 } else { 3 };
        let Some(shifts) = SHIFTS.get(self.kind as usize) else { return };
        let Some(tx) = chain.get_mut(self.offset as usize * colors..) else { return };
        let bri = self.bri_cur as u32 * master as u32 / 255;
        let total = self.len as u32 + self.ov_count as u32;
        let mut next = 0;

        // Overlays take their fixed positions, the effect fills the rest in order
        for (i, px) in (0..total).zip(tx.chunks_exact_mut(colors)) {
            let mut overlays = self.ov_idx.iter().take(self.ov_count as usize);
            let c = if !self.on {
                0
            } else if overlays.any(|&at| at as u32 == i) {
                scale(self.ov_color, self.ov_bri as u32)
            } else if next < self.len as u32 {
                let at = if self.reverse { self.len as u32 - 1 - next } else { next };
                next += 1;
                let c = scale(self.pixel(at), bri);
                if self.auto_white && colors == 4 && c >> 24 == 0 {
                    let w = (c >> 16 & 0xFF).min(c >> 8 & 0xFF).min(c & 0xFF);
                    c - w * 0x010101 | w << 24
                } else {
                    c
                }
            } else {
                0
            };
            for (byte, shift) in px.iter_mut().zip(shifts) {
                *byte = (c >> shift) as u8;
            }
        }
    }
}

impl Chain {
    /// Start a chain with its first segment. Both buffers start zeroed and compare
    /// equal, so `quiet_ms` forces the first frame out even if it is black.
    pub fn start(&mut self, s: &Segment, quiet_ms: u32) {
        self.pin = s.pin;
        self.colors = s.colors();
        self.timing = s.timing;
        self.len = s.end() as u16;
        self.cur = false;
        self.quiet_ms = quiet_ms;
    }

    pub fn current(&mut self) -> &mut Buffer<u8> {
        &mut self.tx[self.cur as usize]
    }

    pub fn frame(&mut self) -> Frame {
        let pin = self.pin;
        let tx = self.current();
        Frame { pin, data: tx.as_ptr(), len: tx.len() }
    }
}

impl State {
    pub fn active_chains(&mut self) -> impl Iterator<Item = &mut Chain> {
        self.chains.iter_mut().take(self.chain_count as usize)
    }

    #[inline(never)]
    pub fn free_buffers(&mut self) {
        for chain in &mut self.chains {
            chain.tx = [Buffer::EMPTY, Buffer::EMPTY];
        }
        self.chain_count = 0;
        self.segment_count = 0;
    }

    #[inline(never)]
    pub fn free_pixels(&mut self) {
        for s in &mut self.segments {
            s.manual = Buffer::EMPTY;
        }
    }

    /// Every segment advances under one lock, or a phase written from Lisp could
    /// land after some had advanced, and a sync would not line them up.
    pub fn advance(&mut self, elapsed: u32) {
        let fade = self.fade;
        self.master_cur = ease(self.master_cur, self.master_bri, fade, elapsed);
        let count = self.segment_count as usize;
        for s in self.segments.iter_mut().take(count) {
            s.advance(fade, elapsed);
        }
    }

    /// Draw segment `i` if it belongs to `chain`.
    pub fn draw(&mut self, i: usize, chain: usize, master: u8) -> bool {
        match (self.segments.get(i), self.chains.get_mut(chain)) {
            (Some(s), Some(c)) if s.chain as usize == chain => s.draw(c.current(), master),
            _ => return false,
        }
        true
    }

    /// The rendered buffer, if it differs from what the strip shows or is due a
    /// refresh. The other buffer holds the last one sent, so they only swap then.
    pub fn finish(&mut self, chain: usize, elapsed: u32) -> Option<Frame> {
        let refresh_ms = self.refresh_ms;
        let c = self.chains.get_mut(chain)?;
        c.quiet_ms += elapsed;
        if c.quiet_ms < refresh_ms && c.tx[0][..] == c.tx[1][..] {
            return None;
        }
        let frame = c.frame();
        c.quiet_ms = 0;
        c.cur = !c.cur;
        Some(frame)
    }

    /// Start segment `i` on a new effect. Repeating the current one does not stall
    /// it.
    ///
    /// With a cycle time, it lines up with any other segment on the same one, so
    /// they animate as one. That is proportional: the same point in a cycle is a
    /// different phase on strips of different lengths.
    pub fn set_effect(&mut self, i: usize, fx: u8) {
        let Some(s) = self.segments.get_mut(i) else { return };
        if s.fx == fx {
            return;
        }
        s.fx = fx;
        s.restart();
        let (cycle_ms, period) = (s.cycle_ms, s.period());
        if cycle_ms == 0 {
            return;
        }
        let mut others = self.segments.iter().enumerate();
        let other = others.find(|(k, o)| *k != i && o.defined && o.cycle_ms == cycle_ms);
        if let Some((_, o)) = other {
            let theirs = o.period().max(1);
            // Periods are at most 64 * 1024, so this fits
            let part = (o.phase % theirs << 8) / theirs;
            if let Some(s) = self.segments.get_mut(i) {
                s.phase = period * part >> 8;
            }
        }
    }
}
