; What ext-fa-led-tick decided, read by led-apply. Above @const-start, as native code
; cannot write to a buffer in the constant heap.
(def led-output (bufcreate 80))

@const-start

; LED control. The esp_led_strip native lib owns the framebuffers, render thread and
; driver; the fa_led native lib (../fa_led) decides what every strip shows. This module
; defines the strips and, every tick, hands fa_led the board's state and passes on
; what changed. Strips sharing a pin are chained by offset.
;
; A strip's timing config doubles as its enable: 0 = disabled, 1+ = preset + 1.
; Highbeam mode 1 drives a PWM pin, mode 2 drives LEDs embedded in the strip as
; overlay pixels, at the positions packed one per byte in highbeam-pos, mapped
; onto the configured min-max drive range.

; The settings fa_led needs, in the order of Settings in ../fa_led/src/lights.rs. The
; strips' segments go before them.
(def led-setting-keys '(
    led-status-type led-front-type led-rear-type led-footpad-type
    led-status-white-output led-front-white-output led-rear-white-output led-footpad-white-output
    led-front-highbeam-mode led-rear-highbeam-mode
    led-front-highbeam-pin led-rear-highbeam-pin
    led-mode led-mode-idle led-mode-startup led-mode-status led-mode-button
    led-mall-grab-enabled led-brake-light-enabled led-show-battery-charging
    idle-timeout idle-timeout-shutoff
    led-front-highbeam-min led-rear-highbeam-min
    led-front-highbeam-max led-rear-highbeam-max
    led-brake-light-min-amps led-max-brightness led-dim-on-highbeam-ratio
))

; A setting of one strip, e.g. (strip-config "front" "pin")
(defun strip-config (strip key) (ext-facfg-get (str-merge "led-" strip "-" key)))

; ---- Segment setup ------------------------------------------------------
; Chain state, rebuilt on every led-setup-segments. Module-level so the per-strip
; work below can be one function called five times.
(def seg-idx 0)
(def pin-offsets nil) ; assoc pin -> next chain offset
(def pin-timings nil) ; assoc pin -> chain timing preset
(def pin-types nil)   ; assoc pin -> chain colour order

(defun next-offset (pin len) {
    (var entry (assoc pin-offsets pin))
    (var off (if (eq entry nil) 0 entry))
    (setq pin-offsets (acons pin (+ off len) pin-offsets))
    off
})

; Segments chained on one pin share one data line, so the whole chain uses the
; timing of the first strip defined on that pin. Config timing values are
; esp_led preset + 1 (0 = strip disabled).
(defun chain-timing (pin timing) {
    (var entry (assoc pin-timings pin))
    (if (eq entry nil) {
        (setq pin-timings (acons pin (- timing 1) pin-timings))
        (- timing 1)
    } entry)
})

; The chain's colour order, claimed by the first strip on the pin. Strips with a
; colour-order setting keep their own - the lib allows different byte orders along
; a chain, only pixel width has to agree. Recorded for the button LED, which has
; no setting of its own: hardcoded GRB behind an RGBW strip is exactly the
; disagreement the lib refuses, and it refuses the whole chain.
(defun chain-type (pin type) {
    (var entry (assoc pin-types pin))
    (if (eq entry nil) {
        (setq pin-types (acons pin type pin-types))
        type
    } entry)
})

; Logged unconditionally at DBG-LED: "my strip doesn't light up" is almost always
; a segment that was never defined because timing was 0, the pin was -1 or the
; LED count was 0 - and that is invisible from the outside.
(defun log-skip (name pin num timing)
    (if (dbg-active DBG-LED) (dbg-line (list "led seg -" name "pin" pin "n" num "tim" timing))))

; Embedded highbeam positions, unpacked from the config int: one per byte, 255 =
; unused. Filtered against the strip rather than passed through - the lib
; type-errors on a position at or past the segment footprint, and an unhandled one
; took the LED loop down for good (respawned every second, strips dark). Reachable
; from the UI by lowering an LED count under a preset's positions. Two passes,
; because dropping one shrinks the footprint the rest are measured against.
; Duplicates are left alone: they cost one tail pixel the renderer never fills.
(defun hb-positions (packed num) {
    (var lst nil)
    (looprange k 0 4 {
        (var p (bitwise-and (shr packed (* k 8)) 0xFF))
        (if (!= p 0xFF) (setq lst (append lst (list p))))
    })
    ; Anything still out of range after two passes is caught by led-start's trap.
    (looprange k 0 2 {
        (var limit (+ num (length lst)))
        (var keep nil)
        (loopforeach p lst (if (< p limit) (setq keep (append keep (list p)))))
        (if (< (length keep) (length lst)) (dbg-warn "led hb pos range"))
        (setq lst keep)
    })
    lst
})

(defun overlay-def (seg ps) {
    (cond
        ((= (length ps) 1) (ext-esp_led-seg-overlay-def seg (ix ps 0)))
        ((= (length ps) 2) (ext-esp_led-seg-overlay-def seg (ix ps 0) (ix ps 1)))
        ((= (length ps) 3) (ext-esp_led-seg-overlay-def seg (ix ps 0) (ix ps 1) (ix ps 2)))
        ((= (length ps) 4) (ext-esp_led-seg-overlay-def seg (ix ps 0) (ix ps 1) (ix ps 2) (ix ps 3)))
    )
})

; Define one strip, or not. Returns the index it claimed, or -1. Configured means
; timing, pin and count are all set, so the skip logs all three. The button LED has
; no LED count setting - it is always one pixel - and no colour order setting: see
; chain-type.
(defun led-def-strip (name has-highbeam) {
    (var button (eq name "button"))
    (var timing (strip-config name "timing"))
    (var pin (strip-config name "pin"))
    (var num (if button 1 (strip-config name "num")))
    (if (not (and (> timing 0) (>= pin 0) (> num 0))) {
        (log-skip name pin num timing)
        -1
    }{
        ; Overlay pixels sit inside the segment's footprint, so they have to be
        ; counted in the offset the next strip on this chain starts at.
        (var ps (if (and has-highbeam (= (strip-config name "highbeam-mode") 2))
            (hb-positions (strip-config name "highbeam-pos") num) nil))
        (var off (next-offset pin (+ num (length ps))))
        (var tim (chain-timing pin timing))
        (var type (if button TYPE-GRB (strip-config name "type")))
        (var chained (chain-type pin type))
        (if button (setq type chained))
        (var i seg-idx)
        (if (dbg-active DBG-LED) {
            (dbg-line (list "led seg" i name "pin" pin "type" type "n" num "off" off "tim" tim))
            (if ps (dbg-line (list "led hb" name "pos" (to-str ps))))
        })
        (ext-esp_led-seg-def i pin type num off tim)
        (if ps (overlay-def i ps))
        (setq seg-idx (+ seg-idx 1))
        i
    })
})

; Start the lib on the defined segments; t when it is actually rendering, which
; is not the same as having defined segments: init rejects a chain whose
; segments disagree on colour depth or timing, and every strip goes dark
; together when it does. Reverse flags have to go on after init.
(defun led-start-lib () {
    (var started nil)
    (if (> seg-idx 0) {
        (var r (trap (ext-esp_led-init seg-idx)))
        (if (eq (ix r 0) 'exit-error)
            (dbg-err (str-merge "led init " (to-str r)))
            {
                (setq started t)
                (dbg DBG-LED (str-merge "led init " (str-from-n seg-idx "%d") " segs"))
            })
    } {
        ; Lighting is enabled but nothing was configured - the loop will run and
        ; do nothing at all, which looks identical to a crash.
        (dbg-warn "led no strip configured")
    })
    (if started {
        (ext-esp_led-fps 60)
        ; Front and rear ease their colour instead of switching it, so a reversal
        ; crossfades white/red rather than swapping in one frame. The rate is
        ; 32nds of the remaining gap per 33 ms at 60 fps, so 10 settles a full
        ; white-to-red swing in about 0.5 s. Left instant everywhere else: the
        ; status bar's colours are information, and an alarm that fades in reads
        ; as a slow alarm. The button LED is one pixel, so it has no reverse flag.
        (looprange i 1 3
            (if (>= (ix led-segs i) 0) (ext-esp_led-seg-color-fade (ix led-segs i) 10)))
        (looprange i 0 4
            (if (>= (ix led-segs i) 0)
                (ext-esp_led-seg-reverse (ix led-segs i) (strip-config (ix led-strips i) "reversed"))))
    })
    started
})

; A highbeam on its own PWM pin (mode 1): channel 0 front, 1 rear.
(defun hb-pwm-start (strip channel) {
    (var pin (strip-config strip "highbeam-pin"))
    (if (and (= (strip-config strip "highbeam-mode") 1) (>= pin 0)) {
        (pwm-start 1000 0.0 channel pin 10)
        (setq hb-pwm-channels (cons channel hb-pwm-channels))
    })
})

; Define the esp_led segments from the config. Strips sharing a pin become one
; chain: each next strip on the pin gets the accumulated pixel offset.
(defun led-setup-segments () {
    (ext-esp_led-deinit)
    (setq seg-idx 0)
    (setq pin-offsets nil)
    (setq pin-timings nil)
    (setq pin-types nil)
    ; In chain order
    (setq led-segs (map (fn (strip)
        (led-def-strip strip (or (eq strip "front") (eq strip "rear")))) led-strips))
    (var started (led-start-lib))
    (hb-pwm-start "front" 0)
    (hb-pwm-start "rear" 1)
    started
})

; Strip bring-up state. Globals rather than led-loop locals because setup()
; brings the strips up before the loop is spawned, and a loop respawned by
; its restart monitor must not deinit/reinit a strip that is already
; rendering - that shows up as a blink after every crash.
(def led-setup-done nil)

; Define and start the segments, then give fa_led its settings. Called from setup() so
; the strips light as early as they can, and by led-loop for the cases setup() did not
; cover. Idempotent.
(defun led-start ()
    (if (not led-setup-done) {
        ; A config change must wait for a fresh reply before following the ESC.
        (lighting-release)
        ; Trapped, and the flag is set either way. Leaving it clear so the next
        ; caller retries turned one config the lib refuses into a permanent
        ; deinit/redefine/throw cycle with the strips dark, because the LED
        ; loop's restart monitor respawns it every second. A settings change
        ; clears the flag through led-teardown and gets a real retry.
        (var r (trap (led-setup-segments)))
        (if (eq (ix r 0) 'exit-error) (dbg-err (to-str r)))
        (setq led-setup-done t)
        ; Without strips fa_led still drives the PWM highbeams.
        (ext-fa-led-setup (append
            (if (and (eq (ix r 0) 'exit-ok) (ix r 1)) led-segs '(-1 -1 -1 -1 -1))
            (map get-config led-setting-keys)))
    })
)

(defun led-teardown () {
    (setq led-setup-done nil)
    (ext-esp_led-deinit)
    (loopforeach channel hb-pwm-channels (pwm-stop channel))
    (setq hb-pwm-channels nil)
})

; ---- Tick ---------------------------------------------------------------

; Pass on what fa_led changed. Bits 0-4 are the strips in order, 5-6 the front and rear
; highbeams, 7-8 the light and highbeam switches, toggled by a press in mall grab. The
; offsets are those of Output in ../fa_led/src/lights.rs.
(defun led-apply (changes) {
    (if (!= (bitwise-and changes 0x180) 0) {
        ; To the config, not just the variable: apply-config reloads both on every
        ; settings write. Persisted via control-store-pending, so a burst of presses
        ; costs one NVS write.
        (if (!= (bitwise-and changes 0x80) 0) {
            (setq led-on (if (= led-on 1) 0 1))
            (set-config 'led-on led-on)
        })
        (if (!= (bitwise-and changes 0x100) 0) {
            (setq led-highbeam-on (if (= led-highbeam-on 1) 0 1))
            (set-config 'led-highbeam-on led-highbeam-on)
        })
        (setq control-store-pending (systime))
        (if (dbg-active DBG-LED)
            (dbg-line (list "led mallgrab press on" (to-i led-on) "hb" (to-i led-highbeam-on))))
    })
    (looprange strip 0 5
        (if (!= (bitwise-and changes (shl 1 strip)) 0) {
            (var o (* strip 12))
            (var seg (bufget-u8 led-output (+ o 11)))
            ; One call, not five: seg-look sets the whole appearance under a single
            ; lock acquisition in the lib.
            (ext-esp_led-seg-look seg (bufget-u8 led-output (+ o 4)) (bufget-u8 led-output (+ o 5))
                (bufget-u32 led-output o 'little-endian) (bufget-u8 led-output (+ o 6))
                (bufget-u8 led-output (+ o 10)) (bufget-u16 led-output (+ o 8) 'little-endian))
            (ext-esp_led-seg-fx-val seg (bufget-u8 led-output (+ o 7)))
        }))
    (looprange side 0 2
        (if (!= (bitwise-and changes (shl 0x20 side)) 0) {
            (var o (+ 60 (* side 8)))
            (var drive (bufget-f32 led-output (+ o 4) 'little-endian))
            (if (member side hb-pwm-channels)
                (pwm-set-duty drive side)
                (ext-esp_led-seg-overlay (ix led-segs (+ side 1))
                    (bufget-u32 led-output o 'little-endian) (to-i drive)))
        }))
})

; Every value is read here, once per tick, whatever fa_led needs of it. A provider that
; supplies lighting values replaces the local brightness settings.
(defun led-tick () {
    (var follow (lighting-override-active))
    (var changes (ext-fa-led-tick led-output
        (vehicle-fresh) (integration-selected) (battery-data-fresh) handtest-mode
        bms-is-charging bms-charger-just-plugged
        led-on led-highbeam-on state switch-state sat-t
        rpm pitch-angle tot-current duty-cycle-now battery-percent-remaining
        (if follow lighting-ride led-brightness)
        (if follow lighting-idle led-brightness-idle)
        (if follow lighting-status led-brightness-status)
        (if follow lighting-ride led-brightness-highbeam)))
    (if (!= changes 0) (led-apply changes))
})

(defun led-direction () (bufget-i8 led-output 77))

; Edge-triggered: the effective mode, direction, highbeams (1 front, 2 rear) and the
; on/off state are what people actually ask about ("why did my lights change?"), and
; they only move a handful of times per ride.
(defun led-dbg-report () {
    (var now (list "led mode" (bufget-u8 led-output 76) "dir" (led-direction)
        "hb" (bufget-u8 led-output 78) "mg" (bufget-u8 led-output 79) "on" (to-i led-on)))
    (if (not (eq now dbg-prev-led)) {
        (setq dbg-prev-led now)
        (dbg-line now)
    })
    (if (dbg-due 'led-state 5.0)
        (dbg-line (list "led bri" (bufget-u8 led-output 22) (bufget-u8 led-output 34) (bufget-u8 led-output 10)
            "src" (if (lighting-override-active) "provider" "local")
            "age" (secs-since can-last-activity-time))))
})

; ---- Pace --------------------------------------------------------------

(defun led-tick-pace (t-start) {
    (var work (- (secs-since 0) t-start))
    (var time-to-wait (- led-next-run-time (secs-since 0)))
    (if (> time-to-wait 0)
        (yield (* time-to-wait 1000000))
        {
        ; Not keeping up: effects stutter. A small `work` with a large overrun
        ; means the evaluator is being held by another thread rather than this
        ; loop being slow. Reported past a quarter-period only, with a miss
        ; count, so scheduler jitter does not read like a stall.
            (setq dbg-led-overruns (+ dbg-led-overruns 1))
            (if (and (> (- 0 time-to-wait) (* led-loop-delay-sec 0.25))
                     (dbg-tick DBG-LED 'led-loop 5.0)) {
                (dbg-line (list "WARN led overrun" (- 0 time-to-wait) "n" dbg-led-overruns
                    "want" led-loop-delay-sec "work" work))
                (setq dbg-led-overruns 0)
            })
            (setq led-next-run-time (secs-since 0))
        }
    )
    (setq led-next-run-time (+ led-next-run-time led-loop-delay-sec))
})

; ---- The loop ----------------------------------------------------------

; A zero rate would divide by zero and put the loop into a crash/restart cycle with
; the LEDs stuck on the last frame.
(defun led-load-rate () (setq led-loop-delay-sec (/ 1.0 (max 1 (get-config 'led-loop-delay)))))

(defun led-loop () {
    (led-start)
    (led-load-rate)
    (setq led-next-run-time (secs-since 0))

    (loopwhile (not led-exit-flag) {
        (var t-start (secs-since 0))
        (if (!= dbg-mask 0) (setq dbg-ticks-led (+ dbg-ticks-led 1)))
        ; Rebuild the segments in place after a settings change.
        (if led-reinit-flag {
            (dbg DBG-LED "led reinit")
            (led-teardown)
            (led-start)
            (led-load-rate)
            (setq led-reinit-flag nil)
        })
        (led-tick)
        (if (dbg-active DBG-LED) (led-dbg-report))
        (led-tick-pace t-start)
    })

    (led-teardown)
    (setq led-exit-flag nil)
})

@const-end
