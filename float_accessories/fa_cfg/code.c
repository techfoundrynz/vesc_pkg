/*
	Copyright 2026 VESC project

	This file is part of the VESC firmware.

	The VESC firmware is free software: you can redistribute it and/or modify
    it under the terms of the GNU General Public License as published by
    the Free Software Foundation, either version 3 of the License, or
    (at your option) any later version.

    The VESC firmware is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License
    along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

// Float Accessories package configuration as a VESC custom config.
//
// The config is described by conf/settings.xml, edited in VESC Tool's
// standard parameter UI (Float Accessories), serialized by the
// generated confparser and persisted in the firmware's eeprom-var storage.
// LispBM reads and writes the same config through the ext-facfg-*
// extensions; parameter names use the XML names, with '-' and '_' treated
// as equal so lisp code can pass its usual dashed symbols.

#include "express/vesc_c_if.h"

#include "conf_general.h"
#include "confparser.h"
#include "confxml.h"
#include "conf_lookup.h"
#include "pin_caps.h"

#include <string.h>

void bms_extensions_init(void);

HEADER

#define EEPROM_BASE_IDX 0
#define CONFIG_WORDS ((SERIALIZED_CONFIG_LENGTH - 1) / 4 + 1)

typedef struct {
	FaConfig cfg;
	volatile bool changed; // set when VESC Tool writes the config
#ifdef CFG_IN_FLASH
	// In flash, see ext_facfg_flash
	const cfg_lookup_t *lookup;
	uint8_t *xml;
#endif
} fa_data;

#ifdef CFG_IN_FLASH
#define cfg_names (((fa_data *)ARG)->lookup->names)
#define cfg_offsets (((fa_data *)ARG)->lookup->offsets)
#define cfg_types (((fa_data *)ARG)->lookup->types)
#define cfg_lengths (((fa_data *)ARG)->lookup->lengths)
#endif

static int first_invalid_pin(const FaConfig *cfg) {
	for (unsigned i = 0; i < CFG_FIELD_COUNT; i++) {
		if (cfg_types[i] == CFG_PIN) {
			int32_t pin;
			memcpy(&pin, (const uint8_t *)cfg + cfg_offsets[i], sizeof(pin));
			if (pin != -1 && !fa_gpio_valid(pin)) {
				return (int)i;
			}
		}
	}
	return -1;
}

// The generated defaults are shared by all chips. Unassign the ones this chip
// cannot use, or a fresh config could not be saved until each was corrected.
static void set_default_cfg(FaConfig *cfg) {
	confparser_set_defaults_faconfig(cfg);
	int field;
	while ((field = first_invalid_pin(cfg)) >= 0) {
		int32_t unassigned = -1;
		memcpy((uint8_t *)cfg + cfg_offsets[field], &unassigned, sizeof(unassigned));
	}
}

static void report_invalid_pin(int field) {
	VESC_IF->printf("facfg: invalid GPIO for this target: %s (use -1 to unassign)", cfg_names[field]);
}

static bool write_cfg_to_eeprom(fa_data *d) {
	int field = first_invalid_pin(&d->cfg);
	if (field >= 0) {
		report_invalid_pin(field);
		return false;
	}
	uint32_t buffer[CONFIG_WORDS];
	memset(buffer, 0, sizeof(buffer));

	int32_t written = confparser_serialize_faconfig((uint8_t *)buffer, &d->cfg);
	if (written > (int32_t)sizeof(buffer)) {
		VESC_IF->printf("facfg: serialized config too big");
		return false;
	}

	// Store the whole config in one NVS transaction (buffer is CONFIG_WORDS
	// u32 words; eeprom_var is a u32 union).
	if (!VESC_IF->store_eeprom_var(
			(eeprom_var *)buffer, EEPROM_BASE_IDX, CONFIG_WORDS)) {
		VESC_IF->printf("facfg: eeprom write failed");
		return false;
	}

	return true;
}

static void read_cfg_from_eeprom(fa_data *d) {
	uint32_t buffer[CONFIG_WORDS];

	bool read_ok = VESC_IF->read_eeprom_var(
		(eeprom_var *)buffer, EEPROM_BASE_IDX, CONFIG_WORDS);

	// Stored configs from a different layout must be restored from an XML
	// backup in VESC Tool, which matches fields by name.
	if (!read_ok || !confparser_deserialize_faconfig((uint8_t *)buffer, &d->cfg)) {
		VESC_IF->printf("facfg: no stored config, using defaults");
		set_default_cfg(&d->cfg);
	}
	// Keep stored values visible for correction, but runtime reads below map
	// invalid pins to unassigned. Loading never silently rewrites the backup.
	int field = first_invalid_pin(&d->cfg);
	if (field >= 0) {
		report_invalid_pin(field);
	}
}

// ---- Custom config interface (VESC Tool) --------------------------------

static int get_cfg(uint8_t *buffer, bool is_default) {
	fa_data *d = (fa_data *)ARG;

	if (is_default) {
		FaConfig *cfg = VESC_IF->malloc(sizeof(FaConfig));
		if (!cfg) {
			return 0;
		}
		set_default_cfg(cfg);
		int res = confparser_serialize_faconfig(buffer, cfg);
		VESC_IF->free(cfg);
		return res;
	}

	return confparser_serialize_faconfig(buffer, &d->cfg);
}

static bool set_cfg(uint8_t *buffer) {
	fa_data *d = (fa_data *)ARG;

	// Reject the entire update without partially replacing the running config.
	FaConfig *candidate = VESC_IF->malloc(sizeof(FaConfig));
	if (!candidate) {
		return false;
	}
	bool res = confparser_deserialize_faconfig(buffer, candidate);
	int field = res ? first_invalid_pin(candidate) : -1;
	if (field >= 0) {
		report_invalid_pin(field);
		res = false;
	}
	if (res) {
		memcpy(&d->cfg, candidate, sizeof(FaConfig));
		write_cfg_to_eeprom(d);
		d->changed = true;
	}
	VESC_IF->free(candidate);

	return res;
}

static int get_cfg_xml(uint8_t **buffer) {
#ifdef CFG_IN_FLASH
	*buffer = ((fa_data *)ARG)->xml;
#else
	*buffer = VESC_LIB_SYM_ADDR(data_faconfig_);
#endif
	return DATA_FACONFIG__SIZE;
}

// ---- LispBM access -------------------------------------------------------

// '-' and '_' compare equal so lisp symbol names map onto XML names.
static bool name_eq(const char *a, const char *b) {
	while (*a && *b) {
		char ca = *a == '-' ? '_' : *a;
		char cb = *b == '-' ? '_' : *b;
		if (ca != cb) {
			return false;
		}
		a++;
		b++;
	}
	return *a == *b;
}

static int find_field(lbm_value name_arg) {
	char *name = VESC_IF->lbm_dec_str(name_arg);
	if (!name) {
		return -1;
	}

	for (int i = 0; i < (int)CFG_FIELD_COUNT; i++) {
		if (name_eq(name, cfg_names[i])) {
			return i;
		}
	}

	return -1;
}

// (ext-facfg-get name-str) -> value
static lbm_value ext_facfg_get(lbm_value *args, lbm_uint argn) {
	fa_data *d = (fa_data *)ARG;

	if (argn != 1) {
		return VESC_IF->lbm_enc_sym_terror;
	}

	int f = find_field(args[0]);
	if (f < 0) {
		VESC_IF->lbm_set_error_reason("Unknown config parameter");
		return VESC_IF->lbm_enc_sym_eerror;
	}

	const uint8_t *p = (const uint8_t *)&d->cfg + cfg_offsets[f];
	switch (cfg_types[f]) {
	case CFG_F32: {
		float v;
		memcpy(&v, p, sizeof(v));
		return VESC_IF->lbm_enc_float(v);
	}
	case CFG_PIN:
	case CFG_I32: {
		int32_t v;
		memcpy(&v, p, sizeof(v));
		if (cfg_types[f] == CFG_PIN && v != -1 && !fa_gpio_valid(v)) {
			v = -1;
		}
		return VESC_IF->lbm_enc_i32(v);
	}
	case CFG_STR: {
		const char *s = (const char *)p;
		uint16_t n = 0;
		while (n < cfg_lengths[f] && s[n]) {
			n++;
		}
		lbm_value v;
		if (!VESC_IF->lbm_create_byte_array(&v, (lbm_uint)n + 1)) {
			return VESC_IF->lbm_enc_sym_merror;
		}
		char *dst = VESC_IF->lbm_dec_str(v);
		if (!dst) {
			return VESC_IF->lbm_enc_sym_merror;
		}
		memcpy(dst, s, n);
		dst[n] = '\0';
		return v;
	}
	case CFG_U8:
	default:
		return VESC_IF->lbm_enc_i(*p);
	}
}

// (ext-facfg-set name-str value) -> t. RAM only; persist with
// (ext-facfg-store).
static lbm_value ext_facfg_set(lbm_value *args, lbm_uint argn) {
	fa_data *d = (fa_data *)ARG;

	// String fields take a byte array; numeric fields take a number. The
	// per-type check below enforces it, so no blanket is-number gate here.
	if (argn != 2) {
		return VESC_IF->lbm_enc_sym_terror;
	}

	int f = find_field(args[0]);
	if (f < 0) {
		VESC_IF->lbm_set_error_reason("Unknown config parameter");
		return VESC_IF->lbm_enc_sym_eerror;
	}

	uint8_t *p = (uint8_t *)&d->cfg + cfg_offsets[f];
	if (cfg_types[f] == CFG_STR) {
		if (!VESC_IF->lbm_is_byte_array(args[1])) {
			return VESC_IF->lbm_enc_sym_terror;
		}
		const char *src = VESC_IF->lbm_dec_str(args[1]);
		uint16_t cap = cfg_lengths[f];
		if (src && cap > 0) {
			uint16_t i = 0;
			for (; src[i] && i < (uint16_t)(cap - 1); i++) {
				p[i] = (uint8_t)src[i];
			}
			p[i] = '\0';
		}
		return VESC_IF->lbm_enc_sym_true;
	}

	if (!VESC_IF->lbm_is_number(args[1])) {
		return VESC_IF->lbm_enc_sym_terror;
	}
	if (cfg_types[f] == CFG_PIN) {
		float value = VESC_IF->lbm_dec_as_float(args[1]);
		// Check before conversion: reject NaN/infinity, fractions and overflow.
		if (!(value >= -1.0f && value <= FA_GPIO_MAX) ||
				value != (float)(int32_t)value ||
				(value != -1.0f && !fa_gpio_valid((int32_t)value))) {
			report_invalid_pin(f);
			VESC_IF->lbm_set_error_reason("Invalid GPIO for this target (use -1 to unassign)");
			return VESC_IF->lbm_enc_sym_eerror;
		}
	}
	switch (cfg_types[f]) {
	case CFG_F32: {
		float v = VESC_IF->lbm_dec_as_float(args[1]);
		memcpy(p, &v, sizeof(v));
	} break;
	case CFG_PIN:
	case CFG_I32: {
		int32_t v = VESC_IF->lbm_dec_as_i32(args[1]);
		memcpy(p, &v, sizeof(v));
	} break;
	case CFG_U8:
	default:
		*p = (uint8_t)VESC_IF->lbm_dec_as_i32(args[1]);
		break;
	}

	return VESC_IF->lbm_enc_sym_true;
}

// (ext-facfg-store) -> t/nil. Persist the current config.
static lbm_value ext_facfg_store(lbm_value *args, lbm_uint argn) {
	(void)args; (void)argn;
	fa_data *d = (fa_data *)ARG;
	return write_cfg_to_eeprom(d) ? VESC_IF->lbm_enc_sym_true
		: VESC_IF->lbm_enc_sym_nil;
}

// (ext-facfg-restore) -> t. Reset to defaults and persist.
static lbm_value ext_facfg_restore(lbm_value *args, lbm_uint argn) {
	(void)args; (void)argn;
	fa_data *d = (fa_data *)ARG;
	set_default_cfg(&d->cfg);
	write_cfg_to_eeprom(d);
	d->changed = true;
	return VESC_IF->lbm_enc_sym_true;
}

// (ext-facfg-changed) -> t once after VESC Tool wrote the config, then nil.
static lbm_value ext_facfg_changed(lbm_value *args, lbm_uint argn) {
	(void)args; (void)argn;
	fa_data *d = (fa_data *)ARG;

	if (d->changed) {
		d->changed = false;
		return VESC_IF->lbm_enc_sym_true;
	}
	return VESC_IF->lbm_enc_sym_nil;
}

#ifdef CFG_IN_FLASH
// (ext-facfg-flash lib) -> t. lib is the import this library was loaded from.
// Must be called before the other extensions.
//
// The firmware copies the library to RAM on ESP32 and ESP32-S3. The build appends
// the lookup tables and the config XML to the library file instead (see the
// Makefile), so they are not copied and are read from flash.
static lbm_value ext_facfg_flash(lbm_value *args, lbm_uint argn) {
	fa_data *d = (fa_data *)ARG;

	if (argn != 1 || !VESC_IF->lbm_is_byte_array(args[0])) {
		return VESC_IF->lbm_enc_sym_terror;
	}

	// magic, version, code size, data size, entry, relocation count (mkreloc.py)
	uint8_t *lib = (uint8_t *)VESC_IF->lbm_dec_str(args[0]);
	uint32_t header[6];
	memcpy(header, lib, sizeof(header));
	uint8_t *data = lib + sizeof(header) + header[5] * 4 + header[2] + header[3];
	d->lookup = (const cfg_lookup_t *)data;
	d->xml = data + sizeof(cfg_lookup_t);

	read_cfg_from_eeprom(d);
	VESC_IF->conf_custom_add_config(get_cfg, set_cfg, get_cfg_xml);
	return VESC_IF->lbm_enc_sym_true;
}
#endif

// ---- Lifecycle ------------------------------------------------------------

static void stop(void *arg) {
	fa_data *d = (fa_data *)arg;

	VESC_IF->conf_custom_clear_configs();
	if (d) {
		VESC_IF->free(d);
	}

	VESC_IF->printf("facfg stopped");
}

INIT_FUN(lib_info *info) {
	INIT_START

	fa_data *d = VESC_IF->malloc(sizeof(fa_data));
	if (!d) {
		return false;
	}
	memset(d, 0, sizeof(fa_data));

	info->arg = d;
	info->stop_fun = stop;

#ifdef CFG_IN_FLASH
	VESC_IF->lbm_add_extension("ext-facfg-flash", ext_facfg_flash);
#else
	read_cfg_from_eeprom(d);
	VESC_IF->conf_custom_add_config(get_cfg, set_cfg, get_cfg_xml);
#endif

	VESC_IF->lbm_add_extension("ext-facfg-get", ext_facfg_get);
	VESC_IF->lbm_add_extension("ext-facfg-set", ext_facfg_set);
	VESC_IF->lbm_add_extension("ext-facfg-store", ext_facfg_store);
	VESC_IF->lbm_add_extension("ext-facfg-restore", ext_facfg_restore);
	VESC_IF->lbm_add_extension("ext-facfg-changed", ext_facfg_changed);
	bms_extensions_init();

	return true;
}
