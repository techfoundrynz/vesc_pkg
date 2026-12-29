"""Scripts for harness.c. Seeded, so their output can be compared between versions."""
import random

P = "ext-esp_led-"
SETTERS = {  # name: values
    "seg-pal": range(0, 25), "seg-bri": range(256), "seg-spd": range(256), "seg-size": range(256),
    "seg-cycle": [0, 0, 1, 7, 500, 1000, 4000, 65535, 70000], "seg-fx-val": range(256),
    "seg-color-fade": [0, 0, 5, 10, 32, 33, 300], "seg-on": [0, 1, 1, 1], "seg-reverse": [0, 1],
    "seg-auto-white": [0, 1],
}


def color(r):
    return r.choice([0, 0, 0xFFFFFF, 0xFF0000, 0xFF000000, r.getrandbits(24), r.getrandbits(32)])


def look(r, seg, fx):
    cycle = r.choice(["", "", f" {r.choice([0, 300, 1000, 1000, 5000])}"])
    return f"{P}seg-look {seg} {fx} {r.randrange(22)} {color(r)} {r.randrange(256)} {r.choice([255, 255, r.randrange(256)])}{cycle}"


def frames(r, n):
    return [f"frame {r.choice([0, 0, 1, 5, 40, 300])}" for _ in range(n)]


def strips(r):
    """A valid setup: up to 8 segments chained on up to 4 pins."""
    out, seg, pins = [], 0, r.sample([1, 2, 4, 7, 48], r.randrange(1, 5))
    for pin in pins:
        kinds, timing, at = r.choice([(0, 1), (2, 3, 4)]), r.randrange(5), 0
        for _ in range(r.randrange(1, 4)):
            if seg == 8:
                break
            n, ov = r.choice([1, 2, 3, 8, 15, 16, 33, 60, 144]), r.choice([0, 0, 0, 1, 2, 4, 8])
            at += r.choice([0, 0, 3])
            out.append(f"{P}seg-def {seg} {pin} {r.choice(kinds)} {n} {at} {timing}")
            if ov:
                out.append(f"{P}seg-overlay-def {seg} " + " ".join(str(r.randrange(n + ov)) for _ in range(ov)))
                out.append(f"{P}seg-overlay {seg} {color(r)} {r.randrange(256)}")
            at, seg = at + n + ov, seg + 1
    r.shuffle(pins)
    return out, seg


def effect(fx):
    """One effect in many colours, sizes and speeds, on every wire format."""
    r = random.Random(fx)
    out = [f"{P}fade 0"]
    for _ in range(12):
        setup, count = strips(r)
        out += setup + [f"{P}init {count}"]
        for _ in range(4):
            for s in range(count):
                out.append(look(r, s, fx))
                for name in ("seg-size", "seg-fx-val", "seg-reverse", "seg-auto-white"):
                    out.append(f"{P}{name} {s} {r.choice(SETTERS[name])}")
                if fx == 17:
                    out.append(f"{P}seg-fx-val {s} {r.randrange(11)}")
                out.append(f"{P}seg-palette {s} " + " ".join(str(color(r)) for _ in range(4)) if r.random() < .3 else f"{P}seg-on {s} 1")
            out += frames(r, 9)
        out.append(f"{P}deinit")
    return out


def mixed(seed):
    """Random valid and invalid calls while running, with restarts."""
    r = random.Random(f"mixed {seed}")
    out = []
    for _ in range(4):
        setup, count = strips(r)
        out += setup + [f"{P}init {count}"]
        for _ in range(90):
            s, k = r.randrange(count), r.randrange(30)
            if k < 9:
                name = r.choice(sorted(SETTERS))
                out.append(f"{P}{name} {s} {r.choice(SETTERS[name])}")
            elif k < 13:
                out.append(look(r, s, r.randrange(20)))
            elif k < 23:
                out += frames(r, 2)
            else:
                out.append(P + r.choice([
                    f"seg-fx {s} {r.randrange(19)}", f"fx {r.randrange(19)}", f"pal {r.randrange(20)}",
                    f"cycle {r.choice([0, 800])}", f"col {color(r)}", f"seg-col {s} {color(r)}", "sync",
                    f"seg-sync {s}", f"bri {r.randrange(256)}", f"fade {r.choice([0, 5, 15, 32, 255])}",
                    f"fps {r.choice([1, 4, 30, 60, 144, 1000])}", f"refresh {r.choice([0, 100, 2000])}",
                    f"col-rgb {r.randrange(300)} {r.randrange(256)} 7", f"col-rgbw 1 2 {r.randrange(256)} 4",
                    f"seg-custom {s}", f"seg-pixel {s} {r.randrange(-2, 40)} {color(r)}",
                    f"seg-pixels {s} {r.randrange(-3, 20)} (" + " ".join(str(color(r)) for _ in range(r.randrange(30))) + ")",
                    f"seg-overlay {s} {color(r)} {r.randrange(256)}", "init 1", f"seg-def {s} 1 0 5",
                    f"seg-overlay-def {s} 0", bad_call(r)]))
        out.append(f"{P}deinit")
    return out


NAMES = ["seg-def", "seg-overlay-def", "seg-overlay", "init", "seg-look", "seg-fx", "fx", "seg-pal", "pal",
         "seg-bri", "seg-spd", "seg-size", "seg-cycle", "cycle", "seg-fx-val", "seg-color-fade", "seg-col",
         "col", "seg-on", "seg-reverse", "sync", "seg-sync", "seg-custom", "seg-pixel", "seg-palette",
         "col-rgb", "col-rgbw", "bri", "fade", "fps", "refresh", "seg-auto-white"]


def bad_call(r):
    args = [r.choice(["0", "3", "9", "-1", "x", "2.5", "-1.0", "1025", "70000"]) for _ in range(r.randrange(11))]
    return f"{r.choice(NAMES)} " + " ".join(args)


def arguments():
    """Argument checks of every command, before and after a strip is started."""
    r = random.Random("arguments")
    out = []
    for _ in range(3):
        out += [P + bad_call(r) for _ in range(500)] + [f"{P}deinit"]
        out += [f"{P}seg-def {s} {s} 0 4" for s in range(8)] + [f"{P}init 2", "frame", "frame"]
        out += [f"{P}seg-pixels 0 0 x", f"{P}seg-pixels 0 x ()", f"{P}seg-pixels 0 0 () 1", f"{P}deinit 5 x"]
    return out


def setup_errors():
    out = [f"{P}init 1"]
    d = lambda *a: f"{P}seg-def " + " ".join(map(str, a))
    for second in ((1, 4, 2, 4, 8), (1, 4, 0, 4, 8, 2), (1, 4, 0, 4, 3), (1, 4, 0, 4, 4), (1, 5, 2, 4)):
        out += [d(0, 4, 0, 4, 0), d(*second), f"{P}init 2", "frame", "frame", f"{P}init 2", f"{P}deinit"]
    out += [d(0, 4, 0, 4), f"{P}seg-overlay-def 0 5", f"{P}seg-overlay-def 0 4", f"{P}seg-overlay-def 0 0 5 2",
            d(1, 4, 0, 4, 6), f"{P}init 2", d(1, 4, 0, 4, 7), f"{P}init 2", "frame", f"{P}deinit"]
    three = [d(s, s, 0, 4) for s in range(3)]
    for n in (1, 2, 3):
        out += three + [f"fail init {n}", f"{P}init 3", f"{P}init 3", "frame", f"{P}deinit"]
    return out + three + ["fail spawn 1", f"{P}init 3", "nodriver", f"{P}init 3", f"{P}init 3"]


def allocations():
    """Every allocation failing in turn. Depends on what the library allocates."""
    out = [f"{P}seg-def {s} {s} 0 4" for s in range(3)]
    for n in range(1, 8):
        out += [f"fail alloc {n}", f"{P}init 3", f"{P}deinit"]
    return out + ["fail alloc 1", f"{P}seg-custom 0", f"{P}seg-pixel 0 1 5", f"{P}init 3", "frame", "fail alloc 1",
                  f"{P}seg-pixels 1 0 (1 2 3)", f"{P}seg-pixels 1 2 (1 2 3)", "frame", f"{P}seg-def 0 0 0 4"]


SCENARIOS = {f"effect {fx}": lambda fx=fx: effect(fx) for fx in range(20)}
SCENARIOS |= {f"mixed {n}": lambda n=n: mixed(n) for n in range(12)}
SCENARIOS |= {"arguments": arguments, "setup errors": setup_errors, "allocations": allocations}
