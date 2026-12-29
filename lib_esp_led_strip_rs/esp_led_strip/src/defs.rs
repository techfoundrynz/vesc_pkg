//! Ids shared with Lisp. gen_defs.py mirrors the FX_, PAL_, TYPE_, TIMING_ and
//! TURN_ names here, with their comments, into esp_led_defs.lisp; a stale mirror
//! selects the wrong effect silently.

#![allow(dead_code)] // some are only used from Lisp

pub const FX_OFF: u8 = 0; // all pixels off (ignores the colour) - the zeroed default
pub const FX_CUSTOM: u8 = 1; // consumer-supplied pixels (ext-esp_led-seg-pixel / -pixels)
pub const FX_SOLID: u8 = 2; // full strip of the segment colour (or palette if colour = 0)
pub const FX_BREATHE: u8 = 3;
pub const FX_CHASE: u8 = 4;
pub const FX_RAINBOW: u8 = 5;
pub const FX_SPARKLE: u8 = 6;
pub const FX_COMET: u8 = 7;
pub const FX_GAUGE: u8 = 8; // fill by the fx_val param; battery gradient when color = 0
pub const FX_STROBE: u8 = 9; // hard on/off flash
pub const FX_LARSON: u8 = 10; // bouncing eye with tail (knight rider)
pub const FX_FELONY: u8 = 11; // halves alternate red/blue
pub const FX_THEATER: u8 = 12; // marquee - every third pixel, marching
pub const FX_WIPE: u8 = 13; // fill end-to-end, then wipe to black
pub const FX_WAVES: u8 = 14; // overlapping slow waves (pacifica-like)
pub const FX_CANDLE: u8 = 15; // warm uneven flicker
pub const FX_HEARTBEAT: u8 = 16; // thump-thump double pulse
pub const FX_TURN: u8 = 17; // turn signal - the fx_val param selects the mode (see below)

// Turn-signal modes for FX_TURN, in the segment's fx_val. The strip splits at its
// centre; a mode picks a side and a style. (mode - 1) / 3 is the side and
// (mode - 1) % 3 the style: 0 solid, 1 blink, 2 sweep centre -> edge.

pub const TURN_OFF: u8 = 0;
pub const TURN_LEFT_SOLID: u8 = 1;
pub const TURN_LEFT_BLINK: u8 = 2;
pub const TURN_LEFT_SWEEP: u8 = 3;
pub const TURN_RIGHT_SOLID: u8 = 4;
pub const TURN_RIGHT_BLINK: u8 = 5;
pub const TURN_RIGHT_SWEEP: u8 = 6;
pub const TURN_HAZARD_SOLID: u8 = 7;
pub const TURN_HAZARD_BLINK: u8 = 8;
pub const TURN_HAZARD_SWEEP: u8 = 9;

// Colour byte layouts on the wire
pub const TYPE_GRB: u8 = 0;
pub const TYPE_RGB: u8 = 1;
pub const TYPE_GRBW: u8 = 2;
pub const TYPE_RGBW: u8 = 3;
pub const TYPE_WRGB: u8 = 4; // white first (WS2814 and friends)

// Wire timing presets, forwarded to the firmware driver
pub const TIMING_GENERIC: u8 = 0;
pub const TIMING_WS2812B: u8 = 1;
pub const TIMING_WS2815: u8 = 2;
pub const TIMING_SK6812: u8 = 3;
pub const TIMING_SK6815: u8 = 4;

// 4 anchor colours interpolated across positions 0..255. A palette's id is its row
// + 1, as 0 is the segment's custom palette. Keep the rows in id order.
pub static PALETTES: [[u32; 4]; 18] = [
    [0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF], // PAL_RGBW      rgbw-ish
    [0xFF0000, 0xFF8000, 0xFFFF00, 0xFF0000], // PAL_FIRE      fire
    [0x0000FF, 0x00FFFF, 0x00FF80, 0x0000FF], // PAL_OCEAN     ocean
    [0xFF00FF, 0x8000FF, 0x0080FF, 0xFF00FF], // PAL_NEON      neon
    [0xFFFFFF, 0xFF4000, 0x400000, 0x000000], // PAL_EMBER     ember
    [0x00FF00, 0xFFFF00, 0xFF0000, 0x00FF00], // PAL_TRAFFIC   traffic
    [0xFFFFFF, 0x000000, 0xFFFFFF, 0x000000], // PAL_STROBE    strobe
    [0x1030FF, 0xFFFFFF, 0x1030FF, 0x001040], // PAL_POLICE    police-blue
    [0x0B1D51, 0xFF6A00, 0xFFD700, 0x2A0E4F], // PAL_SUNSET    sunset
    [0x000000, 0x8B0000, 0xFF4500, 0xFFFFE0], // PAL_LAVA      lava
    [0x01411F, 0x00FFB2, 0x7A00FF, 0x013220], // PAL_AURORA    aurora
    [0x013220, 0x2E8B57, 0x9ACD32, 0x013220], // PAL_FOREST    forest
    [0x8000FF, 0xFF4000, 0xFF00A0, 0x0040FF], // PAL_PARTY     party
    [0x001F5C, 0x00BFFF, 0xFFFFFF, 0x001F5C], // PAL_ICE       ice
    [0xFF6A00, 0x1A001A, 0x8000FF, 0x000000], // PAL_HALLOWEEN halloween
    [0xFF0000, 0x00FF00, 0xFFC000, 0x0000FF], // PAL_CHRISTMAS christmas (c9)
    [0xFFB3BA, 0xBAFFC9, 0xBAE1FF, 0xFFFFBA], // PAL_PASTEL    pastel
    [0xFF2E6A, 0xFFC0CB, 0xFFF0F5, 0xC71585], // PAL_SAKURA    sakura
];
