# vps

Homebridge on a VPS, plus a sidecar that exports the bridge record and a read-only server for it.

| Service | Image | Port |
|---|---|---|
| `homebridge` | `homebridge/homebridge:2026-12-22` | 51826/tcp (HAP, public), 8581 (UI, `127.0.0.1` only) |
| `record-exporter` | `home-bridge-exporter:local`, built from `../exporter/Dockerfile` (context `home-bridge/`) | none; writes `/records/bridge-record.json` every 30 s |
| `record-server` | `nginx:1.30.9-alpine` | 8090/tcp, serves only `GET /bridge-record.json` |

Bridge networking, not host mode: mDNS does nothing on a VPS. The home LAN announcer does the advertising.

## Deploy (run these yourself, after go-ahead)

Needs Docker Engine with Compose v2 on the VPS, and the whole repo checked out: the exporter image builds from `home-bridge/`.

```sh
git clone <this repo> && cd <repo>/home-bridge/vps
cp .env.example .env        # set RECORD_HOSTNAME and the VPS's public IPv4 in RECORD_ADDRESSES
docker compose up -d --build
docker compose logs -f homebridge record-exporter
curl -s http://127.0.0.1:8090/bridge-record.json
```

The first `--build` compiles the Rust exporter on the VPS. Expect several minutes on a 1 vCPU box and around 1 to 2 GB of RAM while linking; on a 1 GB VPS, add swap first. Later builds reuse Docker's layer cache. After `git pull`, run `docker compose up -d --build` again.

The compose file passes only arguments (`--storage … --output … --watch 30`) to the exporter, so it assumes the image's entrypoint is the `exporter` binary. If `exporter/Dockerfile` changes that, update `command:` here.

Homebridge writes a real `homebridge-data/config.json` on first run, with its own `username` and `pin`. `config.json.example` only shows the shape. To start from it instead, copy it to `homebridge-data/config.json` before the first `up` and change `username` and `pin`.

`bridge.port` must stay `51826`. The compose file publishes exactly that port, and the exporter puts it in the record. Child bridges and external accessories use other ports that are not published, so keep plugins on the main bridge.

## Firewall

Allow 51826 and 8090 only from the home's public IP (`203.0.113.50` below). Xfinity can change that IP without notice. If Apple Home stops reaching the bridge, check it first and update the rules.

Docker-published ports skip ufw's INPUT rules, so ufw alone does not protect 51826 or 8090. Use the VPS provider's cloud firewall (easiest, covers IPv4 and IPv6), or add rules to Docker's `DOCKER-USER` chain:

```sh
sudo ufw allow OpenSSH
sudo ufw default deny incoming
sudo ufw enable
for p in 51826 8090; do
  sudo iptables -I DOCKER-USER -p tcp -m conntrack --ctorigdstport "$p" --ctdir ORIGINAL ! -s 203.0.113.50 -j DROP
done
```

`DOCKER-USER` rules do not survive a reboot unless saved (for example with `iptables-persistent`). Do the same with `ip6tables` if Docker has IPv6 enabled.

## Homebridge UI

Port 8581 listens on the VPS's loopback only. From the Mac:

```sh
ssh -N -L 8581:127.0.0.1:8581 user@203.0.113.10
```

Then open <http://localhost:8581>.

## Data and backups

- `homebridge-data/` (gitignored) holds `config.json`, plugins, and `persist/`, which has the pairing keys. Losing `persist/` means re-pairing every accessory in Apple Home. Treat it as a secret.
- Back up with the UI's Backup page, or `docker compose stop homebridge && sudo tar czf hb-$(date +%F).tgz homebridge-data && docker compose start homebridge`. Keep copies off the VPS.
- The `records` Docker volume holds only `bridge-record.json`; the exporter rebuilds it, so it needs no backup.

## Check

`bash ci.sh` (needs Docker, cargo and a free port 8090; never builds the exporter image):

1. Parses `config.json.example` and shellchecks itself if shellcheck is present.
2. Runs `docker compose config` against `.env.example`, then checks the rendered config: 8581 binds to `127.0.0.1` only, HAP publishes `51826:51826`, and the exporter's Dockerfile path is `home-bridge/exporter/Dockerfile`.
3. Starts only `record-server` under a throwaway project name, copies `../contracts/examples/valid-paired.json` into its volume, and checks `GET /bridge-record.json` returns 200, `Cache-Control: no-store` and a body that passes `validate-record`, and that `/` and other paths return 404. A trap removes the containers and volume.
