#!/usr/bin/env python3
"""Validate bridge-record JSON files against the v1 contract.

Stdlib only, so every workstream and CI job can run it without installs.
Mirrors bridge-record.schema.json; keep the two in step.
"""
import ipaddress
import json
import re
import sys

LABEL = re.compile(r"^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$")
TXT_RULES = {
    "c#": re.compile(r"^[1-9][0-9]*$"),
    "ff": re.compile(r"^[0-9]+$"),
    "id": re.compile(r"^([0-9A-F]{2}:){5}[0-9A-F]{2}$"),
    "md": re.compile(r"^.+$"),
    "pv": re.compile(r"^[0-9]+\.[0-9]+$"),
    "s#": re.compile(r"^[0-9]+$"),
    "sf": re.compile(r"^[01]$"),
    "ci": re.compile(r"^[0-9]+$"),
    "sh": re.compile(r"^[A-Za-z0-9+/]{6}==$"),
}
TOP_KEYS = {"schema_version", "instance_name", "hostname", "addresses", "port", "txt"}


def errors(record):
    if not isinstance(record, dict):
        return ["record must be an object"]
    errs = []
    missing = TOP_KEYS - record.keys()
    extra = record.keys() - TOP_KEYS
    errs += [f"missing key: {k}" for k in sorted(missing)]
    errs += [f"unknown key: {k}" for k in sorted(extra)]
    if missing:
        return errs

    sv = record["schema_version"]
    if not isinstance(sv, int) or isinstance(sv, bool) or sv != 1:
        errs.append("schema_version must be 1")
    name = record["instance_name"]
    if not isinstance(name, str) or not 1 <= len(name) <= 63:
        errs.append("instance_name must be a string of 1-63 characters")
    if not isinstance(record["hostname"], str) or not LABEL.fullmatch(record["hostname"]):
        errs.append("hostname must be a single DNS label")

    addrs = record["addresses"]
    if not isinstance(addrs, list) or not addrs:
        errs.append("addresses must be a non-empty list")
    else:
        for a in addrs:
            try:
                if not isinstance(a, str):
                    raise TypeError
                ipaddress.IPv4Address(a)
            except (ipaddress.AddressValueError, TypeError):
                errs.append(f"not an IPv4 address: {a!r}")

    port = record["port"]
    if not isinstance(port, int) or isinstance(port, bool) or not 1 <= port <= 65535:
        errs.append("port must be an integer 1-65535")

    txt = record["txt"]
    if not isinstance(txt, dict):
        return errs + ["txt must be an object"]
    for k, v in txt.items():
        if not isinstance(v, str):
            errs.append(f"txt[{k}] must be a string")
    for k, rule in TXT_RULES.items():
        if k not in txt:
            errs.append(f"txt missing key: {k}")
        elif isinstance(txt[k], str) and not rule.fullmatch(txt[k]):
            errs.append(f"txt[{k}] has invalid value {txt[k]!r}")
    return errs


def _no_duplicates(pairs):
    keys = [k for k, _ in pairs]
    dupes = {k for k in keys if keys.count(k) > 1}
    if dupes:
        raise ValueError(f"duplicate keys: {sorted(dupes)}")
    return dict(pairs)


def main(paths):
    if not paths:
        print("usage: validate_record.py FILE...", file=sys.stderr)
        return 2
    failed = False
    for path in paths:
        try:
            with open(path, encoding="utf-8") as f:
                errs = errors(json.load(f, object_pairs_hook=_no_duplicates))
        except (OSError, ValueError) as e:
            errs = [str(e)]
        for e in errs:
            print(f"{path}: {e}", file=sys.stderr)
        failed |= bool(errs)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
