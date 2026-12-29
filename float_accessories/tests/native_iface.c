/* The firmware interface for FA's native code, backed by the test runner's LispBM. */
#include "host_if.h"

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

static vesc_c_if table;
const vesc_c_if *test_if = &table;

void fa_native_init(lbm_value type_error, lbm_value eval_error) {
	table = (vesc_c_if){
		.if_version = VESC_C_IF_VERSION, .lbm_add_extension = lbm_add_extension,
		.lbm_set_error_reason = lbm_set_error_reason, .lbm_is_byte_array = fa_is_byte_array,
		.lbm_is_number = fa_is_number, .lbm_car = lbm_car, .lbm_dec_as_u32 = lbm_dec_as_u32,
		.lbm_dec_as_i32 = lbm_dec_as_i32, .lbm_dec_as_float = lbm_dec_as_float,
		.lbm_enc_u = fa_enc_u, .lbm_enc_i = fa_enc_i,
		.lbm_enc_sym_terror = type_error, .lbm_enc_sym_eerror = eval_error,
	};
	bms_extensions_init();
}
