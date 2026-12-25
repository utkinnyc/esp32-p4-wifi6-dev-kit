#!/usr/bin/env python3
"""Write the bridge record (contract v1) for a Homebridge storage directory.

TXT values follow HAP-NodeJS; see README.md for the source of each field.
"""
import argparse
import base64
import hashlib
import importlib.util
import json
import os
import re
import sys
import tempfile
import time
from pathlib import Path

MAC = re.compile(r"([0-9A-F]{2}:){5}[0-9A-F]{2}")
HEX = re.compile(r"[0-9A-Fa-f]*")
DEFAULT_NAME = "Homebridge"
DEFAULT_MODEL = "homebridge"
CATEGORY_OTHER = 1


class ExportError(Exception):
    pass


def setup_hash(setup_id, username):
    digest = hashlib.sha512((setup_id + username.upper()).encode()).digest()
    return base64.b64encode(digest[:4]).decode()


def instance_name(name, username, add_identifying_material=True):
    if not add_identifying_material:
        return name
    suffix = hashlib.sha512(username.encode()).hexdigest()[:4].upper()
    return f"{name} {suffix}"


def read_json(path):
    try:
        with open(path, encoding="utf-8-sig") as f:
            value = json.load(f)
    except FileNotFoundError:
        raise ExportError(f"{path}: not found") from None
    except (OSError, ValueError) as e:
        raise ExportError(f"{path}: {e}") from None
    if not isinstance(value, dict):
        raise ExportError(f"{path}: must hold a JSON object")
    return value


def parse_port(value):
    if isinstance(value, str) and re.fullmatch(r"[0-9]+", value.strip()):
        value = int(value)
    if isinstance(value, int) and not isinstance(value, bool) and 1 <= value <= 65535:
        return value
    return None


def is_hex_key(value, nbytes):
    return isinstance(value, str) and len(value) == 2 * nbytes and bool(HEX.fullmatch(value))


def build_record(storage, env):
    storage = Path(storage)
    config = read_json(storage / "config.json")
    bridge = config.get("bridge") or {}
    if not isinstance(bridge, dict):
        raise ExportError("config.json: bridge must be an object")

    name = bridge.get("name") or DEFAULT_NAME
    if not isinstance(name, str):
        raise ExportError("config.json: bridge.name must be a string")
    username = bridge.get("username")
    if not isinstance(username, str) or not MAC.fullmatch(username.upper()):
        raise ExportError("config.json: bridge.username must look like XX:XX:XX:XX:XX:XX")
    username = username.upper()
    port = parse_port(bridge.get("port"))
    if port is None:
        raise ExportError("config.json: bridge.port must be a fixed port 1-65535")
    model = bridge.get("model") or DEFAULT_MODEL
    hap = bridge.get("hap")
    add_material = not (isinstance(hap, dict) and hap.get("disableIdentifyingMaterial"))

    info_path = storage / "persist" / f"AccessoryInfo.{username.replace(':', '')}.json"
    info = read_json(info_path)
    # HAP-NodeJS discards a file without valid keys and starts a new, unpaired identity.
    if not (is_hex_key(info.get("signSk"), 64) and is_hex_key(info.get("signPk"), 32)):
        raise ExportError(f"{info_path}: signSk/signPk missing or malformed")

    setup_id = bridge.get("setupID")
    if not (isinstance(setup_id, str) and len(setup_id) == 4):
        setup_id = info.get("setupID")
    if not isinstance(setup_id, str) or not setup_id:
        raise ExportError(f"{info_path}: no setupID yet (start Homebridge once)")

    config_version = info.get("configVersion") or 1
    category = info.get("category") or CATEGORY_OTHER
    paired_clients = info.get("pairedClients") or {}
    for key, value in (("configVersion", config_version), ("category", category)):
        if not isinstance(value, int) or isinstance(value, bool) or value < 0:
            raise ExportError(f"{info_path}: {key} must be a non-negative integer")
    if not isinstance(paired_clients, dict):
        raise ExportError(f"{info_path}: pairedClients must be an object")
    config_version = config_version % 0x10000 or 1

    hostname = env.get("RECORD_HOSTNAME", "")
    if not hostname:
        raise ExportError("RECORD_HOSTNAME is not set")
    addresses = [a.strip() for a in env.get("RECORD_ADDRESSES", "").split(",") if a.strip()]
    if not addresses:
        raise ExportError("RECORD_ADDRESSES is not set")

    return {
        "schema_version": 1,
        "instance_name": instance_name(name, username, add_material),
        "hostname": hostname,
        "addresses": addresses,
        "port": port,
        "txt": {
            "c#": str(config_version),
            "ff": "0",
            "id": username,
            "md": model,
            "pv": "1.1",
            "s#": "1",
            "sf": "0" if paired_clients else "1",
            "ci": str(category),
            "sh": setup_hash(setup_id, username),
        },
    }


def write_if_changed(path, record):
    path = Path(path)
    data = json.dumps(record, indent=2) + "\n"
    try:
        if path.read_text(encoding="utf-8") == data:
            return False
    except FileNotFoundError:
        pass
    fd, tmp = tempfile.mkstemp(dir=path.parent, prefix=f".{path.name}.", suffix=".tmp")
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        os.chmod(tmp, 0o644)
        os.replace(tmp, path)
    except BaseException:
        try:
            os.unlink(tmp)
        except FileNotFoundError:
            pass
        raise
    return True


def contracts_dirs(env):
    if env.get("CONTRACTS_DIR"):
        return [Path(env["CONTRACTS_DIR"])]
    # In the container /app/../contracts is /contracts, so the first entry covers both layouts.
    return [Path(__file__).resolve().parent.parent / "contracts", Path("/contracts")]


def load_validator(env):
    for d in contracts_dirs(env):
        path = d / "validate_record.py"
        if path.is_file():
            spec = importlib.util.spec_from_file_location("validate_record", path)
            module = importlib.util.module_from_spec(spec)
            # Don't leave __pycache__ in the contracts folder, which the exporter doesn't own.
            saved, sys.dont_write_bytecode = sys.dont_write_bytecode, True
            try:
                spec.loader.exec_module(module)
            finally:
                sys.dont_write_bytecode = saved
            return module
    tried = ", ".join(str(d) for d in contracts_dirs(env))
    raise ExportError(f"validate_record.py not found in: {tried}")


def export_once(storage, output, validator, env):
    record = build_record(storage, env)
    errs = validator.errors(record)
    if errs:
        raise ExportError("invalid record: " + "; ".join(errs))
    try:
        return write_if_changed(output, record)
    except OSError as e:
        raise ExportError(f"{output}: {e}") from None


def log(message):
    print(f"{time.strftime('%Y-%m-%dT%H:%M:%S')} export_record: {message}", file=sys.stderr, flush=True)


def main(argv=None, env=None):
    env = os.environ if env is None else env
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--storage", required=True, help="Homebridge storage directory")
    parser.add_argument("--output", required=True, help="bridge record file to write")
    parser.add_argument("--watch", type=float, metavar="SECONDS", help="re-export every SECONDS")
    args = parser.parse_args(argv)
    if args.watch is not None and args.watch <= 0:
        parser.error("--watch must be positive")

    try:
        validator = load_validator(env)
    except ExportError as e:
        log(f"error: {e}")
        return 1

    if args.watch is None:
        try:
            if export_once(args.storage, args.output, validator, env):
                log(f"wrote {args.output}")
            return 0
        except ExportError as e:
            log(f"error: {e}")
            return 1

    last_error = None
    try:
        while True:
            try:
                if export_once(args.storage, args.output, validator, env):
                    log(f"wrote {args.output}")
                last_error = None
            except Exception as e:  # keep serving the last good record
                if str(e) != last_error:
                    log(f"error: {e}")
                last_error = str(e)
            time.sleep(args.watch)
    except KeyboardInterrupt:
        return 0


if __name__ == "__main__":
    sys.exit(main())
