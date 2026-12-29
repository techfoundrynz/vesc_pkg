; Characterization of LED segment setup, the flush cache and PWM highbeams,
; recording every lib call. Loaded after the real LED module by test_led.py.
(defun dbg-warn (text) nil)
(defun dbg-err (text) (log-call (list 'err text)))
(defun expect (actual wanted)
    (if (not (eq actual wanted)) (exit-error (to-str (list actual 'wanted wanted)))))

; Status alone on pin 5; front, rear and the button chained on pin 6. The rear's
; own timing loses to the chain's first strip; the button adopts the chain's
; colour order. Front embedded highbeam at 3 and 9; 20 is past the footprint.
(def config '(
    ("led-status-pin" . 5) ("led-status-num" . 10) ("led-status-type" . 0)
    ("led-status-timing" . 1) ("led-status-reversed" . 0)
    ("led-front-pin" . 6) ("led-front-num" . 8) ("led-front-type" . 2)
    ("led-front-timing" . 2) ("led-front-reversed" . 1)
    ("led-front-highbeam-mode" . 2) ("led-front-highbeam-pos" . 0xFF140903u32)
    ("led-rear-pin" . 6) ("led-rear-num" . 12) ("led-rear-type" . 2)
    ("led-rear-timing" . 3) ("led-rear-reversed" . 0)
    ("led-rear-highbeam-mode" . 1) ("led-rear-highbeam-pin" . 7)
    ("led-footpad-timing" . 0) ("led-footpad-pin" . 8) ("led-footpad-num" . 4)
    ("led-button-pin" . 6) ("led-button-timing" . 1)))
(defun test-cfg-get (name) (or (assoc config name) 0))
(defun get-config (key) (test-cfg-get (sym2str key)))
(defun lighting-release () (log-call '(release)))

(led-start)
(expect led-segs '(0 1 2 -1 3))
(def setup-calls '((release) (deinit)
    (def 0 5 0 10 0 0)
    (def 1 6 2 8 0 1) (ovdef 1 3u32 9u32)
    (def 2 6 2 12 10 1)
    (def 3 6 2 1 22 1)
    (init 4) (fps 60) (fade 1 10) (fade 2 10)
    (rev 0 0) (rev 1 1) (rev 2 0)
    (pwm 1 7)))
(expect calls setup-calls)
; Only once, until a teardown, which stops the PWM channels it started.
(led-start)
(expect calls setup-calls)
(setq calls nil)
(led-teardown)
(expect calls '((deinit) (pwmstop 1)))
(led-start)
(expect (rest (rest calls)) setup-calls)
(expect (hb-positions (+ 1 (shl 2 8) (shl 0xFF 16) (shl 0xFF 24)) 4) '(1 2))
(expect (hb-positions -1 4) nil)

; A chain the library refuses leaves only the PWM highbeams, and is not retried.
(defun test-led-init (n) (exit-error 'refused))
(led-teardown)
(setq calls nil)
(led-start)
(expect led-setup-done t)
(expect (ix (reverse calls) 0) '(pwm 1 7))
(ext-test-time 10.0)
(expect (ext-fa-led-tick led-output nil nil nil nil nil nil 1 1 0 0 0 0 0 0 0 0 1.0 1.0 1.0 1.0) 0x40)
(check t)
