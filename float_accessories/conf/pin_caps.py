"""Chip GPIO capabilities from ESP-IDF v5.5.4 soc/<target>/soc_caps.h.

These are SoC capabilities, not board wiring or flash/PSRAM reservations.
ESP32 and S31 capabilities come from ESP-IDF v6.1. Gaps are inclusive pairs of
unavailable GPIOs. All targets except ESP32 have the same input and output masks.

ESP32 has two exceptions. GPIO 6-11 are excluded although the chip has them: they
are the SPI flash bus on every common module, and C3-oriented defaults (7, 8, 9)
fall on them, so driving one would crash the board on each boot. GPIO 34-39 are
allowed but input only: they suit UART RX, not LED data or PWM.
"""
TARGETS = {
    "esp32": {"max": 39, "gap": [6, 11, 24, 24, 28, 31]},
    "esp32c3": {"max": 21, "gap": []},
    "esp32c6": {"max": 30, "gap": []},
    "esp32s3": {"max": 48, "gap": [22, 25]},
    "esp32s31": {"max": 61, "gap": [29, 29, 41, 41]},
    "esp32p4": {"max": 54, "gap": []},
}


def valid_pins(target):
    caps = TARGETS[target]
    gaps = list(zip(caps["gap"][::2], caps["gap"][1::2]))
    return [pin for pin in range(caps["max"] + 1) if not any(a <= pin <= b for a, b in gaps)]
