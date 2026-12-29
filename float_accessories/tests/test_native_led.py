"""Drive the real LED library through a fake firmware, and check that it does exactly
what it did before: lib_esp_led_strip_rs/tests/expected.txt has a digest of the output of
every scenario. They came from the C version this was ported from, except for
"allocations". After an intended change, run this file with "update" to renew them."""
import hashlib
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import unittest

REPO = Path(__file__).resolve().parents[2]
LIBRARY = REPO / "lib_esp_led_strip_rs/esp_led_strip"
TESTS = REPO / "lib_esp_led_strip_rs/tests"
RUST = REPO / "c_libs/express/rust"
sys.path.insert(0, str(TESTS))
from scenarios import SCENARIOS


def run_scenarios():
    subprocess.run(["cargo", "build", "--quiet", "--locked", "--target-dir", "target/host"], cwd=LIBRARY, check=True)
    with tempfile.TemporaryDirectory() as tmp:
        binary = Path(tmp) / "harness"
        subprocess.run(["gcc", "-g", "-O1", "-Wall", "-Wextra", "-fsanitize=address,undefined",
                        "-fno-sanitize-recover=undefined", f"-I{RUST}", f"-I{REPO / 'c_libs'}",
                        str(TESTS / "harness.c"), str(LIBRARY / "target/host/debug/librust_lib.a"),
                        "-lpthread", "-ldl", "-lm", "-o", str(binary)], check=True)
        for name, script in SCENARIOS.items():
            command = [str(binary)] + ([] if name == "allocations" else ["no allocation count"])
            yield name, subprocess.run(command, input="\n".join(script()) + "\n", text=True, capture_output=True)


def digest(result):
    return hashlib.sha256(result.stdout.encode()).hexdigest()[:32]


class NativeLedTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("gcc") and shutil.which("cargo"), "Requires host C and Rust compilers")
    def test_behaviour(self):
        lines = (TESTS / "expected.txt").read_text().splitlines()
        expected = {name: value for value, name in (line.split(" ", 1) for line in lines)}
        self.assertEqual(set(expected), set(SCENARIOS))
        for name, result in run_scenarios():
            with self.subTest(name):
                self.assertEqual(result.returncode, 0, result.stderr[-2000:])
                self.assertEqual(digest(result), expected[name])

    def test_interface_matches_header(self):
        header = (REPO / "c_libs/express/vesc_c_if.h").read_text(encoding="utf-8")
        header = re.sub(r"/\*.*?\*/|//[^\n]*", "", header, flags=re.S)
        header = header[:header.index("} vesc_c_if;")]
        header = header[header.rindex("typedef struct"):]
        c = [re.search(r"\(\*\s*(\w+)\)|(\w+)$", slot.strip()) for slot in header[header.index("{") + 1:].split(";")[:-1]]
        c = [name[1] or name[2] for name in c]
        rust = (RUST / "src/interface.rs").read_text(encoding="utf-8")
        rust = rust[rust.index("pub struct Interface {"):]
        rust = re.findall(r"^    pub (\w+):", rust[:rust.index("\n}")], flags=re.M)
        self.assertEqual([re.sub("^lbm_enc_sym_", "sym_", name) for name in c], rust)

    @unittest.skipUnless((LIBRARY / "esp_led_strip_esp32s3.bin").is_file(), "Build S3 LED library first")
    def test_s3_executable_size(self):
        header = struct.unpack_from("<6I", (LIBRARY / "esp_led_strip_esp32s3.bin").read_bytes())
        self.assertEqual(header[1], 2)
        # This firmware/device reports 7680 as its largest executable block.
        self.assertLessEqual(header[2], 7680, "S3 LED code exceeds the reported executable block")


if __name__ == "__main__" and sys.argv[1:] == ["update"]:
    (TESTS / "expected.txt").write_text("".join(f"{digest(r)} {name}\n" for name, r in run_scenarios()))
