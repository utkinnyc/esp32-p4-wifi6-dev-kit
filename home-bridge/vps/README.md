# vps

Homebridge on a VPS, plus a sidecar that exports the bridge record and a read-only server for it.

| Service | Image | Port |
|---|---|---|
| `homebridge` | `homebridge/homebridge:2026-12-22` | 51826/tcp (HAP, public), 8581 (UI, `127.0.0.1` only) |
| `record-exporter` | `python:3.13.18-slim` | none; writes `/records/bridge-record.json` every 30 s |
| `record-server` | `nginx:1.30.9-alpine` | 8090/tcp, serves only `GET /bridge-record.json` |

Bridge networking, not host mode: mDNS does nothing on a VPS. The home LAN announcer does the advertising.

## Deploy (run these yourself, after go-ahead)

Needs Docker Engine with Compose v2 on the VPS.

```sh
git clone <this repo> && cd <repo>/home-bridge/vps
cp .env.example .env        # set RECORD_HOSTNAME and the VPS's public IPv4 in RECORD_ADDRESSES
docker compose up -d
docker compose logs -f homebridge
curl -s http://127.0.0.1:8090/bridge-record.json
```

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

`bash ci.sh` runs `docker compose config` against `.env.example`, parses `config.json.example`, and shellchecks itself if shellcheck is present.
