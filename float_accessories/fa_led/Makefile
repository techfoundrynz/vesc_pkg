ESP_TARGET ?= esp32c3

ARCH = esp32
TARGET = fa_led_$(ESP_TARGET)

RUST_CRATE = .

VESC_C_LIB_PATH=../../c_libs/
include $(VESC_C_LIB_PATH)rules.mk
include $(VESC_C_LIB_PATH)express/rust.mk
