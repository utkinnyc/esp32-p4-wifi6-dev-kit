"""Check the build-only profile and optionally compare a local 16 MiB factory backup."""
import argparse
import json
from pathlib import Path
import struct


def layout(data):
    entries = {}
    for offset in range(0, 0xC00, 32):
        magic, kind, subtype, start, size, label, flags = struct.unpack_from("<HBBII16sI", data, offset)
        if magic != 0x50AA:
            break
        entries[label.rstrip(b"\0").decode()] = (kind, subtype, start, size, flags)
    return entries


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--backup", type=Path)
    args = parser.parse_args()
    build = Path(__file__).resolve().parents[1] / "build-wall"
    config = json.loads((build / "config/sdkconfig.json").read_text())
    assert config["APP_BUILD_TYPE_APP_2NDBOOT"] and config["BOOTLOADER_APP_ROLLBACK_ENABLE"]
    assert config["ESPTOOLPY_FLASHSIZE"] == "16MB"
    assert config["PARTITION_TABLE_OFFSET"] == 0x8000
    assert not json.loads((build / "flasher_args.json").read_text())["flash_files"]
    for name in ("flash_args", "app-flash_args", "partition-table-flash_args", "bootloader-flash_args", "otadata-flash_args"):
        assert ".bin" not in (build / name).read_text(), name

    table = layout((build / "partition_table/partition-table.bin").read_bytes())
    assert table["factory"] == (0, 0, 0x110000, 0x500000, 0)
    assert table["ota_0"] == (0, 0x10, 0x610000, 0x200000, 0)
    assert table["ota_1"] == (0, 0x11, 0x810000, 0x200000, 0)
    assert table["storage"] == (1, 0x82, 0xA10000, 0x500000, 0)
    assert table["home_nvs"] == (1, 2, 0xF10000, 0x20000, 0)
    size = (build / "govee_ram.bin").stat().st_size
    assert 0 < size <= table["ota_0"][3]
    print(f"Wall profile OK, {size} bytes, default flash files disabled")

    if args.backup:
        backup = args.backup.read_bytes()
        assert len(backup) == 16 * 1024 * 1024
        original = layout(backup[0x8000:0x9000])
        assert original["factory"] == (0, 0, 0x110000, 0x900000, 0)
        assert set(original) == {"factory", "nvsfactory", "nvs", "otadata", "phy_init", "storage"}
        for name in original.keys() - {"factory"}:
            assert original[name] == table[name], name
        for name in ("ota_0", "ota_1", "home_nvs", "otadata"):
            start, length = table[name][2:4]
            assert backup[start:start + length] == b"\xff" * length, name
        print("Backup matches the expected factory layout and new regions are blank")


if __name__ == "__main__":
    main()
