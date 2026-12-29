"""Drive the real config library through a fake firmware (config_harness.c), as built for
each chip."""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest

import config_data

ROOT = Path(__file__).resolve().parents[1]
RUST = ROOT.parent / "c_libs/express/rust"
gen = config_data.gen_native

# Independent of conf/pin_caps.py
PINS = {
    "esp32": [*range(6), *range(12, 24), 25, 26, 27, *range(32, 40)],
    "esp32c3": range(22),
    "esp32c6": range(31),
    "esp32s3": [*range(22), *range(26, 49)],
    "esp32p4": range(55),
    "esp32s31": [*range(29), *range(30, 41), *range(42, 62)],
}

INVALID = "  print: facfg: invalid GPIO for this target: led_front_pin (use -1 to unassign)"
DEFAULTS = "  print: facfg: no stored config, using defaults"


@unittest.skipUnless(shutil.which("gcc") and shutil.which("cargo"), "Requires host C and Rust compilers")
class ConfigTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        cls.dir = Path(cls.tmp.name)
        cls.fields = gen.generate(cls.dir)
        with ThreadPoolExecutor() as pool:
            list(pool.map(cls.build, PINS))

    @classmethod
    def build(cls, target):
        crate = ROOT / "native"
        out = crate / "target/tests" / target
        subprocess.run(["env", f"ESP_TARGET={target}", f"FA_CONFIG={cls.dir}", "cargo", "build", "--quiet",
                        "--locked", "--target-dir", str(out)], cwd=crate, check=True)
        subprocess.run(["gcc", "-g", "-O1", "-Wall", "-Wextra", "-fsanitize=address,undefined", f"-I{RUST}",
                        f"-I{ROOT.parent / 'c_libs'}", str(ROOT / "tests/config_harness.c"),
                        str(out / "debug/librust_lib.a"), "-lpthread", "-ldl", "-lm", "-o", str(cls.dir / target)],
                       check=True)

    def run_script(self, target, lines):
        result = subprocess.run([str(self.dir / target), str(self.dir / "config.bin")],
                                input="\n".join(lines) + "\n", text=True, capture_output=True)
        self.assertEqual(result.returncode, 0, result.stderr[-2000:])
        lines = result.stdout.splitlines()
        self.assertNotIn("init 0", result.stdout)
        # The same on every start and stop
        return [x for x in lines if not x.startswith(("init ", "  config added", "  print: facfg stopped"))]

    def results(self, target, lines):
        """Only what the extensions return"""
        return [line[3:] for line in self.run_script(target, lines) if line.startswith("-> ")]

    def wire(self, **values):
        """A config of zeros, with every pin unassigned"""
        data = bytearray((self.dir / "config.bin").read_bytes()[:4])
        for name, kind, _offset, default in self.fields:
            value = values.get(name, -1 if kind == gen.PIN else 0)
            data += struct.pack({gen.FLOAT: ">f", gen.BYTE: "B"}.get(kind, ">i"), value)
        return data.hex()

    def test_pins(self):
        names = [name for name, kind, *_ in self.fields if kind == gen.PIN]
        self.assertEqual(len(names), 17)
        values = [*range(-100, 101), "-2.0", "1.5", "9999.0", "inf", "-inf", "nan"]
        for target, pins in PINS.items():
            with self.subTest(target):
                script, expected = [], []
                for name in names:
                    current = None
                    for value in [-1, *values]:
                        script += [f"ext-facfg-set {name} {value}", f"ext-facfg-get {name}"]
                        ok = value == -1 or value in pins
                        current = value if ok else current
                        expected += ["t" if ok else "eval_error", f"i32 {current}"]
                self.assertEqual(self.results(target, script), expected)

    def test_values(self):
        samples = {gen.FLOAT: [("2.5", "float 2.5"), ("-7", "float -7")], gen.BYTE: [("200", "int 200"), ("257", "int 1")],
                   gen.INT: [("-2147483648", "i32 -2147483648"), ("70000", "i32 70000")]}
        script, expected = [], []
        for name, kind, *_ in self.fields:
            for value, result in samples.get(kind, []):
                script += [f"ext-facfg-set {name.replace('_', '-')} {value}", f"ext-facfg-get {name}"]
                expected += ["t", result]
        for bad, error in [("get nope", "eval"), ("get led", "eval"), ("get led-on2", "eval"), ("get 'x", "eval"), ("get", "type"),
                           ("get led-on led-on", "type"), ("set led-on", "type"), ("set led-on 'x", "type"),
                           ("set led-on text", "type"), ("set nope 1", "eval")]:
            script.append("ext-facfg-" + bad)
            expected.append(error + "_error")
        for target in PINS:
            self.assertEqual(self.results(target, script), expected, target)

    def test_every_field_has_its_own_place(self):
        values = {name: i % 100 + 1 if kind != gen.PIN else i % 6 for i, (name, kind, *_) in enumerate(self.fields)}
        script = [f"ext-facfg-set {name} {value}" for name, value in values.items()]
        self.assertEqual(self.run_script("esp32", script + ["read"])[-1], self.wire(**values))

    def test_vesc_tool(self):
        for target, pins in PINS.items():
            with self.subTest(target):
                good, bad = self.wire(can_id=99, led_front_pin=max(pins)), self.wire(led_front_pin=max(pins) + 1)
                steps = [
                    ("xml", ["786d6c"]),
                    ("ext-facfg-changed", ["-> nil"]),
                    (f"write {good}", ["  store 76 words", "write 1"]),
                    ("read", [good]),
                    ("stored", [good + "0000"]),
                    ("ext-facfg-changed", ["-> t"]),
                    ("ext-facfg-changed", ["-> nil"]),
                    # Rejected as a whole
                    (f"write {bad}", [INVALID, "write 0"]),
                    (f"write 00000000{good[8:]}", ["write 0"]),
                    ("read", [good]),
                    ("ext-facfg-changed", ["-> nil"]),
                    ("reload", []),
                    ("ext-facfg-get can-id", ["-> i32 99"]),
                ]
                self.check(target, steps)

    def test_storage(self):
        for target, pins in PINS.items():
            with self.subTest(target):
                defaults = self.run_script(target, ["defaults"])[-1]
                bad = self.wire(can_id=7, led_front_pin=max(pins) + 1)
                self.check(target, [
                    # Another layout
                    (f"stored {'00' * 304}", []),
                    ("reload", [DEFAULTS]),
                    ("read", [defaults]),
                    ("fail", []),
                    ("ext-facfg-store", ["  store 76 words fails", "  print: facfg: eeprom write failed", "-> nil"]),
                    ("ext-facfg-set can-id 5", ["-> t"]),
                    ("ext-facfg-restore", ["  store 76 words", "-> t"]),
                    ("stored", [defaults + "0000"]),
                    ("ext-facfg-changed", ["-> t"]),
                    # Invalid pins from before stay visible and stored, but are not used
                    (f"stored {bad}0000", []),
                    ("reload", [INVALID]),
                    ("read", [bad]),
                    ("ext-facfg-get led-front-pin", ["-> i32 -1"]),
                    ("ext-facfg-get can-id", ["-> i32 7"]),
                    ("ext-facfg-store", [INVALID, "-> nil"]),
                ])

    def check(self, target, steps):
        expected = [DEFAULTS] + [line for _command, lines in steps for line in lines]
        self.assertEqual(self.run_script(target, [command for command, _lines in steps]), expected)

    def test_defaults_only_use_pins_of_the_chip(self):
        for target, pins in PINS.items():
            expected = b"".join(
                default if kind != gen.PIN or struct.unpack(">i", default)[0] in pins else b"\xff" * 4
                for _name, kind, _offset, default in self.fields).hex()
            self.assertEqual([line[8:] for line in self.run_script(target, ["defaults", "read"])[1:]],
                             [expected] * 2, target)


if __name__ == "__main__":
    unittest.main()
