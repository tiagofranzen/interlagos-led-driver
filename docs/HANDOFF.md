# Handoff: state and what is left

Last updated 2026-12-06. Read `CLAUDE.md` for layout and rules.

## What exists

- **Firmware** (`firmware/`): joins WiFi (retries, rejoins when the link drops), shows its connection status on the strip, receives
  protocol v2 frames on UDP 5005, renders on a fixed 10 ms clock. WiFi power mode: full speed while packets arrive, power save after 10 s of silence.
  Modes: position (white comet), field (one dot per car in its colour), flags, sector times. UDP 5006 still lights one LED (`echo 12 | nc -u -w1 <ip> 5006`).
- **Smoothing** (`tracker.rs`): dead reckoning from the known speed and track length, eased with a 50 ms time constant, wrap-safe, snaps on teleports, stops extrapolating after 250 ms.
- **Protocol** (`telemetry.rs`): fixed little-endian binary, 21 byte header plus a payload per mode, at most 256 bytes. Documented at the top of the file.
- **Test sender** (`sender/`): all four modes, plus the host tests.
- **OTA updates**: `bootloader/` + `firmware/src/ota.rs`. The app takes an image over TCP 5007 (secret `OTA_TOKEN`, CRC-32, checks the vector table before erasing anything), writes the spare slot, marks it, resets; the bootloader swaps (about 20 s). The new image must bring the network up (that is when it calls `mark_booted`); otherwise the next reset swaps the old image back. A watchdog (8 s, fed by a task) resets a hung image. Push with `scripts/ota.sh <ip>`.
- **SimHub plugin** (`simhub-plugin/`): config page (mode, Pico address), the four modes, an AC EVO all-car path (learns the track shape from your own laps), and a "What this game provides" diagnostics report.
- **Hideous-dashboard** (separate repo, `~/source/Hideous-dashboard`): the old LED sender was removed from its plugin; map dots now use a per-car colour (`col` in the opponent JSON, `CarColour.cs`) that matches the strip. **Uncommitted there** unless noted otherwise.

## Verified vs not

| | |
|---|---|
| Verified (on the Linux box) | `cd sender && cargo test`: 13 tests (protocol round-trips, smoothing with jittery samples across the lap wrap, rendering of every mode). Firmware builds without warnings. |
| **Not compiled** | `simhub-plugin/` (no C# compiler or SimHub DLLs on the Linux box) and the Hideous plugin change (`CarColour.cs`, edits in `HideousDashPlugin.cs`, `EvoAndWeather.cs`). Build on the PC and fix what the compiler finds. |
| **Hardware status** | Verified on 2026-12-06: bootloader + app boot over USB, board joins WiFi (SSID Motorhead, 192.168.178.198), UDP position frames from `sender` move the comet, **OTA works end to end** (`scripts/ota.sh`, swap, back on the network). Not run on hardware yet: modes field/flags/sectors, the SimHub plugin (uncompiled C#), adaptive power mode timing, rollback of a bad image. **USB gotcha:** a UF2 with a gap between pieces (bootloader, state, app) lost the blocks after the gap, so the board booted into erased flash (white strip = unconnected data line, boot loop); `first-flash.sh` therefore writes one contiguous image. The bootloader shows red, green, blue (0.4 s each) before the app starts; the app shows magenta while the WiFi chip starts. |
| **Unknown** | The Pico's IP. `192.168.178.198` is a guess (a Raspberry Pi MAC with no hostname; it did not answer on UDP 5006 when tried). |
| **Unknown per game** | Which of AC, AC EVO, iRacing, AC Rally fill opponents' `TrackPositionPercent`, sector times, lap validity, flags. SimHub's docs do not say. See the plugin README and run the report in each game. |

## To do (in this order)

1. **PC: build.** `cd simhub-plugin && dotnet build -p:InstallToSimHub=true`. Rebuild Hideous Dash too. Fix compile errors.
2. **PC: firmware credentials.** Create `firmware/wifi.env` (copy `wifi.env.example`; it is git-ignored). Needs the Rust target: `rustup target add thumbv6m-none-eabi`.
3. **Flash**: board in BOOTSEL, `scripts/first-flash.sh` (needs `rustup target add thumbv6m-none-eabi`, `rustup component add llvm-tools`, python3). Watch the strip: blue, yellow, then dim red LED 0 means it is on the network. Later updates: `scripts/ota.sh <ip>`.
4. **Find the IP** (router's device list, or `nmap -sn 192.168.178.0/24`), confirm with `echo 3 | nc -u -w1 <ip> 5006` (LED 3 lights and a reply comes back). Give the Pico a fixed address in the router and put it on the plugin page.
5. **Test without a game:** `cd sender && cargo run -- <ip> --mode position` (then `field`, `flags`, `sectors`, `revs`). Check motion is smooth; tune `TAU_S` in `tracker.rs`, `TAIL_PIXELS` in `render.rs`.
6. **Each game** (AC, AC EVO, iRacing, AC Rally): open the plugin page, copy "What this game provides", and fix what is missing. In AC EVO drive one full lap per track before All cars works.
7. Commit in both repos (this one and Hideous-dashboard).

## Known limits and decisions

- No per-sector yellow flags in AC / AC EVO / iRacing (SimHub has none; only ACC's raw block has `globalYellow1..3`): a yellow flag covers every sector.
- SimHub has no "overall best sector" property: purple is computed as the best of your own sector and every opponent's `BestSectorN`.
- Sector boundaries are learned from where `CurrentSectorIndex` changes (saved per track); the first lap on a track has none, the strip falls back to equal thirds.
- AC EVO numeric values of `Graphics.flag` / `global_flag` are not documented: they are only logged, not mapped. Safety car / VSC detection relies on words in `Flag_Name` (logged once per value) and needs tuning from real data.
- SimHub delivers at most about 60 updates per second, so the plugin sends at 60 Hz and the Pico does the rest (render 100 Hz).
- 31 pixels is the real count (`render.rs`); each pixel is a group of three LEDs.

## Ideas (not built)

More modes, with the SimHub names to start from (availability per game unverified): rev lights / shift (`CarSettings_RPMShiftLight1`, `Rpms`), pit limiter and pit lane speed,
gap to the car ahead / behind (`RelativeGapToPlayer`), live delta to best (`PersistantTrackerPlugin.SessionBestLiveDeltaSeconds`), low fuel (`Fuel`, `RemainingLaps`),
damage, race start lights, safety car with positions.
OTA follow-ups: signed images (`embassy-boot` supports ed25519; today only the shared token and a CRC protect the upload), an LED pattern during the swap (the bootloader cannot drive the strip), `defmt` logs over WiFi.
