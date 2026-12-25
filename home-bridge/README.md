# home-bridge

Homebridge runs on the VPS. The board stays on the home Wi-Fi so Apple Home can discover that remote bridge. The Mac can fill in for the board during setup.

**Discovery.** Every 30 seconds the Rust exporter checks Homebridge’s files and writes a small JSON record when anything changes. The P4 fetches it from Caddy over HTTPS every minute and advertises the bridge on the home LAN using mDNS. The C6 supplies Wi-Fi.

**Control.** The iPhone or home hub connects directly to Homebridge on TCP 51826. Each device needs a compatible plugin that can reach it from the VPS. A device accessible only over local Bluetooth or LAN needs another solution. No device plugins are configured here.

```mermaid
flowchart LR
  subgraph Home LAN
    Phone[iPhone / Apple TV home hub]
    P4["ESP32-P4 board (ESP-IDF)<br/>announces the bridge"]
    C6["ESP32-C6<br/>factory esp_hosted, Wi-Fi"]
    P4 --- C6
  end
  P4 -. "mDNS: _hap._tcp at hostname.local -> VPS IP" .-> Phone
  Phone -- "HomeKit TCP 51826" --> HB
  subgraph VPS
    HB[Homebridge + plugins]
    EX[Record exporter]
    SRV["Existing Caddy"]
    HB -. storage .-> EX -- "bridge-record.json" --> SRV
  end
  P4 -- "HTTPS 443" --> SRV
  HB --> Clouds[Device APIs via plugins, added later]
```

The technique comes from [TheRealMaN/mdns-announcer-public](https://github.com/TheRealMaN/mdns-announcer-public). That repo has no license, so it is a reference only and no code is copied.

## Parts

| Folder | What it does |
|---|---|
| [`contracts/`](contracts/) | Defines the bridge record format and provides the shared Rust validator |
| [`exporter/`](exporter/) | Reads Homebridge storage and writes the record in Rust |
| [`vps/`](vps/) | Runs Homebridge and the exporter in Compose and includes a route for the existing Caddy service |
| [`announcer-mac/`](announcer-mac/) | Uses Rust and `dns-sd` to test discovery from a Mac |
| [`firmware/p4-announcer/`](firmware/p4-announcer/) | Runs the ESP-IDF announcer in C on the P4 using the C6 for Wi-Fi |

## Order of bring-up

1. Configure DNS, Caddy and firewall rules, then deploy [the VPS stack](vps/) with explicit approval.
2. Run [the Mac announcer](announcer-mac/) and test discovery and pairing in Apple Home.
3. Configure one compatible device plugin and test a real command before adding more.
4. With explicit approval, back up the P4, stop the Mac announcer and flash [the P4](firmware/p4-announcer/). Verify control with the Mac asleep.
5. Add a health check and backups.

## Known risks

- The HAP port on the VPS has to be reachable from home. Firewall it to the home's public IP. Remote control goes through the Apple TV home hub, which is at home.
- If the internet or a device cloud is down, Home control stops.
- The firmware's esp_hosted version must work with the factory C6 firmware. The C6's version is not known yet.
