"""Config data for host builds of ../native, without needing VESC Tool."""
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "conf"))
import gen_native

if __name__ == "__main__":
    gen_native.generate(Path(sys.argv[1]))
