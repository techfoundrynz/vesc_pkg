/* Runs a script against the config library on a fake firmware, and prints everything it
 * does.
 *
 *   ext-facfg-set led-on 5    call an extension. Arguments are strings, numbers, floats
 *                             (with a dot, or inf or nan) or 'x (a symbol)
 *   read, defaults, xml       what VESC Tool gets
 *   write 00112233..          VESC Tool writes the config
 *   stored [001122..]         show or replace what is in the flash
 *   fail                      the next write to the flash fails
 *   reload                    stop the library and load it again
 *
 * argv[1] is the data that is appended to the library file on ESP32 and ESP32-S3.
 */
#include "host_if.h"
#include <assert.h>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

bool init(lib_info *info);

static vesc_c_if table;
const vesc_c_if *test_if = &table;

static struct { char name[32]; extension_fptr fn; } exts[32];
static int ext_count, live;
static lib_info info;
static bool fail_store, has_stored, locked;
static uint8_t flash[4096];
static size_t flash_size;

static int (*get_cfg)(uint8_t *, bool);
static bool (*set_cfg)(uint8_t *);
static int (*get_xml)(uint8_t **);

typedef struct { enum { INT, I32, FLT, STR, SYM } kind; int64_t i; float f; lbm_array_header_t array; } cell;
static cell cells[64];
static int cell_count;
static lbm_value new_cell(cell c) { assert(cell_count < 64); cells[cell_count] = c; return 100 + cell_count++; }
static cell *at(lbm_value v) { assert(v >= 100 && v < 100 + (lbm_value)cell_count); return &cells[v - 100]; }

static bool is_number(lbm_value v) { return at(v)->kind <= FLT; }
static bool is_array(lbm_value v) { return at(v)->kind == STR; }
static lbm_value car(lbm_value v) { return (lbm_value)&at(v)->array; }
static char *dec_str(lbm_value v) { return is_array(v) ? (char *)at(v)->array.data : NULL; }
static float as_float(lbm_value v) { cell *c = at(v); return c->kind == FLT ? c->f : (float)c->i; }
static int32_t as_i32(lbm_value v) { cell *c = at(v); return c->kind == FLT ? (int32_t)c->f : (int32_t)c->i; }
static lbm_value enc_i(lbm_int v) { return new_cell((cell){.kind = INT, .i = v}); }
static lbm_value enc_i32(int32_t v) { return new_cell((cell){.kind = I32, .i = v}); }
static lbm_value enc_float(float v) { return new_cell((cell){.kind = FLT, .f = v}); }
static bool add_ext(char *name, extension_fptr fn) {
	assert(ext_count < 32 && strlen(name) < 32);
	strcpy(exts[ext_count].name, name);
	exts[ext_count++].fn = fn;
	return true;
}
static int set_reason(char *s) { printf("  reason: %s\n", s); return 1; }
static int print(const char *fmt, ...) {
	va_list ap;
	va_start(ap, fmt);
	printf("  print: ");
	vprintf(fmt, ap);
	printf("\n");
	va_end(ap);
	return 0;
}
static void *alloc(size_t n) { live++; return memset(malloc(n), 0xA5, n); }
static void release(void *p) { live--; free(p); }
static lib_mutex mutex_create(void) { return alloc(8); }
static void lock(lib_mutex m) { assert(m && !locked); locked = true; }
static void unlock(lib_mutex m) { assert(m && locked); locked = false; }
static void **get_arg(uint32_t address) { (void)address; return &info.arg; }

static bool store(eeprom_var *data, int base, int count) {
	bool ok = !fail_store;
	assert(base == 0 && count * 4 <= (int)sizeof(flash) && !locked);
	printf("  store %d words%s\n", count, ok ? "" : " fails");
	fail_store = false;
	if (ok) {
		memcpy(flash, data, flash_size = count * 4);
		has_stored = true;
	}
	return ok;
}
static bool load(eeprom_var *data, int base, int count) {
	assert(base == 0 && count * 4 <= (int)sizeof(flash));
	if (has_stored) memcpy(data, flash, count * 4);
	return has_stored;
}
static void add_config(int (*get)(uint8_t *, bool), bool (*set)(uint8_t *), int (*xml)(uint8_t **)) {
	uint8_t *data = NULL;
	get_cfg = get;
	set_cfg = set;
	get_xml = xml;
	/* like the firmware, before init returns */
	printf("  config added, xml %d\n", xml(&data));
	assert(data);
}
static void clear_configs(void) { get_cfg = NULL; set_cfg = NULL; get_xml = NULL; }

static void hex(const uint8_t *p, size_t n) {
	for (size_t i = 0; i < n; i++) printf("%02x", p[i]);
	printf("\n");
}
static size_t unhex(const char *s, uint8_t *out, size_t max) {
	size_t n = 0;
	unsigned v;
	for (; n < max && sscanf(s, "%2x", &v) == 1; s += 2) out[n++] = v;
	return n;
}

static void call(const char *name, char *rest) {
	static const char *symbols[] = {"?", "t", "type_error", "eval_error", "out_of_memory", "nil"};
	lbm_value args[16];
	int count = 0;
	cell_count = 0;
	for (char *w = strtok(rest, " \n"); w; w = strtok(NULL, " \n")) {
		char *end;
		cell c = {.kind = SYM};
		bool is_float = strchr(w, '.') || !strcmp(w, "nan") || !strcmp(w, "inf") || !strcmp(w, "-inf");
		if (w[0] == '\'') {
		} else if ((c.f = strtof(w, &end), is_float && !*end)) {
			c.kind = FLT;
		} else if ((c.i = strtoll(w, &end, 0), !*end)) {
			c.kind = INT;
		} else {
			c.kind = STR;
			c.array = (lbm_array_header_t){strlen(w) + 1, (lbm_uint *)w};
		}
		args[count++] = new_cell(c);
	}
	for (int i = 0; i < ext_count; i++) {
		if (strcmp(exts[i].name, name)) continue;
		lbm_value r = exts[i].fn(args, count);
		assert(!locked);
		if (r <= 5) {
			printf("-> %s\n", symbols[r]);
		} else if (at(r)->kind == FLT) {
			printf("-> float %.9g\n", at(r)->f);
		} else {
			printf("-> %s %lld\n", at(r)->kind == INT ? "int" : "i32", (long long)at(r)->i);
		}
		return;
	}
	printf("-> no such extension\n");
}

static bool start(const char *appended) {
	ext_count = 0;
	info = (lib_info){0};
	bool ok = init(&info);
	printf("init %d, extensions %d\n", ok, ext_count);
	if (!ok || strcmp(exts[0].name, "ext-facfg-flash")) return ok;

	/* The library file: header, relocations, code, data and then the config data */
	FILE *f = fopen(appended, "rb");
	static uint8_t lib[65536];
	uint32_t header[] = {0, 2, 12, 8, 0, 3};
	size_t size = sizeof(header) + 3 * 4 + 12 + 8;
	memcpy(lib, header, sizeof(header));
	assert(f);
	size += fread(lib + size, 1, sizeof(lib) - size, f);
	fclose(f);
	cell_count = 0;
	lbm_value arg = new_cell((cell){.kind = STR, .array = {size, (lbm_uint *)lib}});
	lbm_value r = exts[0].fn(&arg, 1);
	return r == 1;
}

int main(int argc, char **argv) {
	static char line[8192];
	table = (vesc_c_if){
		.if_version = VESC_C_IF_VERSION, .lbm_add_extension = add_ext, .lbm_set_error_reason = set_reason,
		.lbm_car = car, .lbm_dec_str = dec_str, .lbm_dec_as_float = as_float, .lbm_dec_as_i32 = as_i32,
		.lbm_enc_i = enc_i, .lbm_enc_i32 = enc_i32, .lbm_enc_float = enc_float,
		.lbm_is_byte_array = is_array, .lbm_is_number = is_number,
		.lbm_enc_sym_true = 1, .lbm_enc_sym_terror = 2, .lbm_enc_sym_eerror = 3, .lbm_enc_sym_merror = 4,
		.lbm_enc_sym_nil = 5, .printf = print, .malloc = alloc, .free = release, .get_arg = get_arg,
		.mutex_create = mutex_create, .mutex_lock = lock, .mutex_unlock = unlock,
		.store_eeprom_var = store, .read_eeprom_var = load,
		.conf_custom_add_config = add_config, .conf_custom_clear_configs = clear_configs,
	};
	assert(argc == 2);
	if (!start(argv[1])) return 1;
	while (fgets(line, sizeof(line), stdin)) {
		uint8_t data[4096];
		char *word = strtok(line, " \n");
		char *rest = word ? strtok(NULL, "\n") : NULL;
		if (!word) continue;
		if (!strcmp(word, "read") || !strcmp(word, "defaults")) {
			hex(data, get_cfg(data, word[0] == 'd'));
		} else if (!strcmp(word, "xml")) {
			uint8_t *xml = NULL;
			int n = get_xml(&xml);
			hex(xml, n);
		} else if (!strcmp(word, "write")) {
			unhex(rest, data, sizeof(data));
			printf("write %d\n", set_cfg(data));
		} else if (!strcmp(word, "stored")) {
			if (rest) has_stored = unhex(rest, flash, sizeof(flash)) > 0;
			else hex(flash, flash_size);
		} else if (!strcmp(word, "fail")) {
			fail_store = true;
		} else if (!strcmp(word, "reload")) {
			info.stop_fun(info.arg);
			assert(live == 0 && !get_cfg);
			if (!start(argv[1])) return 1;
		} else {
			call(word, rest);
		}
		assert(!locked);
	}
	info.stop_fun(info.arg);
	return live != 0;
}
