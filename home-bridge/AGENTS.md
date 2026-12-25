# home-bridge: rules for agents

Read [README.md](README.md) first for the architecture.

## Workstreams and folder ownership

Touch only your own folder. A bug in someone else's folder goes to its owner, not into your diff.

| Workstream | Owns | Check that must pass |
|---|---|---|
| F0 foundation | `home-bridge/AGENTS.md`, `home-bridge/README.md`, `home-bridge/contracts/`, `.github/workflows/home-bridge.yml` | `bash home-bridge/contracts/ci.sh` |
| VPS Homebridge | `home-bridge/vps/` | `bash home-bridge/vps/ci.sh` |
| Record exporter | `home-bridge/exporter/` | `bash home-bridge/exporter/ci.sh` |
| Mac announcer | `home-bridge/announcer-mac/` | `bash home-bridge/announcer-mac/ci.sh` |
| P4 firmware | `home-bridge/firmware/p4-announcer/` | `bash home-bridge/firmware/p4-announcer/ci.sh` |

Each workstream adds its own `ci.sh`, which must run on a stock `ubuntu-24.04` GitHub runner with no extra setup step. CI runs every `ci.sh` that exists (see `.github/workflows/home-bridge.yml`). A `ci.sh` may use Docker, which the runner has.

## Shared contract

`contracts/bridge-record.schema.json` (v1) describes the **bridge record**: everything an announcer needs to advertise the remote Homebridge as `_hap._tcp`. `contracts/validate_record.py FILE...` checks a file (stdlib only). Use `contracts/examples/valid-*.json` as fixtures. Changing the contract is an F0 change.

## Interfaces between workstreams

- **Exporter** reads Homebridge's storage directory (`config.json` and `persist/AccessoryInfo.*.json`) and writes one bridge record, atomically (write a temp file, then rename), to the `--output` file. Inputs not present in Homebridge's files come from environment variables: `RECORD_HOSTNAME` (a single DNS label) and `RECORD_ADDRESSES` (comma-separated public IPv4 addresses of the VPS). Command line: `python3 export_record.py --storage DIR --output FILE [--watch SECONDS]`. Python 3 stdlib only, so it runs in a stock `python:3` image with `home-bridge/exporter/` mounted at `/app` and `home-bridge/contracts/` mounted at `/contracts`.
- **VPS** runs Homebridge with a fixed HAP port, runs the exporter as a sidecar that mounts `../exporter/` and the Homebridge storage read-only, and serves the record read-only at `GET http://<vps>:8090/bridge-record.json`.
- **Announcers** (Mac script, P4 firmware) take a `RECORD_URL`, fetch and validate the record, publish `<hostname>.local` → `addresses` plus the `_hap._tcp` service, then poll about every 60 s and re-announce when the record changes. If a fetch fails, keep announcing the last good record.

## Safety

- No secrets in the repo: no Wi-Fi passwords, pincodes, API keys or real IP addresses. Use placeholders and `.example` files, and gitignore the real files.
- Never deploy to the VPS or flash the board. Those need the user's explicit go-ahead.
- One behaviour change per PR. Report check results with the actual command output.
