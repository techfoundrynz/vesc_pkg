/* The firmware interface on a 64-bit host: LispBM values are pointer sized. */
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
typedef uintptr_t lbm_value, lbm_type, lbm_cid, lbm_uint;
typedef intptr_t lbm_int;
typedef float lbm_float;
typedef struct { uint8_t *buf; lbm_uint buf_size, buf_pos; } lbm_flat_value_t;
typedef struct { lbm_uint size; lbm_uint *data; } lbm_array_header_t;
typedef lbm_value (*extension_fptr)(lbm_value *, lbm_uint);
typedef union { uint32_t as_u32; int32_t as_i32; float as_float; } eeprom_var;
#ifndef HOST_TARGET /* a CONFIG_IDF_TARGET_... defined by the build */
#define CONFIG_IDF_TARGET_ESP32C3 1
#endif
#include "express/vesc_c_if.h"
#undef VESC_IF
extern const vesc_c_if *test_if;
#define VESC_IF test_if
