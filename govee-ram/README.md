# Govee H6076 Bluetooth monitor

The ESP32-P4 runs a Rust service that reads lamp power through the factory ESP32-C6 over SDIO. The lamp list is compiled in. No network credentials, laptop service, Matter stack or cloud service are required. This is the Bluetooth layer. It does not yet expose accessories in Apple Home.

## Connection management

[The Rust application](main/app.rs) keeps one [protocol session](vendor/govee-h6076-core/src/session.rs) per lamp and resets it on reconnect. [The ESP-IDF adapter](main/main.c) routes notifications and discovery results through separate queues per connection. Scanning ignores unknown lamps and rejects ambiguous suffixes. Setup runs serially, and healthy sessions can stay connected during other reads.

The P4 allows four connections. The factory C6 on the test board returned HCI connection limit exceeded (0x09) after three. When that happens, the service remembers the limit and releases a lamp it has already read to make room for the next one. It rotates which lamp gives up its slot. Each round reports two separate counts. For example, `read 4/4, active 3` means all four lamps responded during the round and three links remain open.

The service waits two seconds between rounds, scans again for missing lamps and retries failed connection setup once. An unreachable lamp can delay a round while operations time out. A lamp held by another Bluetooth client may be unavailable. Close the Govee app during testing.

## Build and test in RAM

Use stable Rust (edition 2024) with Cargo and ESP-IDF v5.5.7 with the ESP32-P4 toolchain and its pinned esptool 4.x environment. Source the IDF export script so ESP_IDF_VERSION is `5.5`, which selects the Wi-Fi Remote component's matching Kconfig. Run these commands in this directory.

1. Copy `main/targets.h.example` to `main/targets.h` on first setup. Supply one to four unique four-character suffixes from the Bluetooth names. Keep the local header out of Git.
2. Use a fresh sdkconfig when switching from the earlier one-connection build. Preserve any local overrides first.
3. Plug the P4 v3.1 into its USB-to-UART port and substitute the serial device below.

```sh
rustup target add riscv32imafc-unknown-none-elf
idf.py set-target esp32p4
idf.py build
python test/run_ram.py --check-only
python test/run_ram.py /dev/cu.YOUR_PORT
```

The runner checks the RAM image addresses and chip revision, loads through the ROM serial interface, then resets to the installed firmware. The default test reads power over four rounds. If all lamps are simultaneously connected after round two, it releases one link to exercise reconnection. The final DONE count covers the last round. Check earlier round logs for intermittent failures.

The optional `CHECK_SAME_POWER` definition enables the existing RAM-only command test. On each newly negotiated session it sends the previously read power state, checks the reply and reads again. Leave it disabled for read-only tests. A concurrent control change could be overwritten in command mode.

## Continuous build for wall power

This separate profile starts the read-only loop at boot and requires no serial input. It restarts the P4 after a fatal host failure or unresolved teardown. On a pending OTA boot, a successful first radio scan confirms the firmware even if no lamps are nearby.

```sh
idf.py -B build-wall -D SDKCONFIG="$PWD/build-wall/sdkconfig" \
  -D "SDKCONFIG_DEFAULTS=sdkconfig.defaults;sdkconfig.wall" build
python test/check_wall.py
```

The output is `build-wall/govee_ram.bin`. The directory distinguishes it from the temporary RAM image. Run `python test/check_wall.py --backup /path/to/factory.bin` to compare the proposed layout with a local 16 MiB dump offline. Keep dumps and generated images private.

**Build only.** The saved factory layout has a single application. The [proposed partition table](partitions.wall.csv) keeps the factory image at its original offset, reduces its allocation from 9 MiB to 5 MiB, and uses the blank 4 MiB for two application slots. It preserves the factory filesystem and reserves separate settings space. Existing flash is unchanged by these builds.

Do not use generic IDF flash instructions. They would normally select the factory application, so the project blocks the default flash targets and clears their image lists. A separately authorized installation still needs a current verified backup, a compatible rollback bootloader, the reviewed table, application placement in an OTA slot and explicit boot selection. Empty OTA metadata selects the factory app. Cold boot, recovery and rollback must be tested on hardware before relying on wall power.

## Offline checks

```sh
cargo fmt --all --check
cargo test --workspace --locked --offline
cargo build --release --locked --offline --target riscv32imafc-unknown-none-elf
```

CI builds both RAM modes and the continuous profile using synthetic lamp IDs. With `IDF_PATH` set and the `govee_h6076` Python package installed, `python test/check_frames.py` exercises the Rust session and [board adapter](main/codec.rs) through the handshake, power query and power command. The [host fixture](test/fake_esp_crypto.c) implements the ESP-IDF calls with deterministic random bytes and software AES from mbedTLS. Only the host test links this fixture. Use the original Python SDK for an independent reference.

## ESP-IDF crypto bindings

The P4 calls ESP-IDF hardware AES and `esp_fill_random` directly from Rust. [The generated bindings](main/esp_crypto.rs) are checked in so Cargo and CI can build the Rust archive offline. Both firmware profiles require hardware AES. The C build checks the SDK's AES context size and alignment against the layout used by Rust.

When updating ESP-IDF, activate the P4 toolchain, install libclang and regenerate the bindings from the SDK headers. Review the generated diff and the layout check in `main/main.c`, then rerun the host check and both firmware profiles.

```sh
cargo install bindgen-cli --version 0.73.2 --locked
tools/generate-crypto-bindings.sh
git diff -- main/esp_crypto.rs
```

## Updating the protocol core

[The vendored crate](vendor/govee-h6076-core) is an unmodified MIT-licensed snapshot of `govee-h6076-core` version 0.2.0 from the SDK's `rust/core` directory. It owns handshake sequencing and timeouts, session keys, framing, cipher orchestration and acknowledgement matching. ESP-IDF supplies AES and random bytes. Cargo builds from this tree offline without access to the SDK repository.

To sync a reviewed SDK revision, set `SDK` to its checkout and `REV` to its commit. From this directory, export only the approved crate files. CI compares the snapshot's Git tree ID against [the source tree ID](vendor/core.tree).

```sh
git -C "$SDK" archive "$REV:rust/core" Cargo.toml LICENSE src tests | tar -x -C vendor/govee-h6076-core
git -C "$SDK" rev-parse "$REV:rust/core" > vendor/core.tree
git add vendor
test "$(git rev-parse "$(git write-tree):govee-ram/vendor/govee-h6076-core")" = "$(cat vendor/core.tree)"
```

For a new crate version, update the version in `Cargo.toml` and this section, then run `cargo generate-lockfile --offline`. Repeat the offline checks and firmware builds before committing.
