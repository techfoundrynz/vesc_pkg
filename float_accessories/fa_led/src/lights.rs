//! What the lights show: follows the board's movement and use, then picks a pattern,
//! colour and brightness for each strip. Pure logic, no firmware calls.

use crate::defs::*;

/// The strips, in the order Lisp defines them
pub const STATUS: usize = 0;
pub const FRONT: usize = 1;
pub const REAR: usize = 2;
pub const FOOTPAD: usize = 3;
pub const BUTTON: usize = 4;
pub const STRIPS: usize = 5;

/// White on any strip. RGBW strips can choose which LEDs make it.
const WHITE: u32 = 0xFFFFFFFF;

const PAL_RGBW: u8 = 1;
const PAL_NEON: u8 = 4;

/// The appearance of a strip
#[repr(C, align(4))]
#[derive(Clone, Copy)]
pub struct Look {
    pub color: u32,
    pub effect: u8,
    pub palette: u8,
    pub speed: u8,
    pub value: u8,
    /// Length of one cycle in ms, however long the strip is. Replaces speed when not 0.
    pub cycle: u16,
    pub brightness: u8,
    /// -1 when the strip has none
    pub segment: i8,
}

impl PartialEq for Look {
    fn eq(&self, other: &Look) -> bool {
        // Safety: three words without padding
        let words = |look: &Look| unsafe { core::mem::transmute::<Look, [u32; 3]>(*look) };
        words(self) == words(other)
    }
}

const fn look(effect: u8, palette: u8, color: u32, speed: u8, cycle: u16) -> Look {
    Look { color, effect, palette, speed, value: 0, cycle, brightness: 0, segment: -1 }
}
const fn solid(color: u32) -> Look {
    look(FX_SOLID, 0, color, 32, 0)
}

/// Everything a strip can show, as an index in LOOKS
#[derive(Clone, Copy, PartialEq)]
enum Show {
    Off,
    White,
    Red,
    Green,
    Blue,
    Yellow,
    Cyan,
    Magenta,
    Rainbow,
    SlowRainbow,
    Rave,
    Strobe,
    Larson,
    Felony,
    Breathe,
    Alarm,
    /// The half of the bar next to the pressed pad
    CyanHalf,
    RedHalf,
    /// Filled up to the value, from red when empty to green when full
    Gauge,
    ChargingGauge,
    GreenBar,
    YellowBar,
    RedBar,
    BlueBar,
}
use Show::*;

// The LED library keeps strips that share a cycle time in step, so each pattern has a
// time of its own. At 60 fps a cycle needs at least 100 ms to look right.
static LOOKS: [Look; 24] = [
    look(FX_OFF, 0, 0, 32, 0),
    solid(WHITE),
    solid(0xFF0000),
    solid(0x00FF00),
    solid(0x0000FF),
    solid(0xFFFF00),
    solid(0x00FFFF),
    solid(0xFF00FF),
    look(FX_RAINBOW, PAL_RGBW, 0, 0, 4224),
    look(FX_RAINBOW, PAL_RGBW, 0, 0, 16896),
    look(FX_RAINBOW, PAL_NEON, 0, 0, 614),
    look(FX_STROBE, 0, WHITE, 0, 211),
    look(FX_LARSON, 0, 0xFF0000, 0, 1000),
    look(FX_FELONY, 0, 0, 0, 792),
    look(FX_BREATHE, 0, 0x0000FF, 0, 1056),
    look(FX_STROBE, 0, 0xFF0000, 0, 176),
    look(FX_TURN, 0, 0x00FFFF, 0, 0),
    look(FX_TURN, 0, 0xFF0000, 0, 0),
    look(FX_GAUGE, 0, 0, 0, 0),
    look(FX_GAUGE, 0, 0, 32, 0),
    look(FX_GAUGE, 0, 0x00FF00, 0, 0),
    look(FX_GAUGE, 0, 0xFFFF00, 0, 0),
    look(FX_GAUGE, 0, 0xFF0000, 0, 0),
    look(FX_GAUGE, 0, 0x0000FF, 0, 0),
];

/// By LED mode: the strip facing the direction of travel, and the one behind
static PATTERNS: [[Show; 2]; 12] = [
    [White, Red],
    [White, Red], // the battery mode without battery data
    [Cyan, Magenta],
    [Blue, Green],
    [Yellow, Green],
    [Rainbow, Rainbow],
    [Strobe, Strobe],
    [Rave, Rave],
    [White, Rave],
    [Larson, Larson],
    [Felony, Felony],
    [SlowRainbow, SlowRainbow],
];

/// How long the startup pattern can show, in seconds since boot
const STARTUP: f32 = 3.0;
/// How long a new direction must last before the lights swap
const DIRECTION_DELAY: f32 = 0.25;
/// How long a pad must be off to be worth showing. Leaning drops one for a moment.
const FOOTPAD_DELAY: f32 = 0.25;
/// Keep the riding display this long at low speed, to cover a change of direction
const RIDING_HOLD: f32 = 1.0;
const RIDING_ERPM: f32 = 250.0;

const MODE_BATTERY: i32 = 1;

const STATE_WHEELSLIP: i32 = 3;
const STATE_UPSIDE_DOWN: i32 = 4;
const STATE_FLYWHEEL: i32 = 5;
const STATE_DISABLED: i32 = 15;
const BOTH_PADS: i32 = 3;

const HIGHBEAM_PWM: i32 = 1;
const HIGHBEAM_EMBEDDED: i32 = 2;

/// Numbers of settings, as below
pub const INTS: usize = 27;
pub const FLOATS: usize = 7;

/// From Lisp, in the order of led-setting-keys in ../../lib/led.lisp: first the whole numbers,
/// then the floats.
#[repr(C)]
pub struct Settings {
    /// Segment of each strip, -1 when it has none
    pub segment: [i32; STRIPS],
    /// Status, front, rear and footpad
    pub pixel_type: [i32; 4],
    pub white_output: [i32; 4],
    /// Front and rear
    pub highbeam_mode: [i32; 2],
    pub highbeam_pin: [i32; 2],
    pub mode: i32,
    pub mode_idle: i32,
    pub mode_startup: i32,
    pub mode_status: i32,
    pub mode_button: i32,
    pub mall_grab: i32,
    pub brake_light: i32,
    pub show_charging: i32,
    pub idle_timeout: i32,
    pub idle_shutoff: i32,
    pub highbeam_min: [f32; 2],
    pub highbeam_max: [f32; 2],
    pub brake_amps: f32,
    pub max_brightness: f32,
    /// How much of a strip's brightness is left when its highbeam is on
    pub highbeam_dim: f32,
}

impl Settings {
    /// The white a strip is set to make. The button has no such setting.
    fn white(&self, strip: usize) -> u32 {
        match (self.pixel_type.get(strip), self.white_output.get(strip)) {
            (Some(&t), _) if t < TYPE_GRBW as i32 => 0x00FFFFFF,
            (_, Some(1)) => 0xFF000000,
            (_, Some(2)) => 0x00FFFFFF,
            _ => WHITE,
        }
    }
}

/// What the board is doing
pub struct Inputs {
    /// Vehicle data is up to date
    pub fresh: bool,
    /// A vehicle integration is selected
    pub selected: bool,
    pub battery_fresh: bool,
    pub handtest: bool,
    pub charging: bool,
    pub charger_just_plugged: bool,
    pub led_on: bool,
    pub highbeam_on: bool,
    pub state: i32,
    /// 0 none, 1 left, 2 right, 3 both
    pub footpad: i32,
    /// Above 2 during pushback
    pub saturation: i32,
    pub erpm: f32,
    pub pitch: f32,
    pub current: f32,
    pub duty: f32,
    /// 0..1
    pub battery: f32,
    /// Brightness while riding, idle, of the status bar, and of the highbeam
    pub riding_brightness: f32,
    pub idle_brightness: f32,
    pub status_brightness: f32,
    pub highbeam_brightness: f32,
}

impl Inputs {
    fn running(&self) -> bool {
        self.fresh && (1..=5).contains(&self.state)
    }
    fn connecting(&self) -> bool {
        self.selected && !self.fresh
    }
    fn is(&self, state: i32) -> bool {
        self.fresh && self.state == state
    }
}

/// 0..1 as 0..255
#[inline(never)]
fn byte(v: f32) -> u8 {
    // The conversion limits it to what fits
    (v * 255.0) as u8
}

/// Smaller than f32::min, which also handles NaN
fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct Highbeam {
    /// For embedded LEDs
    pub color: u32,
    /// 0..1 on a pin, 0..255 for embedded LEDs
    pub drive: f32,
}

/// Bits of the result of `tick`: one per strip from bit 0, then one for the front and
/// one for the rear highbeam, then these.
pub const LED_TOGGLED: u32 = 1 << 7;
pub const HIGHBEAM_TOGGLED: u32 = 1 << 8;

/// What Lisp reads after a tick
#[repr(C)]
pub struct Output {
    looks: [Look; STRIPS],
    highbeams: [Highbeam; 2],
    // For the debug log
    mode: u8,
    direction: i8,
    /// 1 front, 2 rear
    highbeams_on: u8,
    mall_grab: bool,
}

/// Times are seconds since the event.
pub struct Lights {
    pub output: Output,
    /// Set when the LED library starts over, to report everything as changed
    pub resend: bool,

    /// 1 or -1
    direction: i32,
    committed_direction: i32,
    /// None when no change is pending
    direction_change: Option<f32>,
    mall_grab: bool,
    /// None when the footpad is not pressed in a mall grab
    press: Option<f32>,
    idle: f32,
    both_pads: f32,
    riding: f32,
}

impl Lights {
    /// Travel forward (1) or backward (-1). Start with this, as zero is neither.
    pub fn face(&mut self, direction: i32) {
        self.direction = direction;
        self.committed_direction = direction;
        self.direction_change = None;
    }

    /// Returns what changed. dt and uptime are in seconds.
    pub fn tick(&mut self, s: &Settings, input: &mut Inputs, dt: f32, uptime: f32) -> u32 {
        for age in [&mut self.idle, &mut self.both_pads, &mut self.riding] {
            *age += dt;
        }
        for age in [&mut self.direction_change, &mut self.press] {
            if let Some(age) = age {
                *age += dt;
            }
        }
        self.track_direction(input);
        let mut changes = self.track_mall_grab(s, input);

        let show_charging = input.charger_just_plugged
            || (s.show_charging == 1 && input.charging && !input.running());
        if input.running() || self.mall_grab || show_charging {
            self.idle = 0.0;
        } else {
            self.direction = 1;
        }

        // ---- Mode and brightness: later rules replace earlier ones
        let mut mode = s.mode;
        let mut brightness =
            if self.mall_grab { input.status_brightness } else { input.riding_brightness };
        if input.fresh && self.idle >= s.idle_timeout as f32 {
            mode = s.mode_idle;
            brightness = input.idle_brightness;
        }
        if input.is(STATE_FLYWHEEL) {
            brightness = input.idle_brightness;
        }
        let startup = input.connecting() && uptime < STARTUP;
        if startup {
            mode = s.mode_startup;
        }
        let brightness = min(brightness, s.max_brightness);
        let status_brightness = byte(min(input.status_brightness, s.max_brightness));

        // ---- Highbeams: only the strip that faces forward, which dims around it
        let forward = self.direction > 0;
        let highbeam = input.led_on
            && input.highbeam_on
            && (!input.selected || input.running())
            && input.state != STATE_FLYWHEEL;
        let drive = min(input.highbeam_brightness, s.max_brightness);
        let mut level = [status_brightness, 0, 0, byte(brightness), status_brightness];
        let mut highbeams_on = 0;
        for side in 0..2 {
            let strip = FRONT + side;
            let embedded = s.highbeam_mode[side] == HIGHBEAM_EMBEDDED;
            let on = highbeam && forward == (side == 0) && s.highbeam_mode[side] > 0;
            let mut want = Highbeam { color: s.white(strip), drive: 0.0 };
            let mut strip_brightness = brightness;
            if on {
                highbeams_on |= 1 << side;
                strip_brightness *= s.highbeam_dim;
                want.drive = drive;
                if embedded {
                    // Embedded LEDs may need a minimum before they light at all
                    let (low, high) = (s.highbeam_min[side], s.highbeam_max[side]);
                    want.drive = byte(low + (high - low) * drive) as f32;
                }
            }
            level[strip] = byte(strip_brightness);
            let present = if embedded {
                s.segment[strip] >= 0
            } else {
                s.highbeam_mode[side] == HIGHBEAM_PWM && s.highbeam_pin[side] >= 0
            };
            if present && (self.resend || self.output.highbeams[side] != want) {
                self.output.highbeams[side] = want;
                changes |= 1 << (STRIPS + side);
            }
        }

        // ---- Appearance
        let battery = byte(input.battery);
        let gauge = if input.charging { ChargingGauge } else { Gauge };
        let mut value = [battery; STRIPS];
        let mut show = [Off; STRIPS];
        (show[STATUS], value[STATUS]) = self.status_bar(s, input, gauge, battery);
        if input.led_on {
            let lights_off = input.fresh
                && input.state != STATE_DISABLED
                && input.state != STATE_FLYWHEEL
                && !input.handtest
                && self.idle > s.idle_shutoff as f32;
            let [head, mut tail] = if show_charging {
                [ChargingGauge; 2]
            } else if input.connecting() && !startup {
                [Breathe; 2]
            } else if input.is(STATE_DISABLED) {
                [Red; 2]
            } else if input.fresh && input.handtest {
                [Breathe; 2]
            } else if lights_off {
                [Off; 2]
            } else if (mode == MODE_BATTERY || self.mall_grab) && input.battery_fresh {
                [gauge; 2]
            } else {
                *PATTERNS.get(mode as usize).unwrap_or(&PATTERNS[0])
            };
            if s.brake_light == 1
                && input.running()
                && input.state != STATE_FLYWHEEL
                && input.current <= s.brake_amps
            {
                tail = Alarm;
            }
            (show[FRONT], show[REAR]) = if forward { (head, tail) } else { (tail, head) };
            if !lights_off {
                show[FOOTPAD] = Rainbow;
            }
            show[BUTTON] = if s.mode_button == 1 { gauge } else { Rainbow };
        }

        for strip in 0..STRIPS {
            let mut want = LOOKS[show[strip] as usize];
            want.segment = s.segment[strip] as i8;
            if want.color == WHITE {
                want.color = s.white(strip);
            }
            if want.effect != FX_OFF {
                want.brightness = level[strip];
            }
            if want.effect == FX_GAUGE || want.effect == FX_TURN {
                want.value = value[strip];
            }
            if want.segment >= 0 && (self.resend || self.output.looks[strip] != want) {
                self.output.looks[strip] = want;
                changes |= 1 << strip;
            }
        }
        self.output.mode = mode as u8;
        self.output.direction = self.direction as i8;
        self.output.highbeams_on = highbeams_on;
        self.output.mall_grab = self.mall_grab;
        self.resend = false;
        changes
    }

    fn track_direction(&mut self, input: &Inputs) {
        if !input.fresh {
            self.face(1);
        }
        if !input.fresh || input.state == STATE_WHEELSLIP {
            return;
        }
        let limit = if input.state == STATE_UPSIDE_DOWN { -100.0 } else { 100.0 };
        let mut now = self.direction;
        if input.erpm > limit {
            now = 1;
        }
        if input.erpm < -limit {
            now = -1;
        }
        self.direction_change = match self.direction_change {
            _ if now == self.committed_direction => None,
            None => Some(0.0),
            Some(age) if age >= DIRECTION_DELAY => {
                self.face(now);
                None
            }
            pending => pending,
        };
    }

    /// Mall grab is holding the board nose up. A short press of the footpad then
    /// switches the lights, a long press the highbeam.
    fn track_mall_grab(&mut self, s: &Settings, input: &mut Inputs) -> u32 {
        let held = input.fresh && !input.running() && input.pitch > 70.0;
        self.mall_grab = held && s.mall_grab == 1;
        if held && input.footpad == BOTH_PADS {
            self.press = self.press.or(Some(0.0));
            return 0;
        }
        match self.press.take() {
            Some(age) if held && age < 1.0 => {
                input.led_on = !input.led_on;
                LED_TOGGLED
            }
            Some(_) if held => {
                input.highbeam_on = !input.highbeam_on;
                HIGHBEAM_TOGGLED
            }
            _ => 0,
        }
    }

    /// Shown even when the lights are switched off, as it carries warnings
    fn status_bar(
        &mut self,
        s: &Settings,
        input: &Inputs,
        gauge: Show,
        battery: u8,
    ) -> (Show, u8) {
        if input.footpad == BOTH_PADS {
            self.both_pads = 0.0;
        }
        if input.erpm.abs() > RIDING_ERPM {
            self.riding = 0.0;
        }
        let left = (input.footpad == 1) == (s.mode_status == 0);
        let pressed = match input.footpad {
            BOTH_PADS => TURN_HAZARD_SOLID,
            _ if left => TURN_LEFT_SOLID,
            _ => TURN_RIGHT_SOLID,
        };
        if input.fresh && input.handtest {
            let level = match input.footpad {
                BOTH_PADS => 255,
                1 | 2 => 128,
                _ => 16,
            };
            (BlueBar, level)
        } else if input.is(STATE_DISABLED) {
            (Red, 0)
        } else if !input.selected {
            (if input.battery_fresh { gauge } else { Off }, battery)
        } else if !input.fresh {
            (Breathe, 0)
        } else if input.running() && self.riding < RIDING_HOLD {
            let released = input.state != STATE_FLYWHEEL
                && input.footpad != BOTH_PADS
                && self.both_pads > FOOTPAD_DELAY;
            let duty = input.duty.abs();
            if input.saturation > 2 {
                (Alarm, 0)
            } else if released {
                // With neither pad pressed there is no half to show
                (if input.footpad == 0 { Red } else { RedHalf }, pressed)
            } else if duty > 0.8 {
                (RedBar, byte(duty))
            } else {
                (if duty > 0.6 { YellowBar } else { GreenBar }, byte(duty))
            }
        } else if (1..=3).contains(&input.footpad) {
            (CyanHalf, pressed)
        } else {
            (gauge, battery)
        }
    }
}
