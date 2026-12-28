// The config lookup tables as a separate object. On ESP32 and ESP32-S3 the build
// appends it to the library file instead of linking it (see the Makefile).
#define CFG_LOOKUP_DEFINE
#include "conf_lookup.h"
