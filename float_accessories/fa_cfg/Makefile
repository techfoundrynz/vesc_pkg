ESP_TARGET ?= esp32c3

ARCH = esp32
TARGET = fa_cfg_$(ESP_TARGET)

RUST_CRATE = ../native
# The directory with config.rs and config.bin, from native/src
export FA_CONFIG = ../../conf

VESC_C_LIB_PATH=../../c_libs/
include $(VESC_C_LIB_PATH)rules.mk
include $(VESC_C_LIB_PATH)express/rust.mk

ifeq ($(LOAD_MODEL),ram)
# Append the config data after the part the firmware copies to RAM on these chips.
# ext-facfg-flash then points the library at it.
default: append-config
.PHONY: append-config
append-config: $(TARGET)
	cat ../conf/config.bin >> $(TARGET).bin
endif
