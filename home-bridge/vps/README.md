# Homebridge on the VPS

Docker Compose runs two services. Homebridge stores its configuration and pairing keys in `homebridge-data/`. The Rust exporter reads that directory read-only every 30 seconds and atomically replaces `/srv/home-bridge/records/bridge-record.json` when the record changes. The existing host Caddy service reads only the exported directory.

| Connection | Access |
|---|---|
| HTTPS 443 on the existing Caddy listener | Home IP only for the record site. Other sites keep their current rules. |
| HomeKit TCP 51826 | Direct to Homebridge from home, restricted by the VPS firewall |
| Homebridge UI TCP 8581 | VPS loopback only, accessed over SSH |

## Before starting containers

Deploy only after explicit approval. Use the existing Caddy host and a checkout of the whole repository. Run Compose from `home-bridge/vps/`.

1. Point a dedicated DNS-only A record such as `homebridge.example.com` at the VPS IPv4 address where Caddy listens. Leave Cloudflare proxying off for this name. The route matches the immediate peer IP and ignores forwarded headers.
2. **Restrict TCP 51826 before starting Homebridge.** Allow the home's public IPv4 and deny other sources on all VPS addresses, including IPv6. Use a provider firewall or Docker-aware filtering. Docker publishes on all interfaces and can bypass ordinary ufw rules. Keep the existing HTTPS listener available to other sites. See [Docker packet filtering](https://docs.docker.com/engine/network/packet-filtering-firewalls/).
3. Copy `.env.example` to `.env`. Set `RECORD_ADDRESSES` to the VPS IPv4 reachable from home. `RECORD_HOSTNAME` is a single LAN label such as `homebridge-vps`, independent of the HTTPS hostname. Keep the real addresses out of Git.
4. Create `/srv/home-bridge/records` on the host, owned by root with group `caddy` and mode `0750` (adapt the group to the service account). Allow Caddy to traverse parent directories. The exporter writes files with mode `0644`. If changing `RECORD_DIR`, change the Caddy import below too. Keep this directory separate from Homebridge storage and free of symlinks.

## Existing Caddy service

Copy [bridge-record.caddy](bridge-record.caddy) to `/etc/caddy/bridge-record.caddy` outside any glob of complete sites. Add this dedicated site alongside the current sites in the host Caddyfile, preserving the global settings and listener bindings. Replace the example hostname and home public IP. The [import arguments](https://caddyserver.com/docs/caddyfile/directives/import) require Caddy 2.7 or newer.

```caddyfile
homebridge.example.com {
    import /etc/caddy/bridge-record.caddy 203.0.113.50 /srv/home-bridge/records
}
```

Validate the complete host configuration before reloading Caddy. Only an allowed GET for the record returns JSON, with `Cache-Control: no-store`. Other requests return 404. A 404 also occurs until the first successful export. If the home IP changes, update both the Caddy import and the port 51826 allowlist.

## Start and verify

```sh
docker compose config --quiet
docker compose up -d --build
docker compose logs -f homebridge record-exporter
```

The first build compiles the Rust exporter. Homebridge must have a fixed `bridge.port` of 51826. Check the generated `homebridge-data/config.json` using the UI and restart Homebridge after a port change. [config.json.example](config.json.example) shows the structure only. Never use its sample PIN or username. Plugins that start separate bridges or external accessories may need additional ports and discovery records.

From the Mac **on the home network**, substitute your hostname and check the record and planned advertisement.

```sh
url=https://homebridge.example.com/bridge-record.json
curl -fsS -D - "$url"
announcer-mac "$url" --dry-run
```

Expect HTTP 200, JSON and a `_hap._tcp` registration for the VPS address on 51826. Check that an unrelated path and a request from a different network return 404. Follow [the Mac test](../announcer-mac/) before switching to the P4.

## UI and recovery

Forward the UI over SSH from the Mac and open <http://localhost:8581>.

```sh
ssh -N -L 8581:127.0.0.1:8581 user@203.0.113.10
```

Back up the UI configuration, plugins and `persist/` pairing keys using the UI backup page. Store the backup securely off the VPS. The exported record can be regenerated. To undo this deployment, stop the Compose project, remove only its Caddy site and validate before reloading. Remove the dedicated DNS record and port allowance. Preserve `homebridge-data/` to avoid losing pairings.

## Local checks

Run `bash ci.sh` with Compose, Python 3, ShellCheck, Cargo, curl and Caddy on PATH. GitHub Actions downloads a checksum-verified Caddy binary. The test renders Compose and runs Caddy on loopback port 18443 with an isolated CA. It checks the actual exporter, HTTPS route, validator and Mac dry run for paired and unpaired fixtures. It tests forbidden requests without contacting the VPS or changing the system trust store.
