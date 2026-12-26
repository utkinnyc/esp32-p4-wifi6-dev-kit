# H6076 Bluetooth test in P4 RAM

A temporary test of the direct link from the ESP32-P4 to Govee H6076 lamps through the on-board C6. The Mac supplies the image over USB and displays logs. The board scans, connects, negotiates the lamp session and reads power. No Wi-Fi credentials, VPS or Homebridge are involved. This test does not implement Apple Home pairing.

## Run on the Waveshare P4 v3.1

Use ESP-IDF v5.5.7 with the ESP32-P4 tools and its pinned esptool 4.x Python environment. Plug into the USB-to-UART port. Close the Govee app so the lamps can accept Bluetooth connections.

1. Copy `main/targets.h.example` to `main/targets.h` and replace the example suffixes with the last four characters of each configured lamp name. The test ignores unknown names and skips ambiguous suffixes. The local header stays out of Git.
2. For a command test, enable `CHECK_SAME_POWER` in that header. This sends each lamp the same power state it just reported, then verifies the acknowledgement and a new readback. Avoid controlling the lamps elsewhere during this test.
3. From this directory with the IDF environment active, run the commands below. Substitute the UART device path.

```sh
idf.py set-target esp32p4
idf.py build
python test/run_ram.py /dev/cu.YOUR_PORT
```

Use only the RAM runner. Ignore the flash commands printed by the generic IDF build. The runner checks the RAM build setting, image addresses and chip revision, loads through the ROM serial interface and resets the board when finished. No P4 NVS storage or C6 firmware update is requested. The program runs once and disappears on reset.

The final count includes only lamps that completed all enabled checks. If the test reports zero, verify the C6 firmware supports Bluetooth over ESP-Hosted, check the role list and retry with other Bluetooth clients disconnected.

## Offline checks

Run `python test/run_ram.py --check-only` after building to validate the image addresses without opening a serial port. GitHub Actions builds both the query-only and same-power versions with synthetic lamp IDs and checks both images. The private lamp list and reference package stay local.

With `IDF_PATH` set and a Python environment containing the existing private `govee_h6076` package, run `python test/check_frames.py`. It compiles the C packet code against ESP-IDF's Mbed TLS sources and compares emitted and received frames to the reference implementation.

## Hardware result

Two complete runs on the connected P4 v3.1 found all four configured H6076 lamps. Each lamp reported on, acknowledged a same-state power command and reported on again. The test did not change brightness or color. One early connection dropped before a command. The runner now retries connection establishment once in the firmware.

The factory C6 advertised BLE HCI over SDIO. Its version was unavailable (logged as 0.0.0) and explicit version and Bluetooth initialization RPCs timed out. The controller was already running, so the working path starts NimBLE directly after connecting the SDIO transport. This result covers BLE only. Concurrent Wi-Fi, Apple Home commissioning and persistence are separate tests.
