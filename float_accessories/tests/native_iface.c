/* The firmware interface for FA's native code, backed by the test runner's LispBM. */
#include "host_if.h"
#include <stdlib.h>

bool lbm_add_extension(char *name, extension_fptr fn);
bool fa_is_byte_array(lbm_value v);
bool fa_is_number(lbm_value v);
lbm_value lbm_car(lbm_value v);
uint32_t lbm_dec_as_u32(lbm_value v);
int32_t lbm_dec_as_i32(lbm_value v);
float lbm_dec_as_float(lbm_value v);
lbm_value fa_enc_u(lbm_uint v);
lbm_value fa_enc_i(lbm_int v);
int lbm_set_error_reason(char *reason);
void bms_extensions_init(void);

typedef struct { void (*stop)(void *); void *arg; uint32_t base; } info_t;
bool fa_led_init(info_t *info);
lbm_value lbm_cdr(lbm_value v);
bool fa_is_cons(lbm_value v);

static vesc_c_if table;
const vesc_c_if *test_if = &table;

/* The time native code sees, set by Lisp: (ext-test-time seconds) */
static uint32_t now_us;
static info_t led_info;
static lbm_value set_time(lbm_value *args, lbm_uint argn) {
	(void)argn;
	now_us = (uint32_t)(lbm_dec_as_float(args[0]) * 1000.0f + 0.5f) * 1000;
	return args[0];
}
static uint32_t time_now(void) { return now_us; }
static float elapsed_since(uint32_t since) { return (now_us - since) / 1000000.0f; }
static float uptime(void) { return now_us / 1000000.0f; }
static void **get_arg(uint32_t address) { (void)address; return &led_info.arg; }
static void *mutex_create(void) { return malloc(1); }
static void mutex_nop(void *mutex) { (void)mutex; }

void fa_native_init(lbm_value type_error, lbm_value eval_error, lbm_value nil, lbm_value t) {
	table = (vesc_c_if){
		.if_version = VESC_C_IF_VERSION, .lbm_add_extension = lbm_add_extension,
		.lbm_set_error_reason = lbm_set_error_reason, .lbm_is_byte_array = fa_is_byte_array,
		.lbm_is_number = fa_is_number, .lbm_is_cons = fa_is_cons, .lbm_car = lbm_car, .lbm_cdr = lbm_cdr, .lbm_dec_as_u32 = lbm_dec_as_u32,
		.lbm_dec_as_i32 = lbm_dec_as_i32, .lbm_dec_as_float = lbm_dec_as_float,
		.lbm_enc_u = fa_enc_u, .lbm_enc_i = fa_enc_i,
		.lbm_enc_sym_terror = type_error, .lbm_enc_sym_eerror = eval_error,
		.lbm_enc_sym_nil = nil, .lbm_enc_sym_true = t, .malloc = malloc, .free = free,
		.mutex_create = mutex_create, .mutex_lock = mutex_nop, .mutex_unlock = mutex_nop,
		.timer_time_now = time_now, .timer_seconds_elapsed_since = elapsed_since,
		.system_time = uptime, .get_arg = get_arg,
	};
	bms_extensions_init();
	fa_led_init(&led_info);
	lbm_add_extension("ext-test-time", set_time);
}
