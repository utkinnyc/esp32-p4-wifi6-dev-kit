# home-bridge

Control every smart device from Apple Home with nothing running on the Mac. Homebridge runs on a VPS. The ESP32-P4 board stays on at home and announces the bridge on the local network, because Apple Home finds bridges through mDNS and mDNS does not cross the internet.

```mermaid
flowchart LR
  subgraph Home LAN
    Phone[iPhone / Apple TV home hub]
    P4["ESP32-P4 board (ESP-IDF)<br/>announces the bridge"]
    C6["ESP32-C6<br/>factory esp_hosted, Wi-Fi"]
    P4 --- C6
  end
  P4 -. "mDNS: _hap._tcp at hostname.local -> VPS IP" .-> Phone
  Phone -- "HomeKit (HAP over TCP)" --> HB
  subgraph VPS
    HB[Homebridge + plugins]
    EX[Record exporter]
    SRV["Record server :8090"]
    HB -. storage .-> EX --> SRV
  end
  P4 -- "GET /bridge-record.json" --> SRV
  HB --> Clouds[Device clouds: Govee, Tuya/Gosund, Roborock]
```

The technique comes from [TheRealMaN/mdns-announcer-public](https://github.com/TheRealMaN/mdns-announcer-public). That repo has no license, so it is a reference only and no code is copied.

## Parts

| Folder | What it does |
|---|---|
| [`contracts/`](contracts/) | Defines the bridge record format and provides the shared Rust validator |
| [`exporter/`](exporter/) | Reads Homebridge storage and writes the record in Rust |
| [`vps/`](vps/) | Runs Homebridge, the exporter and the record server with Docker Compose |
| [`announcer-mac/`](announcer-mac/) | Uses Rust and `dns-sd` to test discovery from a Mac |
| [`firmware/p4-announcer/`](firmware/p4-announcer/) | Runs the ESP-IDF announcer in C on the P4 using the C6 for Wi-Fi |

## Order of bring-up

1. Deploy `vps/` (needs explicit go-ahead).
2. Run `announcer-mac/` on the Mac, pair in Apple Home and toggle a device.
3. Add device plugins, one PR per brand.
4. Back up the P4's flash, then flash `firmware/p4-announcer/` (needs explicit go-ahead).
5. Add a health check and backups.

## Known risks

- The HAP port on the VPS has to be reachable from home. Firewall it to the home's public IP. Remote control goes through the Apple TV home hub, which is at home.
- If the internet or a device cloud is down, Home control stops.
- The firmware's esp_hosted version must work with the factory C6 firmware. The C6's version is not known yet.
