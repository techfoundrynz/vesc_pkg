"""Real SSBMS native framing plus adapter polling/publication with fake UART."""
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import unittest
ROOT = Path(__file__).resolve().parents[1]

class NativeBmsTests(unittest.TestCase):
    def test_s3_native_image_size(self):
        for name in ("fa_cfg", "fa_led"):
            binary = ROOT / name / f"{name}_esp32s3.bin"
            if not binary.exists():
                self.skipTest("Build the S3 FA native images first")
            header = struct.unpack_from("<6I", binary.read_bytes())
            self.assertEqual(header[1], 2)
            self.assertLessEqual(header[2], 7680, f"{name} code exceeds the reported S3 executable block")

    @unittest.skipUnless(shutil.which("rustc"), "Requires a host Rust compiler")
    def test_protocol(self):
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "protocol"
            subprocess.run(["rustc", "--edition", "2021", "--test", str(ROOT / "native/src/protocol.rs"),
                            "-o", str(binary)], check=True, capture_output=True)
            result = subprocess.run([str(binary)], text=True, capture_output=True)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

CORE_FILES=["lib/utils.lisp", "lib/bms-vars.lisp", "lib/bms.lisp", "lib/bms-backend.lisp", "lib/adapters/ssbms.lisp"]

class SsbmsTests(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("LBM_TEST_RUNNER"), "Set LBM_TEST_RUNNER")
    def test_uart_polling_mapping_staleness_and_stop(self):
        self.run_lisp(CORE_FILES+["lib/adapters/ssbms-uart.lisp"], "tests/ssbms.lisp")

    # ble-client-* and conf-get are not host builtins; the test defines fakes.
    @unittest.skipUnless(os.environ.get("LBM_TEST_RUNNER"), "Set LBM_TEST_RUNNER")
    def test_ble_link_reassembly_loss_and_cleanup(self):
        self.run_lisp(CORE_FILES+["lib/ble-client.lisp", "lib/adapters/ssbms-ble.lisp"], "tests/ssbms_ble.lisp")

    def run_lisp(self, files, test):
        curves=(ROOT / "lib/vehicle.lisp").read_text()
        curves=curves[curves.index("(defun get-voltage-curve"):curves.index("; Provider callbacks:")]
        program="\n".join((ROOT / p).read_text() for p in files)+"\n"+curves+"\n"+(ROOT/test).read_text()
        program=program.replace("@const-start", "").replace("@const-end", "")
        for old,new in [("systime","test-clock"),("secs-since","test-age"),("sleep","test-sleep"),
            ("uart-start","test-start"),("uart-stop","test-stop"),("uart-read","test-read"),
            ("uart-write","test-write"),("ext-facfg-store","test-store"),("can-local-id","test-id"),("can-send-eid","test-can")]:
            program=program.replace("("+old+" ","("+new+" ").replace("("+old+")","("+new+")")
        program=program.replace("(set-bms-val field value)","(test-value field value)")
        program=program.replace("(set-bms-val field index value)","(test-indexed field index value)")
        with tempfile.TemporaryDirectory() as tmp:
            path=Path(tmp)/"ssbms.lisp";path.write_text(program)
            result=subprocess.run([os.environ["LBM_TEST_RUNNER"],"-h","131072",str(path)],text=True,capture_output=True,timeout=30)
            self.assertEqual(result.returncode,1,(result.stdout+result.stderr)[:8000])
            self.assertIn("SUCCESS",result.stdout,result.stdout+result.stderr)
