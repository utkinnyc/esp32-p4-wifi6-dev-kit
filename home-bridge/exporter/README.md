# exporter

Reads a Homebridge storage directory and writes the bridge record ([contract v1](../contracts/bridge-record.schema.json)). A Rust binary in the `home-bridge/` workspace.

```sh
RECORD_HOSTNAME=homebridge-vps RECORD_ADDRESSES=203.0.113.10 \
  exporter --storage /homebridge --output /records/bridge-record.json [--watch 10]
```

- Reads `config.json` (`bridge.name`, `bridge.username`, `bridge.port`, plus `setupID`, `model` and `hap` if set) and `persist/AccessoryInfo.<USERNAME>.json`.
- `bridge.port` must be fixed; a random port can't be read from disk.
- Builds a `bridge_record::Record`, checks `validate()`, and writes `to_json()` atomically (temp file in the same directory, then rename, mode 0644), only when the content changed.
- One-shot mode exits 1 on any error (2 on bad arguments). `--watch` logs errors, keeps the last good file and keeps going.

Tests: `bash ci.sh` (fmt, clippy, unit and end-to-end tests, then the Docker image; the Docker steps are skipped when Docker is missing outside CI). The fixtures use fake keys, and the device and setup IDs from Apple's HomeKitADK setup-hash test.

## Docker image

`docker build -f exporter/Dockerfile home-bridge`. It builds in `rust:1.100.0-slim-trixie` and runs on `debian:trixie-20261218-slim`, both pinned by digest.

The image runs as **root**. `homebridge/homebridge:2026-12-22` runs Homebridge as root unless `HOMEBRIDGE_RUN_AS_USER` is set, and HAP-NodeJS writes `persist/` files with mode 0600 (`HAPFileStorage.ts`, `FILE_MODE`), so only uid 0 can read them. Root here needs no capabilities, so run it with the storage mounted `:ro`, `read_only: true`, `cap_drop: [ALL]` and `no-new-privileges`, as `ci.sh` does. If Homebridge runs with `HOMEBRIDGE_RUN_AS_USER=1`, its files belong to uid/gid 858 (or `PUID`/`PGID`); then run the exporter with `user: "858:858"` instead.

Use `init: true` in Compose: the binary doesn't handle SIGTERM, and as PID 1 it would otherwise ignore `docker stop` until the timeout.

## Where each field comes from

Every value matches what Homebridge advertises. Sources are pinned to [HAP-NodeJS `2bfda69`](https://github.com/homebridge/HAP-NodeJS/tree/2bfda69e09697e643abca8106a663ce7a8e91dfb) and [homebridge `c667546`](https://github.com/homebridge/homebridge/tree/c6675469c22832557c05e0570dea3ff690a18bbc).

| Field | Value | Source |
|---|---|---|
| `c#` | `configVersion` from AccessoryInfo, default 1, wrapped to 1–65535 | `Advertiser.ts` `CiaoAdvertiser.createTxt` → `AccessoryInfo.ts` `getConfigVersion`, `load`, `ensureConfigVersionBounds` |
| `ff` | `0` (no feature flags passed) | `Advertiser.ts` `createTxt` → `CiaoAdvertiser.ff()` |
| `id` | `bridge.username`, uppercased | `createTxt` (`accessoryInfo.username`); homebridge `server.ts` `loadConfig` uppercases it |
| `md` | `bridge.model`, default `homebridge` | `Accessory.ts` `publish` (Model characteristic); homebridge `bridgeService.ts` `publishBridge`, `DEFAULT_BRIDGE_DEFAULTS` |
| `pv` | `1.1` | `CiaoAdvertiser.protocolVersion` |
| `s#` | `1` | `createTxt` |
| `sf` | `1` if `pairedClients` is empty, else `0` | `createTxt` (`StatusFlag.NOT_PAIRED`) → `AccessoryInfo.paired` |
| `ci` | `category` from AccessoryInfo, default 1 (Homebridge saves 2, bridge) | `createTxt` → `AccessoryInfo.load`; `Accessory.publish`; `publishBridge` (`Categories.BRIDGE`) |
| `sh` | base64 of the first 4 bytes of SHA-512(setupID + username uppercased) | `Advertiser.ts` `CiaoAdvertiser.computeSetupHash` |
| setupID (for `sh`) | `bridge.setupID` if 4 characters, else AccessoryInfo `setupID` | `Accessory.ts` `publish`; `bridgeService.ts` `publishBridge` |
| `instance_name` | `bridge.name` (default `Homebridge`) + space + first 4 hex of SHA-512(username), uppercased; no suffix with `hap.disableIdentifyingMaterial` | `Accessory.ts` `publish` (identifying material, `displayName`); `CiaoAdvertiser` constructor (`name: displayName`); `bridgeService.ts` `shouldAddIdentifyingMaterial` |
| file name | `AccessoryInfo.<username without colons, uppercased>.json` | `AccessoryInfo.persistKey` |

An AccessoryInfo file without valid `signSk`/`signPk` is an error: HAP-NodeJS discards such a file and starts a new, unpaired identity (`AccessoryInfo.load`, `isPairingRecord`).
