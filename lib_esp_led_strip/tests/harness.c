/* Runs a script of Lisp calls against the LED library on a fake firmware, and prints
 * everything it does: results, error texts, LED driver calls and the bytes sent.
 *
 *   ext-esp_led-seg-def 0 4 0 16    call an extension. Arguments are numbers, floats
 *                                   (with a dot), x (not a number) or (a list)
 *   frame [ms]                      run the render thread up to its next sleep, which
 *                                   takes this much longer than asked
 *   fail alloc|init|spawn n         make the nth allocation etc. from now fail
 *   nodriver                        firmware without LED strip support
 *
 * With any argument it leaves out the allocation count.
 */
#include "host_if.h"
#include <assert.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

bool init(lib_info *info);

static vesc_c_if table;
const vesc_c_if *test_if = &table;

static struct { char name[64]; extension_fptr fn; } exts[64];
static int ext_count;
static lib_info info;
static uint32_t now = 1000;
static bool show_live;
static int locked, live, fail_alloc, fail_init, fail_spawn;
static struct { void *p; size_t n; } blocks[256];
static void (*thread)(void *);
static void *thread_arg;
static bool in_thread, in_sleep, terminate, finished;

/* Values: symbols are 1..5, the rest index into cells */
typedef struct { enum { NUM, FLT, BAD, CONS, END } kind; int64_t i; float f; lbm_value car, cdr; } cell;
static cell cells[4096];
static int cell_count;
static lbm_value new_cell(cell c) { assert(cell_count < 4096); cells[cell_count] = c; return 100 + cell_count++; }
static cell *at(lbm_value v) { assert(v >= 100 && v < 100 + (lbm_value)cell_count); return &cells[v - 100]; }

static bool is_number(lbm_value v) { return at(v)->kind <= FLT; }
static bool is_cons(lbm_value v) { return at(v)->kind == CONS; }
static lbm_value car(lbm_value v) { return at(v)->car; }
static lbm_value cdr(lbm_value v) { return at(v)->cdr; }
static uint32_t as_u32(lbm_value v) { cell *c = at(v); return c->kind == FLT ? (uint32_t)(int64_t)c->f : c->kind == NUM ? (uint32_t)c->i : 0; }
static int32_t as_i32(lbm_value v) { cell *c = at(v); return c->kind == FLT ? (int32_t)(int64_t)c->f : c->kind == NUM ? (int32_t)c->i : 0; }
static bool add_ext(char *name, extension_fptr fn) {
	assert(strlen(name) < 64);
	strcpy(exts[ext_count].name, name);
	exts[ext_count++].fn = fn;
	return true;
}
static int set_reason(char *s) { printf("  reason: %s\n", s); return 1; }

static void *alloc(size_t n) {
	if (fail_alloc && --fail_alloc == 0) return NULL;
	void *p = malloc(n ? n : 1);
	memset(p, 0xA5, n); /* nothing may rely on zeroed memory */
	blocks[live].p = p;
	blocks[live++].n = n;
	return p;
}
static void release(void *p) {
	for (int i = 0; i < live; i++) {
		if (blocks[i].p == p) {
			memset(p, 0x5A, blocks[i].n);
			free(p);
			blocks[i] = blocks[--live];
			return;
		}
	}
	assert(!"freed something that was not allocated");
}
static lib_mutex mutex_create(void) { return alloc(8); }
static void lock(lib_mutex m) { assert(m && !locked); locked = 1; }
static void unlock(lib_mutex m) { assert(m && locked); locked = 0; }
static void **get_arg(uint32_t address) { (void)address; return &info.arg; }

static bool led_init(int pin, unsigned timing) {
	bool ok = !(fail_init && --fail_init == 0);
	printf("  led init %d timing %u%s\n", pin, timing, ok ? "" : " fails");
	return ok;
}
static void led_deinit(int pin) { printf("  led deinit %d\n", pin); }
static void led_update(int pin, uint8_t *data, size_t n) {
	bool inside = false;
	for (int i = 0; i < live; i++) {
		uint8_t *b = blocks[i].p;
		inside |= data >= b && data + n <= b + blocks[i].n;
	}
	assert(inside);
	if (in_thread) assert(!locked);
	printf("  %u led %d:", now, pin);
	for (size_t i = 0; i < n; i++) printf("%02x", data[i]);
	printf("\n");
	now += 1 + n / 100;
}
static lib_thread spawn(void (*fn)(void *), size_t stack, const char *name, void *arg) {
	printf("  spawn %s %d\n", name, (int)stack);
	if (fail_spawn && --fail_spawn == 0) return NULL;
	thread = fn;
	thread_arg = arg;
	terminate = false;
	return &thread;
}
static void request_terminate(lib_thread t) {
	assert(t == &thread && thread && !locked); /* the firmware waits for it here */
	terminate = true;
	if (!in_sleep) thread = NULL;
}
static bool should_terminate(void) { assert(!locked); return terminate || finished; }
static uint32_t ticks(void) { return now; }
static int print(const char *fmt, ...) {
	va_list ap;
	va_start(ap, fmt);
	printf("  print: ");
	vprintf(fmt, ap);
	printf("\n");
	va_end(ap);
	return 0;
}

static lbm_value parse(char **p) {
	*p += strspn(*p, " \n");
	if (**p == '(') {
		lbm_value items[256], list = new_cell((cell){.kind = END});
		int count = 0;
		(*p)++;
		while (*p += strspn(*p, " "), **p != ')') items[count++] = parse(p);
		(*p)++;
		while (count) list = new_cell((cell){.kind = CONS, .car = items[--count], .cdr = list});
		return list;
	}
	char *end;
	cell c = {.kind = BAD};
	if (**p == 'x') {
		end = *p + 1;
	} else if (memchr(*p, '.', strcspn(*p, " )\n"))) {
		c.kind = FLT;
		c.f = strtof(*p, &end);
	} else {
		c.kind = NUM;
		c.i = strtoll(*p, &end, 0);
	}
	assert(end != *p);
	*p = end;
	return new_cell(c);
}

static void call(char *line) {
	static const char *names[] = {"?", "t", "type_error", "eval_error", "out_of_memory", "nil"};
	size_t n = strcspn(line, " \n");
	lbm_value args[16];
	int count = 0;
	char *p = line + n;
	cell_count = 0;
	while (*(p += strspn(p, " \n"))) args[count++] = parse(&p);
	for (int i = 0; i < ext_count; i++) {
		if (strlen(exts[i].name) == n && !strncmp(exts[i].name, line, n)) {
			lbm_value r = exts[i].fn(args, count);
			assert(!locked && r >= 1 && r <= 5);
			printf("%.*s -> %s", (int)n, line, names[r]);
			printf(show_live ? " live %d\n" : "\n", live);
			return;
		}
	}
	printf("no extension %s", line);
	exit(2);
}

/* Runs lines up to a frame line. Returns its extra time, or -1 at the end. */
static int run_lines(void) {
	char line[8192], what[16];
	int n;
	while (fgets(line, sizeof(line), stdin)) {
		if (line[0] == '\n' || line[0] == '#') continue;
		if (!strncmp(line, "frame", 5)) return atoi(line + 5);
		if (sscanf(line, "fail %15s %d", what, &n) == 2) {
			*(what[0] == 'a' ? &fail_alloc : what[0] == 'i' ? &fail_init : &fail_spawn) = n;
		} else if (!strncmp(line, "nodriver", 8)) {
			table.rgbled_init = NULL;
			table.rgbled_deinit = NULL;
			table.rgbled_update = NULL;
		} else {
			call(line);
			if (in_sleep && terminate) return 0; /* let the thread end first */
		}
	}
	finished = true;
	return -1;
}
static void sleep_ms(uint32_t ms) {
	assert(!locked && ms >= 1);
	now += ms;
	printf("  sleep %u\n", ms);
	in_thread = false;
	in_sleep = true;
	int extra = run_lines();
	in_sleep = false;
	in_thread = true;
	if (extra > 0) now += extra;
}

int main(int argc, char **argv) {
	(void)argv;
	show_live = argc == 1;
	table = (vesc_c_if){
		.if_version = VESC_C_IF_VERSION, .lbm_add_extension = add_ext, .lbm_set_error_reason = set_reason,
		.lbm_car = car, .lbm_cdr = cdr, .lbm_dec_as_u32 = as_u32, .lbm_dec_as_i32 = as_i32,
		.lbm_is_cons = is_cons, .lbm_is_number = is_number,
		.lbm_enc_sym_true = 1, .lbm_enc_sym_terror = 2, .lbm_enc_sym_eerror = 3, .lbm_enc_sym_merror = 4,
		.lbm_enc_sym_nil = 5, .sleep_ms = sleep_ms, .system_time_ticks = ticks, .printf = print,
		.malloc = alloc, .free = release, .spawn = spawn, .request_terminate = request_terminate,
		.should_terminate = should_terminate, .get_arg = get_arg, .mutex_create = mutex_create,
		.mutex_lock = lock, .mutex_unlock = unlock,
		.rgbled_init = led_init, .rgbled_deinit = led_deinit, .rgbled_update = led_update,
	};
	bool ok = init(&info);
	printf("init %d extensions %d\n", ok, ext_count);
	for (int i = 0; i < ext_count; i++) printf("  %s\n", exts[i].name);
	if (!ok) return live != 0;
	while (!finished) {
		int extra = run_lines();
		if (!finished && thread) {
			if (extra > 0) now += extra;
			in_thread = true;
			void (*fn)(void *) = thread;
			fn(thread_arg);
			in_thread = false;
			if (terminate) thread = NULL;
		}
	}
	info.stop_fun(info.arg);
	printf("stopped live %d\n", live);
	return live != 0;
}
