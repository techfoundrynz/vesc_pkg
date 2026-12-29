# Build the sibling firmware's LispBM test runner without writing into it.
# make -f tests/lispbm.mk /tmp/fa_lbm_runner
LISPBM := ../../vesc_express/main/lispBM
LBM_TEST_RUNNER ?= /tmp/fa_lbm_runner
include $(LISPBM)/lispbm.mk

CARGO ?= cargo
PYTHON ?= python3
FA_NATIVE := native/target/host/debug/librust_lib.a
FA_LED := fa_led/target/host/debug/librust_lib.a
HOST_IF := ../c_libs/express/rust

.PHONY: FORCE
$(FA_NATIVE): FORCE
	mkdir -p native/target/host/config
	$(PYTHON) tests/config_data.py native/target/host/config
	cd native && ESP_TARGET=esp32c3 FA_CONFIG=$(CURDIR)/native/target/host/config $(CARGO) build --locked --target-dir target/host

$(FA_LED): FORCE
	cd fa_led && ESP_TARGET=esp32c3 $(CARGO) build --locked --target-dir target/host

$(LBM_TEST_RUNNER): tests/lispbm_runner.c tests/native_iface.c $(HOST_IF)/host_if.h $(FA_NATIVE) $(FA_LED) $(LISPBM_SRC) $(LISPBM_H) $(LISPBM)/tests/test_lisp_code_cps.c
	gcc -O0 -std=gnu99 -I$(HOST_IF) -I../c_libs -c tests/native_iface.c -o $@.iface.o
	gcc -O0 -std=gnu99 -DLBM64 -DFULL_RTS_LIB -DLBM_USE_DYN_FUNS -DLBM_USE_DYN_MACROS -DLBM_USE_DYN_LOOPS -DLBM_USE_DYN_ARRAYS $(LISPBM_SRC) $(LISPBM)/platform/linux/src/platform_mutex.c $(LISPBM)/platform/linux/src/platform_timestamp.c tests/lispbm_runner.c $@.iface.o $(FA_NATIVE) $(FA_LED) -Wl,--allow-multiple-definition $(LISPBM_INC) -I$(LISPBM)/platform/linux/include -lpthread -ldl -lm -o $@
