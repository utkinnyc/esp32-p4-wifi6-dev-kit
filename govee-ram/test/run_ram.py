"""Run this project's ESP-IDF 5.5 RAM image via the P4 ROM, then reboot the installed program."""
import argparse
from pathlib import Path
import re
import time
from types import SimpleNamespace

from esptool import ESPLoader, cmds
from esptool.targets.esp32p4 import ESP32P4ROM


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("port", nargs="?")
    parser.add_argument("--check-only", action="store_true", help="validate the image without opening a serial port")
    parser.add_argument("--baud", type=int, default=115200)
    args = parser.parse_args()
    if not args.check_only and not args.port:
        parser.error("a serial port is required unless using --check-only")
    project = Path(__file__).resolve().parents[1]
    image_path = str(project / "build/govee_ram.bin")
    if "CONFIG_APP_BUILD_TYPE_RAM=y" not in (project / "sdkconfig").read_text().splitlines():
        raise SystemExit("Expected ESP-IDF RAM configuration")
    image = cmds.LoadFirmwareImage("ESP32-P4", image_path)
    ranges = [(0x30100000, 0x30102000), (0x4ff20000, 0x4ffaefc0), (0x50108000, 0x5010fa80)]
    for segment in image.segments:
        if not any(lo <= segment.addr and segment.addr + len(segment.data) <= hi for lo, hi in ranges):
            raise SystemExit(f"Refusing non-RAM segment at {segment.addr:#x}")
    if not 0x4ff20000 <= image.entrypoint < 0x4ffaefc0:
        raise SystemExit("Expected P4 SRAM entry point")
    if args.check_only:
        print(f"RAM image OK: {len(image.segments)} segments, entry point {image.entrypoint:#x}")
        return 0
    target = ESP32P4ROM(args.port)
    try:
        target.connect()
        if target.get_chip_revision() != 301:
            raise SystemExit("This test build is for the P4 v3.1")
        if args.baud != 115200:
            target.change_baud(args.baud)
        cmds.load_ram(target, SimpleNamespace(filename=image_path))
        port = target._port
        port.baudrate = 115200
        port.timeout = 0.5
        until = time.monotonic() + 180
        while time.monotonic() < until:
            line = port.readline().decode(errors="replace").strip()
            if not line:
                continue
            print(line, flush=True)
            done = re.search(r"lamp-test: DONE (\d+)/(\d+)", line)
            if done:
                return int(done[1] != done[2] or int(done[1]) == 0)
            if any(s in line for s in ["Guru Meditation", "abort() was called", "panic'ed"]):
                time.sleep(0.3)
                print(port.read_all().decode(errors="replace")[:2000])
                return 1
            if re.search(r"controller (init|enable) (?!0$)|step 0 failed", line):
                return 1
        raise SystemExit("RAM test timed out")
    finally:
        ESPLoader.hard_reset(target)
        target._port.close()


if __name__ == "__main__":
    raise SystemExit(main())
