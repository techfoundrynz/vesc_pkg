//! Colour math and effect renderers. Integer only: the C3 and C6 have no FPU.

use crate::defs::*;
use crate::strip::Segment;

/// Colours are packed 0xWWRRGGBB.
pub fn scale(color: u32, num: u32) -> u32 {
    let mut out = 0;
    for shift in [0, 8, 16, 24] {
        out |= (((color >> shift) & 0xFF) * num / 255) << shift;
    }
    out
}

/// Interpolate a position across 4 anchor colours, wrapping.
fn interp4(anchors: &[u32; 4], pos: u8) -> u32 {
    let a = anchors[(pos / 64) as usize];
    let b = anchors[((pos / 64 + 1) % 4) as usize];
    let f = (pos % 64) as u32;
    let mut out = 0;
    for shift in [0, 8, 16] {
        out |= (((a >> shift) & 0xFF) * (63 - f) + ((b >> shift) & 0xFF) * f) / 63 << shift;
    }
    out
}

/// Triangle wave 0..255..0 over a 512-step period.
fn triangle(x: u32) -> u32 {
    let x = x & 511;
    if x < 256 { x } else { 511 - x }
}

/// Deterministic noise 0..255 per pixel and step, with the hue bits above it.
fn noise(i: u32, step: u32) -> u32 {
    (i.wrapping_mul(2654435761) ^ step.wrapping_mul(40503)) >> 8
}

/// Steps in a turn-signal sweep over `half` pixels, with a blank gap.
fn sweep_period(half: u32) -> u32 {
    half + (half / 2).max(3)
}

fn turn_mode(s: &Segment) -> Option<(u32, u32)> {
    match s.fx_val {
        TURN_LEFT_SOLID..=TURN_HAZARD_SWEEP => {
            let m = (s.fx_val - TURN_LEFT_SOLID) as u32;
            Some((m / 3, m % 3))
        }
        _ => None,
    }
}

impl Segment {
    fn palette_at(&self, pos: u32) -> u32 {
        let anchors = match self.pal {
            0 => &self.custom_palette,
            id => &PALETTES[(id as usize - 1) % PALETTES.len()],
        };
        interp4(anchors, pos as u8)
    }

    /// Phase units in one cycle of the effect: each renderer's phase divisor
    /// times its period. Effects with no real cycle take the 4096 base. Only
    /// used with a cycle time; a wrong period gives a wrong cycle time.
    pub fn period(&self) -> u32 {
        let n = (self.len as u32).max(1);
        match self.fx {
            FX_CHASE | FX_COMET => 32 * n,
            FX_WIPE => 64 * n,                    // fill then wipe
            FX_LARSON => 32 * (n - 1).max(1),     // there and back
            FX_FELONY => 96,
            FX_STROBE => 128,                     // one on/off pair
            FX_THEATER => 192,                    // three marching steps
            FX_HEARTBEAT => 1024,
            FX_BREATHE => 2048,
            FX_TURN => match turn_mode(self) {
                Some((_, 1)) => 512,
                Some((_, 2)) => 32 * sweep_period(n.div_ceil(2)),
                _ => 4096,
            },
            _ => 4096,
        }
    }

    /// The colour of pixel `i` at the current phase.
    ///
    /// The base rate is 4096 phase units, one cycle per ~4 s at the default
    /// speed, and each effect divides the phase so its period lands there. Two
    /// groups sit off it: effects modelling something real keep that rate
    /// (heartbeat ~60 bpm, turn blink ~1.9 Hz, strobe and felony a hard flash),
    /// and effects that travel the strip scale their period with its length,
    /// holding pixel velocity rather than crossing time.
    ///
    /// Working per pixel rather than per strip keeps this small: the S3 has under
    /// 8 KB of executable RAM for the whole library.
    #[inline(never)]
    pub fn pixel(&self, i: u32) -> u32 {
        let n = (self.len as u32).max(1);
        let ph = self.phase;
        let size = if self.size != 0 { self.size as u32 } else { 8 };
        let along = i * 255 / n;
        // Brightness `d` pixels behind the head of a chase, comet or eye
        let tail = |d: u32| 255 - (d * 255 / size).min(255);
        let lit = |on: bool| if on { 255 } else { 0 };

        // Each effect picks a position on the palette, used when the colour is 0,
        // and a brightness
        let mut color = self.color_cur;
        let (pos, bri) = match self.fx {
            FX_OFF => (0, 0),
            FX_CUSTOM => return self.manual.get(i as usize).copied().unwrap_or(0),
            FX_BREATHE => (ph / 128, triangle(ph / 4)),
            FX_CHASE => (along, tail((i + n - ph / 32 % n) % n)),
            FX_COMET => (ph / 32, tail((ph / 32 % n + n - i) % n)),
            FX_LARSON => {
                let span = (n - 1).max(1);
                let step = ph / 16 % (2 * span);
                let eye = if step > span { 2 * span - step } else { step };
                (ph / 128, tail(i.abs_diff(eye)))
            }
            FX_RAINBOW => {
                color = 0;
                (along + ph / 16, 255)
            }
            FX_SPARKLE => {
                let h = noise(i, ph / 128);
                (h >> 8, lit(h & 0xFF < self.speed() / 2 + 1))
            }
            FX_GAUGE => {
                // Fill the first fx_val/255 of the strip: in the colour, else with
                // the palette, else (custom palette 0) in a battery gradient, red
                // when empty to green when full. A speed pulses the fill.
                let val = self.fx_val as u32;
                if color == 0 && self.pal == 0 {
                    let g = if val < 51 { 0 } else { (val * 255 / 204).min(255) };
                    color = (255 - g) << 16 | g << 8;
                }
                let full = if self.spd != 0 { 140 + triangle(ph / 8) * 115 / 255 } else { 255 };
                (along, if i < (n * val).div_ceil(255) { full } else { 0 })
            }
            FX_STROBE => (ph / 64 * 61, lit(ph / 64 & 1 != 0)), // new hue per flash
            FX_FELONY => {
                let swap = ph / 48 & 1 != 0;
                color = if (i < n / 2) == swap { 0x0000FF } else { 0xFF0000 };
                (0, 255)
            }
            FX_THEATER => (along + ph / 64, lit((i + 3 - ph / 64 % 3) % 3 == 0)),
            FX_WIPE => {
                // Fill end to end, then wipe to black from the same end
                let step = ph / 32;
                let edge = step % (2 * n);
                let on = if edge < n { i <= edge } else { i > edge - n };
                ((step / (2 * n)).wrapping_mul(47), lit(on)) // new colour per fill
            }
            FX_WAVES => {
                // One wave picks the palette position, another the brightness, on
                // top of a floor so the strip shimmers instead of blinking
                let w1 = triangle(along * 2 + ph / 8);
                let w2 = triangle((along * 3 + 170 + 1024).wrapping_sub(ph / 12));
                let w3 = triangle(along + 85 + ph / 20);
                ((w1 + w3) / 2, 64 + w2 * 191 / 255)
            }
            FX_CANDLE => {
                // Smooth noise per pixel, interpolated between flicker steps
                if color == 0 {
                    color = 0xFF9329;
                }
                let (t, f) = (ph / 128, (ph & 127) * 2);
                let (b1, b2) = (noise(i, t) & 0xFF, noise(i, t + 1) & 0xFF);
                (0, 100 + (b1 * (255 - f) + b2 * f) / 255 * 155 / 255)
            }
            FX_HEARTBEAT => {
                // Strong thump, short gap, weaker thump, rest with a faint glow
                let b = match ph / 2 & 511 {
                    t @ 0..=95 => 255 - t * 255 / 96,
                    t @ 160..=239 => 180 - (t - 160) * 180 / 80,
                    _ => 0,
                };
                (ph / 128, b.max(16))
            }
            FX_TURN => {
                if color == 0 {
                    color = 0xFF6400;
                }
                // The centre pixel of an odd strip belongs to both sides. Splitting
                // it away would leave one side longer, and the two sweeps drifting.
                let half = n.div_ceil(2);
                let (side, reach) = match turn_mode(self) {
                    None => (0, 0),
                    Some((side, 1)) if ph / 256 & 1 == 0 => (side, 0),
                    Some((side, 2)) => {
                        let step = ph / 32 % sweep_period(half);
                        (side, if step < half { step + 1 } else { 0 })
                    }
                    Some((side, _)) => (side, half),
                };
                // Pixels lit on each side, counted from the centre
                let left = side != 1 && i < half && i + reach >= half;
                let right = side != 0 && i >= n - half && i < n - half + reach;
                (0, lit(left || right))
            }
            // FX_SOLID and unknown ids
            _ => (ph / 128, 255),
        };
        if color == 0 {
            color = self.palette_at(pos);
        }
        scale(color, bri)
    }
}
