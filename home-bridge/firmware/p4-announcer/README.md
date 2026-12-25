# p4-announcer

ESP-IDF firmware for the Waveshare ESP32-P4-WIFI6-DEV-KIT (ESP32-P4 rev v3.x, 16 MB flash). It joins Wi-Fi through the on-board ESP32-C6, which keeps its factory esp_hosted firmware and is never modified. Every 60 s it fetches the bridge record from `RECORD_URL`, validates it against the v1 contract (`../../contracts/`), and announces it on the LAN over mDNS:

- `<hostname>.local` resolving to the record's `addresses` (a delegated hostname)
- `_hap._tcp` service `<instance_name>` on that host, at `port`, with the record's TXT

When the record changes, the old announcement is removed and the new one added. If a fetch or validation fails, the last good record stays announced. The board answers as `p4-announcer.local` itself. Wi-Fi reconnects on its own after a drop.

At boot it logs the esp_hosted version of the P4 host stack and the version the C6 reports. A `Version mismatch` warning from the transport means the factory C6 firmware is older or newer than the host stack. See "Open risks" below.

## Versions

| What | Pinned | Checked |
|---|---|---|
| ESP-IDF | v5.5.7 (Docker `espressif/idf:v5.5.7`) | Docker Hub API: tag exists for amd64 and arm64 |
| `espressif/esp_wifi_remote` | 1.6.5 | components.espressif.com |
| `espressif/esp_hosted` | 2.13.1 (latest 2.x; Waveshare's examples use `>=2.12,<3.0`) | components.espressif.com |
| `espressif/mdns` | 1.16.1 | components.espressif.com; `mdns.h` signatures checked |

Transitive components (for example `wifi_remote_over_eppp`) are not pinned. `ci.sh` prints the resolved `dependencies.lock`.

## SDIO and C6 reset pins

| Signal | P4 GPIO | ESP32-C6 pin |
|---|---|---|
| SDIO CMD | 19 | SDIO_CMD (23) |
| SDIO CLK | 18 | SDIO_CLK (24) |
| SDIO D0 | 14 | SDIO_DATA0 (25) |
| SDIO D1 | 15 | SDIO_DATA1 (26) |
| SDIO D2 | 16 | SDIO_DATA2 (27) |
| SDIO D3 | 17 | SDIO_DATA3 (28) |
| C6 reset | 54 | CHIP_PU, through R78 (0 Ω) |

Sources:

1. Waveshare's board profile [`waveshare_boards` v0.4.1, `boards/esp32_p4_nano/sdkconfig.defaults.board`](https://github.com/waveshareteam/waveshare_boards/blob/v0.4.1/boards/esp32_p4_nano/sdkconfig.defaults.board) sets exactly these `CONFIG_ESP_HOSTED_*` values. Its `board_info.yaml` is described as "ESP32-P4-NANO / ESP32-P4-Module-DEV-KIT / ESP32-P4-WIFI6-DEV-KIT".
2. [docs.waveshare.com/ESP32-P4-WIFI6-DEV-KIT/ESP-IDF](https://docs.waveshare.com/ESP32-P4-WIFI6-DEV-KIT/ESP-IDF) points to [waveshareteam/ESP32-P4-Platform](https://github.com/waveshareteam/ESP32-P4-Platform). Its `docs/ESP32P4_REVISION_CONFIG.md` maps the ESP32-P4-WIFI6-DEV-KIT to the `esp32_p4_nano` board profile.
3. The board schematic, [ESP32-P4-WIFI6-DEV-KIT.pdf](https://files.waveshare.com/wiki/ESP32-P4-WIFI6-DEV-KIT/ESP32-P4-WIFI6-DEV-KIT.pdf), wires the nets as in the table.

These are also the esp_hosted defaults for the ESP32-P4-Function-EV-Board. GPIO54 is also on the 40-pin header (labelled 54). Leave it unconnected, because it resets the C6.

## Configure

Secrets live only in `sdkconfig`, which is gitignored. `sdkconfig.defaults` holds no secrets.

```bash
idf.py set-target esp32p4
idf.py menuconfig      # P4 announcer -> Wi-Fi SSID, Wi-Fi password, Bridge record HTTPS URL
idf.py build
```

Use the direct Caddy URL, for example `https://homebridge.example.com/bridge-record.json`. The P4 requires HTTPS and a matching hostname, rejects redirects and uses the ESP-IDF root certificate bundle. For an existing sdkconfig, enable `CONFIG_MBEDTLS_HAVE_TIME_DATE` in menuconfig to check certificate validity dates.

After Wi-Fi connects, the P4 waits for the first time sync from `pool.ntp.org`. If the log repeats the time warning, check DNS and outbound UDP 123. The first announcement waits until the clock is set and a valid record arrives. Later failed fetches leave the current announcement active until reboot.

## Check

```bash
bash ci.sh             # needs Docker: ESP-IDF build + host test of record.c against the contract examples
```

## Back up and flash (only with explicit go-ahead)

These steps are for later. Run them yourself, with ESP-IDF v5.5.7's environment (or `esptool`) on the Mac. Use the USB-C port labelled **USB TO UART** (CH343). Keep the baud at 115200, because the CH343 link showed noise errors at higher speeds.

```bash
ls /dev/cu.*                                   # find the CH343 port
PORT=/dev/cu.XXXX                              # the CH343 port from the list above

# 1. Back up the whole 16 MB P4 flash (takes about 25 minutes at 115200), then verify the copy.
esptool.py --chip esp32p4 --port "$PORT" --baud 115200 read_flash 0 0x1000000 p4-backup.bin
esptool.py --chip esp32p4 --port "$PORT" --baud 115200 verify_flash 0 p4-backup.bin
shasum -a 256 p4-backup.bin                    # keep the file and its hash off the repo

# 2. Flash and watch the log.
idf.py -p "$PORT" -b 115200 flash monitor

# To restore the original firmware:
esptool.py --chip esp32p4 --port "$PORT" --baud 115200 write_flash 0 p4-backup.bin
```

Only the P4's flash is written. The C6 is never flashed.

## Open risks

- **Factory C6 firmware compatibility.** The host stack is esp_hosted 2.13.1. The factory C6 version is unknown until the first boot log. A major or minor mismatch may cause RPC timeouts. The fix would be a different host version, not touching the C6.
- **Firmware build is verified only in CI.** It has not run on hardware yet.
- `record.c` and the Rust validator share the same example records. It can't tell `51826.0` from `51826`.
