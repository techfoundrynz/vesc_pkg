# Build the sibling firmware's LispBM test runner without writing into it.
# make -f tests/lispbm.mk /tmp/fa_lbm_runner
LISPBM := ../../vesc_express/main/lispBM
LBM_TEST_RUNNER ?= /tmp/fa_lbm_runner
include $(LISPBM)/lispbm.mk

CARGO ?= cargo
FA_NATIVE := native/target/host/debug/librust_lib.a
HOST_IF := ../c_libs/express/rust

.PHONY: FORCE
$(FA_NATIVE): FORCE
	cd native && $(CARGO) build --locked --target-dir target/host

$(LBM_TEST_RUNNER): tests/lispbm_runner.c tests/native_iface.c $(HOST_IF)/host_if.h $(FA_NATIVE) $(LISPBM_SRC) $(LISPBM_H) $(LISPBM)/tests/test_lisp_code_cps.c
	gcc -O0 -std=gnu99 -I$(HOST_IF) -I../c_libs -c tests/native_iface.c -o $@.iface.o
	gcc -O0 -std=gnu99 -DLBM64 -DFULL_RTS_LIB -DLBM_USE_DYN_FUNS -DLBM_USE_DYN_MACROS -DLBM_USE_DYN_LOOPS -DLBM_USE_DYN_ARRAYS $(LISPBM_SRC) $(LISPBM)/platform/linux/src/platform_mutex.c $(LISPBM)/platform/linux/src/platform_timestamp.c tests/lispbm_runner.c $@.iface.o $(FA_NATIVE) $(LISPBM_INC) -I$(LISPBM)/platform/linux/include -lpthread -ldl -lm -o $@
