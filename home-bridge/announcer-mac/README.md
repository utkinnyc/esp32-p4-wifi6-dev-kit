# announcer-mac

Announces the remote Homebridge on the home LAN from a Mac, using the built-in `dns-sd`. Use it to test the VPS setup end to end before flashing the P4.

It fetches the bridge record (see [`../contracts`](../contracts)), validates it with the `bridge-record` crate, and runs:

```
dns-sd -P "<instance_name>" _hap._tcp local <port> "<hostname>.local" "<first address>" <txt key=value...>
```

TXT pairs are sorted by key. It then polls the record, restarts `dns-sd` only when the record changes, keeps the last good record when a fetch or validation fails, and restarts `dns-sd` if it dies.

Needs `curl` (for URLs) and `dns-sd`, both built into macOS.

## Install

```
cargo install --path home-bridge/announcer-mac --locked
```

This puts `announcer-mac` in `~/.cargo/bin`. On this Mac, cargo is at `/opt/homebrew/opt/rustup/bin`.

## Usage

```
announcer-mac SOURCE [--once] [--dry-run] [--interval SECONDS]
```

- `SOURCE`: the Caddy HTTPS URL for deployment. Local files and HTTP are also accepted for testing.
- `--interval SECONDS`: poll period, default 60.
- `--once`: fetch once, announce, and stay running until stopped. No polling.
- `--dry-run`: print the `dns-sd` argv, one argument per line, then exit. Never starts `dns-sd`.

```
announcer-mac https://homebridge.example.com/bridge-record.json --dry-run
announcer-mac https://homebridge.example.com/bridge-record.json
```

`dns-sd -P` takes one IP. If the record lists several addresses, the first is used and a warning is logged.

Exit codes: 0 ok, 1 no valid record (with `--once` or `--dry-run`) or `dns-sd` missing or failed to start, 2 usage error. Stopped by a signal, it dies from that signal (a shell shows 130 for INT, 143 for TERM).

## Stopping, and why dns-sd does not outlive it

The announcer has no signal handlers. It keeps `dns-sd` in its own process group, so signals sent to the group reach both:

- **launchd** kills the job's whole process group when it stops the job (`AbandonProcessGroup` is false, set explicitly in the template).
- **Ctrl-C** in a terminal sends INT to the foreground process group.
- Every other way the announcer exits (errors, `--once` finishing) kills `dns-sd` first.

A bare `kill <pid>` of only the announcer **orphans `dns-sd`**, which keeps advertising. Signal the group instead: `kill -TERM -- -<pgid>` (usually the announcer's pid; check with `ps -o pgid= -p <pid>`), or use `launchctl bootout`.

## Run at login (LaunchAgent)

```
cp home-bridge/announcer-mac/com.example.homebridge-announcer.plist.example \
   ~/Library/LaunchAgents/com.example.homebridge-announcer.plist
# edit YOUR_USER and homebridge.example.com
launchctl bootstrap gui/$(id -u) ~/Library/LaunchAgents/com.example.homebridge-announcer.plist
launchctl print gui/$(id -u)/com.example.homebridge-announcer | head   # check it is running
tail -f ~/Library/Logs/homebridge-announcer.log
```

Unload:

```
launchctl bootout gui/$(id -u)/com.example.homebridge-announcer
```

**The Mac must stay awake.** When it sleeps, the announcement stops and Apple Home loses the bridge. That is why the P4 firmware exists.

## Tests

```
bash home-bridge/announcer-mac/ci.sh
```

Runs `cargo fmt --check`, clippy, `cargo test` and shellcheck. The integration tests (`tests/announcer.rs`) run the real binary with a fake `dns-sd` (`tests/fake-bin/dns-sd`, which records its argv) first on `PATH`, so they never advertise on the LAN and run on Linux CI.
