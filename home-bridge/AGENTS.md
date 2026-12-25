# home-bridge: rules for agents

Read [README.md](README.md) first for the architecture.

## Workstreams and folder ownership

Touch only your own folder. A bug in someone else's folder goes to its owner, not into your diff.

| Workstream | Owns | Check that must pass |
|---|---|---|
| F0 foundation | `home-bridge/AGENTS.md`, `home-bridge/README.md`, `home-bridge/Cargo.toml`, `home-bridge/.gitignore`, `home-bridge/contracts/`, `.github/workflows/home-bridge.yml` | `bash home-bridge/contracts/ci.sh` |
| VPS Homebridge | `home-bridge/vps/` | `bash home-bridge/vps/ci.sh` |
| Record exporter | `home-bridge/exporter/` | `bash home-bridge/exporter/ci.sh` |
| Mac announcer | `home-bridge/announcer-mac/` | `bash home-bridge/announcer-mac/ci.sh` |
| P4 firmware | `home-bridge/firmware/p4-announcer/` | `bash home-bridge/firmware/p4-announcer/ci.sh` |

Each workstream adds its own `ci.sh`, which must run on a stock `ubuntu-24.04` GitHub runner with no extra setup step. CI runs every `ci.sh` that exists (see `.github/workflows/home-bridge.yml`). A `ci.sh` may use Docker, and the runner's preinstalled stable Rust toolchain.

## Rust workspace

Everything except the firmware is Rust, in one Cargo workspace at `home-bridge/` (members `contracts`, `exporter`, `announcer-mac`; edition 2024, MSRV 1.88). F0 created placeholder crates for `exporter/` and `announcer-mac/`. Each owner replaces its own crate's code and `Cargo.toml` body.

- Shared versions live in `[workspace.dependencies]`: `serde`, `serde_json`, `sha2`, `base64` (user-approved). Adding any other crate needs the user's approval, so stop and report.
- `Cargo.lock` is shared. Commit it with `--locked`-clean builds. On a merge conflict, keep both sides' dependencies and regenerate it.
- Every crate passes `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings` (workspace lints deny `clippy::all` and forbid `unsafe`) and `cargo test --locked`.
- On this Mac, cargo is at `/opt/homebrew/opt/rustup/bin` (not on PATH by default).

## Shared contract

`contracts/bridge-record.schema.json` (v1) describes the **bridge record**: everything an announcer needs to advertise the remote Homebridge as `_hap._tcp`. The `bridge-record` crate (`contracts/`) is its single implementation: `Record::from_json` parses and validates, returning every problem found; `Record::to_json` writes stable pretty JSON; `Record` derives `PartialEq` for change detection. `cargo run -p bridge-record --bin validate-record -- FILE...` checks files from the shell. The C firmware keeps its own C copy of the rules, tested against the same examples. Use `contracts/examples/valid-*.json` as fixtures. Changing the contract is an F0 change.

## Interfaces between workstreams

- **Exporter** reads Homebridge's storage directory (`config.json` and `persist/AccessoryInfo.*.json`) and writes one bridge record, atomically (write a temp file, then rename), to the `--output` file. Inputs not present in Homebridge's files come from environment variables: `RECORD_HOSTNAME` (a single DNS label) and `RECORD_ADDRESSES` (comma-separated public IPv4 addresses of the VPS). Command line: `exporter --storage DIR --output FILE [--watch SECONDS]`. It ships as a Docker image built from `exporter/Dockerfile` with build context `home-bridge/`.
- **VPS** runs Homebridge with a fixed HAP port, builds and runs the exporter image as a sidecar with the Homebridge storage mounted read-only, and serves the record read-only at `GET http://<vps>:8090/bridge-record.json`.
- **Announcers** (Mac binary, P4 firmware) take a `RECORD_URL`, fetch and validate the record, publish `<hostname>.local` → `addresses` plus the `_hap._tcp` service, then poll about every 60 s and re-announce when the record changes. If a fetch fails, keep announcing the last good record.

## Safety

- No secrets in the repo: no Wi-Fi passwords, pincodes, API keys or real IP addresses. Use placeholders and `.example` files, and gitignore the real files.
- Never deploy to the VPS or flash the board. Those need the user's explicit go-ahead.
- One behaviour change per PR. Report check results with the actual command output.
