import base64
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path

EXPORTER = Path(__file__).resolve().parent.parent
CONTRACTS = EXPORTER.parent / "contracts"
FIXTURES = Path(__file__).resolve().parent / "fixtures"
sys.path.insert(0, str(EXPORTER))

import export_record as er  # noqa: E402

ENV = {"RECORD_HOSTNAME": "homebridge-vps", "RECORD_ADDRESSES": "203.0.113.10, 198.51.100.7"}
VALIDATOR = er.load_validator({})

# Expected values were computed with Node.js running HAP-NodeJS's own expressions
# (CiaoAdvertiser.computeSetupHash, Accessory.publish identifying material).
UNPAIRED = {
    "schema_version": 1,
    "instance_name": "Homebridge CB36",
    "hostname": "homebridge-vps",
    "addresses": ["203.0.113.10", "198.51.100.7"],
    "port": 51826,
    "txt": {
        "c#": "4", "ff": "0", "id": "E1:91:1A:70:85:AA", "md": "homebridge", "pv": "1.1",
        "s#": "1", "sf": "1", "ci": "2", "sh": "yf4bzw==",
    },
}
PAIRED = {
    "schema_version": 1,
    "instance_name": "VPS Bridge 1296",
    "hostname": "homebridge-vps",
    "addresses": ["203.0.113.10", "198.51.100.7"],
    "port": 51827,
    "txt": {
        "c#": "12", "ff": "0", "id": "C8:D8:58:C6:63:F5", "md": "vps-bridge", "pv": "1.1",
        "s#": "1", "sf": "0", "ci": "2", "sh": "712Omw==",
    },
}


class TempStorage(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp)
        self.out = self.tmp / "bridge-record.json"

    def storage(self, fixture):
        dest = self.tmp / fixture
        shutil.copytree(FIXTURES / fixture, dest)
        return dest

    def edit(self, path, **changes):
        data = json.loads(path.read_text())
        for k, v in changes.items():
            if v is None:
                data.pop(k, None)
            else:
                data[k] = v
        path.write_text(json.dumps(data))

    def edit_bridge(self, storage, **changes):
        path = storage / "config.json"
        data = json.loads(path.read_text())
        data["bridge"].update(changes)
        data["bridge"] = {k: v for k, v in data["bridge"].items() if v is not None}
        path.write_text(json.dumps(data))


class SetupHash(unittest.TestCase):
    def test_apple_homekit_adk_vectors(self):
        # apple/HomeKitADK Tests/HAPAccessorySetupGetSetupHashTest.c, given as hex.
        for setup_id, device_id, hex_hash in [
            ("7OSX", "E1:91:1A:70:85:AA", "C9FE1BCF"),
            ("7OSX", "C8:D8:58:C6:63:F5", "EF5D8E9B"),
        ]:
            expected = base64.b64encode(bytes.fromhex(hex_hash)).decode()
            self.assertEqual(er.setup_hash(setup_id, device_id), expected)

    def test_username_is_uppercased(self):
        self.assertEqual(er.setup_hash("7OSX", "e1:91:1a:70:85:aa"), "yf4bzw==")

    def test_instance_name(self):
        self.assertEqual(er.instance_name("Homebridge", "E1:91:1A:70:85:AA"), "Homebridge CB36")
        self.assertEqual(er.instance_name("Homebridge", "E1:91:1A:70:85:AA", False), "Homebridge")


class BuildRecord(TempStorage):
    def test_unpaired(self):
        self.assertEqual(er.build_record(FIXTURES / "unpaired", ENV), UNPAIRED)

    def test_paired_with_config_setup_id_lowercase_username_and_string_port(self):
        self.assertEqual(er.build_record(FIXTURES / "paired", ENV), PAIRED)

    def test_missing_accessory_info(self):
        with self.assertRaisesRegex(er.ExportError, "AccessoryInfo.E1911A7085AA.json: not found"):
            er.build_record(FIXTURES / "missing-accessory-info", ENV)

    def test_bad_env(self):
        cases = [
            ({"RECORD_ADDRESSES": "203.0.113.10"}, "RECORD_HOSTNAME is not set"),
            ({"RECORD_HOSTNAME": "h"}, "RECORD_ADDRESSES is not set"),
            ({"RECORD_HOSTNAME": "h", "RECORD_ADDRESSES": " , "}, "RECORD_ADDRESSES is not set"),
        ]
        for env, msg in cases:
            with self.subTest(env=env), self.assertRaisesRegex(er.ExportError, msg):
                er.build_record(FIXTURES / "unpaired", env)

    def test_bad_env_values_fail_validation(self):
        for env, msg in [
            ({"RECORD_HOSTNAME": "bad.host", "RECORD_ADDRESSES": "203.0.113.10"}, "hostname"),
            ({"RECORD_HOSTNAME": "h", "RECORD_ADDRESSES": "203.0.113.10,not-an-ip"}, "not-an-ip"),
        ]:
            with self.subTest(env=env), self.assertRaisesRegex(er.ExportError, msg):
                er.export_once(FIXTURES / "unpaired", self.out, VALIDATOR, env)
            self.assertFalse(self.out.exists())

    def test_disable_identifying_material(self):
        s = self.storage("unpaired")
        self.edit_bridge(s, hap={"disableIdentifyingMaterial": True})
        self.assertEqual(er.build_record(s, ENV)["instance_name"], "Homebridge")

    def test_config_version_bounds_and_defaults(self):
        s = self.storage("unpaired")
        info = s / "persist/AccessoryInfo.E1911A7085AA.json"
        for value, expected in [(None, "1"), (0, "1"), (65535, "65535"), (65536, "1"), (65538, "2")]:
            self.edit(info, configVersion=value)
            self.assertEqual(er.build_record(s, ENV)["txt"]["c#"], expected)

    def test_missing_category_is_other(self):
        s = self.storage("unpaired")
        self.edit(s / "persist/AccessoryInfo.E1911A7085AA.json", category=None)
        self.assertEqual(er.build_record(s, ENV)["txt"]["ci"], "1")

    def test_config_errors(self):
        for change, msg in [
            ({"port": None}, "bridge.port"),
            ({"port": 0}, "bridge.port"),
            ({"username": "E1:91:1A:70:85"}, "bridge.username"),
            ({"username": None}, "bridge.username"),
        ]:
            s = self.storage("unpaired")
            self.edit_bridge(s, **change)
            with self.subTest(change=change), self.assertRaisesRegex(er.ExportError, msg):
                er.build_record(s, ENV)
            shutil.rmtree(s)

    def test_accessory_info_errors(self):
        for change, msg in [
            ({"signSk": "00" * 10}, "signSk/signPk"),
            ({"signPk": None}, "signSk/signPk"),
            ({"setupID": ""}, "no setupID"),
            ({"pairedClients": ["x"]}, "pairedClients"),
            ({"configVersion": "4"}, "configVersion"),
        ]:
            s = self.storage("unpaired")
            self.edit(s / "persist/AccessoryInfo.E1911A7085AA.json", **change)
            with self.subTest(change=change), self.assertRaisesRegex(er.ExportError, msg):
                er.build_record(s, ENV)
            shutil.rmtree(s)

    def test_bad_json(self):
        s = self.storage("unpaired")
        (s / "config.json").write_text("{not json")
        with self.assertRaisesRegex(er.ExportError, "config.json"):
            er.build_record(s, ENV)


class Write(TempStorage):
    def test_writes_only_when_changed(self):
        self.assertTrue(er.export_once(FIXTURES / "unpaired", self.out, VALIDATOR, ENV))
        before = os.stat(self.out)
        time.sleep(0.01)
        self.assertFalse(er.export_once(FIXTURES / "unpaired", self.out, VALIDATOR, ENV))
        after = os.stat(self.out)
        self.assertEqual((before.st_ino, before.st_mtime_ns), (after.st_ino, after.st_mtime_ns))
        self.assertEqual(after.st_mode & 0o777, 0o644)
        self.assertTrue(er.export_once(FIXTURES / "paired", self.out, VALIDATOR, ENV))
        self.assertEqual(json.loads(self.out.read_text()), PAIRED)
        self.assertEqual(sorted(p.name for p in self.tmp.iterdir()), ["bridge-record.json"])

    def test_failure_keeps_last_good_file(self):
        er.export_once(FIXTURES / "unpaired", self.out, VALIDATOR, ENV)
        with self.assertRaises(er.ExportError):
            er.export_once(FIXTURES / "missing-accessory-info", self.out, VALIDATOR, ENV)
        self.assertEqual(json.loads(self.out.read_text()), UNPAIRED)


class Cli(TempStorage):
    """End-to-end: run the CLI as a subprocess, then check the file with the contract validator."""

    def run_cli(self, script, storage, *extra, env=None):
        full_env = {**os.environ, **ENV, **(env or {})}
        return subprocess.run(
            [sys.executable, str(script), "--storage", str(storage), "--output", str(self.out), *extra],
            env=full_env, capture_output=True, text=True, timeout=30,
        )

    def validate(self):
        return subprocess.run(
            [sys.executable, str(CONTRACTS / "validate_record.py"), str(self.out)],
            capture_output=True, text=True,
        )

    def test_one_shot(self):
        for fixture, expected in [("unpaired", UNPAIRED), ("paired", PAIRED)]:
            with self.subTest(fixture=fixture):
                r = self.run_cli(EXPORTER / "export_record.py", FIXTURES / fixture)
                self.assertEqual(r.returncode, 0, r.stderr)
                v = self.validate()
                self.assertEqual(v.returncode, 0, v.stderr)
                self.assertEqual(json.loads(self.out.read_text()), expected)

    def test_one_shot_errors_exit_non_zero(self):
        r = self.run_cli(EXPORTER / "export_record.py", FIXTURES / "missing-accessory-info")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("not found", r.stderr)
        r = self.run_cli(EXPORTER / "export_record.py", FIXTURES / "unpaired", env={"RECORD_HOSTNAME": ""})
        self.assertNotEqual(r.returncode, 0)
        self.assertFalse(self.out.exists())

    def test_contracts_dir(self):
        r = self.run_cli(EXPORTER / "export_record.py", FIXTURES / "unpaired",
                         env={"CONTRACTS_DIR": str(self.tmp / "nowhere")})
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("validate_record.py not found", r.stderr)
        r = self.run_cli(EXPORTER / "export_record.py", FIXTURES / "unpaired", env={"CONTRACTS_DIR": str(CONTRACTS)})
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_container_layout(self):
        # Mirrors the documented mounts: exporter at /app, contracts at /contracts.
        (self.tmp / "app").mkdir()
        shutil.copy(EXPORTER / "export_record.py", self.tmp / "app")
        shutil.copytree(CONTRACTS, self.tmp / "contracts")
        r = self.run_cli(self.tmp / "app" / "export_record.py", FIXTURES / "unpaired")
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(self.validate().returncode, 0)

    def wait_for(self, predicate, timeout=10):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if predicate():
                return True
            time.sleep(0.05)
        return False

    def read_out(self):
        try:
            return json.loads(self.out.read_text())
        except (OSError, ValueError):
            return None

    def test_watch(self):
        s = self.storage("unpaired")
        info = s / "persist/AccessoryInfo.E1911A7085AA.json"
        p = subprocess.Popen(
            [sys.executable, str(EXPORTER / "export_record.py"), "--storage", str(s),
             "--output", str(self.out), "--watch", "0.05"],
            env={**os.environ, **ENV}, stderr=subprocess.PIPE, text=True,
        )
        self.addCleanup(p.wait)
        self.addCleanup(p.terminate)
        self.assertTrue(self.wait_for(lambda: self.read_out() == UNPAIRED))

        self.edit(info, pairedClients={"00000000-0000-0000-0000-000000000001": "22" * 32})
        self.assertTrue(self.wait_for(lambda: (self.read_out() or {}).get("txt", {}).get("sf") == "0"))
        good = self.out.read_text()

        info.write_text("{broken")
        time.sleep(0.5)
        self.assertIsNone(p.poll(), "watch mode must keep running after an error")
        self.assertEqual(self.out.read_text(), good)
        self.assertEqual(self.validate().returncode, 0)

        p.terminate()
        _, stderr = p.communicate(timeout=10)
        self.assertEqual(stderr.count("error:"), 1, stderr)
        self.assertEqual(stderr.count("wrote"), 2, stderr)


if __name__ == "__main__":
    unittest.main()
