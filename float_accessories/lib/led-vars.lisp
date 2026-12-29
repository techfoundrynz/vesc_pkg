@const-start

; LED state. The esp_led_strip native lib renders and the fa_led native lib decides what
; to show; this is what the LED module itself keeps.

; esp_led effect / palette / type / timing / turn-mode ids are defined once in
; the esp_led_strip library (../lib_esp_led_strip_rs/esp_led_defs.lisp) and imported
; by float_accessories.lisp before this module, so they cannot drift from the
; lib's own.

; Strips in chain order, and the esp_led segment index of each, -1 when not present
(def led-strips '("status" "front" "rear" "footpad" "button"))
(def led-segs '(-1 -1 -1 -1 -1))
; PWM channels started for highbeams
(def hb-pwm-channels nil)

; Set by led-loop
(def led-loop-delay-sec 0.02)
(def led-next-run-time 0)

@const-end
