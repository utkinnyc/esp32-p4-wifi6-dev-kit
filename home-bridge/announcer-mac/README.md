# announcer-mac

Announces the remote Homebridge on the home LAN from a Mac, using the built-in `dns-sd`. Use it to test the VPS setup end to end before the P4 firmware exists.

It fetches the bridge record (see [`../contracts`](../contracts)), validates it with `../contracts/validate_record.py`, and runs:

```
dns-sd -P "<instance_name>" _hap._tcp local <port> "<hostname>.local" "<first address>" <txt key=value...>
```

Then it polls the record, restarts `dns-sd` only when the record changes, keeps the last good record when a fetch or validation fails, restarts `dns-sd` if it dies, and stops `dns-sd` when the script exits.

Needs `bash` (macOS `/bin/bash` 3.2 is fine), `curl` and `python3`. JSON is read with `python3`, not `jq`, because the validator already needs `python3`.

## Usage

```
./announce.sh SOURCE [--once] [--dry-run] [--interval SECONDS]
```

- `SOURCE`: an `http://` or `https://` URL, or a local file path.
- `--interval SECONDS`: poll period, default 60.
- `--once`: fetch once, announce, and stay running until stopped. No polling.
- `--dry-run`: print the `dns-sd` argv, one argument per line, then exit. Never starts `dns-sd`.

```
./announce.sh http://VPS_HOST:8090/bridge-record.json --dry-run
./announce.sh http://VPS_HOST:8090/bridge-record.json
```

`dns-sd -P` takes one IP. If the record lists several addresses, the first is used and a warning is logged.

Exit codes: 0 ok, 1 no valid record (with `--once` or `--dry-run`) or `dns-sd` missing, 2 usage error, 130/143 stopped by INT/TERM.

## Run at login (LaunchAgent)

```
cp com.example.homebridge-announcer.plist.example ~/Library/LaunchAgents/com.example.homebridge-announcer.plist
# edit the script path, VPS_HOST and YOUR_USER; add python3's directory to PATH if it lives elsewhere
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
bash ci.sh
```

Runs shellcheck and `tests/run.sh`. The tests put a fake `dns-sd` (`tests/fake-bin/dns-sd`, which records its argv) first on `PATH`, so they never advertise on the LAN and run on Linux CI.
