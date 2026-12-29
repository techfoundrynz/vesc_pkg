# Adds a Rust crate to a VESC Express native library. Set RUST_CRATE to the crate
# directory and include this after rules.mk. The crate must build a staticlib
# called rust_lib. See rust/src/lib.rs for what a library can and cannot do.
#
# Needs the Espressif Rust toolchain (cargo install espup; espup install), as
# upstream Rust cannot target the Xtensa chips yet.

CARGO ?= cargo +esp

RUST_TARGET_esp32    := xtensa-esp32-none-elf
RUST_TARGET_esp32s3  := xtensa-esp32s3-none-elf
RUST_TARGET_esp32c3  := riscv32imc-unknown-none-elf
RUST_TARGET_esp32c6  := riscv32imac-unknown-none-elf
RUST_TARGET_esp32p4  := riscv32imafc-unknown-none-elf
RUST_TARGET_esp32s31 := riscv32imafc-unknown-none-elf
RUST_TARGET          := $(RUST_TARGET_$(ESP_TARGET))

RUST_LIB := $(RUST_CRATE)/target/$(ESP_TARGET)/$(RUST_TARGET)/release/librust_lib.a
LDGROUP  += $(RUST_LIB)

ifeq ($(LOAD_MODEL),ram)
# The code goes in scarce executable RAM. These two optimisations keep more values
# alive than Xtensa has registers for, which costs ~3% in spills.
RUST_BUILD_FLAGS := -Cllvm-args=-disable-lsr -Cllvm-args=-disable-machine-licm
else
RUST_BUILD_FLAGS := -Crelocation-model=pic
endif

.PHONY: rust-build rust-check
rust-build:
	cd $(RUST_CRATE) && ESP_TARGET=$(ESP_TARGET) RUSTFLAGS="$(RUST_BUILD_FLAGS)" \
		$(CARGO) build --release --locked -Zbuild-std=core \
		--target $(RUST_TARGET) --target-dir target/$(ESP_TARGET)

$(RUST_LIB): rust-build ;
$(ELF): $(RUST_LIB)

rust-check: $(ELF)
	@if $(NM) $(ELF) | grep panicking; then \
		echo "error: $(ELF): a panic is reachable"; rm -f $(ELF); exit 1; fi
ifneq ($(LOAD_MODEL),ram)
	@if $(CROSS)size -A $(ELF) | awk '$$1 ~ /^\.(data|bss|got)/ && $$2 > 0' | grep .; then \
		echo "error: $(ELF): writable data or static pointers do not work in place from flash"; \
		rm -f $(ELF); exit 1; fi
endif

$(TARGET): rust-check
