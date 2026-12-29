ESP_TARGET ?= esp32c3

ARCH = esp32
TARGET = fa_cfg_$(ESP_TARGET)

SOURCES = code.c buffer.c ../conf/confparser.c ../conf/confxml.c

CFLAGS += -I. -I../conf
# S3 executable RAM is scarce: accidental double intermediates pull in a large
# software arithmetic implementation even though config values are floats.
CFLAGS += -Werror=double-promotion

RUST_CRATE = ../native

VESC_C_LIB_PATH=../../c_libs/
include $(VESC_C_LIB_PATH)rules.mk
include $(VESC_C_LIB_PATH)express/rust.mk

ifneq ($(filter $(ESP_TARGET),esp32 esp32s3),)
# Append the constant data after the part the firmware copies to RAM on these
# chips. ext-facfg-flash then points the library at it.
default: append-flash-data
.PHONY: append-flash-data
append-flash-data: $(TARGET) flash_data.o
	$(OBJCOPY) -O binary -j .rodata.cfg_lookup flash_data.o $(TARGET).lookup
	$(OBJCOPY) -O binary -j .rodata.data_faconfig_ ../conf/confxml.o $(TARGET).xml
	cat $(TARGET).lookup $(TARGET).xml >> $(TARGET).bin
	rm $(TARGET).lookup $(TARGET).xml
endif
