# Interlagos LED driver

A Raspberry Pi Pico W drives a WS2812 strip (31 pixels, GPIO 10) shaped like a race track. A SimHub plugin on the PC sends it
frames over UDP: your lap position, every car, flags, or sector times. **Read `docs/HANDOFF.md` first: it has the current state and what is left to do.**

## Layout

| Path | What |
|---|---|
| `firmware/` | Pico W firmware (Rust, embassy, `thumbv6m-none-eabi`). `src/telemetry.rs` is the **wire protocol, the single source of truth**; `tracker.rs` smoothing; `render.rs` what each mode draws; `main.rs` WiFi, UDP tasks, render loop. |
| `sender/` | Rust test sender: sends simulated frames in every mode without SimHub. It also compiles `telemetry.rs`, `tracker.rs`, `render.rs` for the PC, so **`cargo test` in `sender/` tests the firmware's protocol, smoothing and rendering**. |
| `bootloader/` | Bootloader (Rust, `embassy-boot-rp`): swaps in an update written by OTA, swaps back if the new image never confirms it works. Lives at the start of flash; `memory.x` must agree with `firmware/memory.x`. |
| `scripts/` | `first-flash.sh` (USB: bootloader + app), `ota.sh <ip>` (WiFi update), `build.sh`, `run.sh` (the firmware's cargo runner), `mkuf2.py`. |
| `simhub-plugin/` | SimHub plugin (C#, net48, WPF settings page). `Frame.cs` is the C# encoder of the protocol. |
| `docs/HANDOFF.md` | State, unverified items, to-do list, ideas. Keep it current. |

## Rules that are easy to break

- **Protocol changes touch three places together:** `firmware/src/telemetry.rs` (also its doc table and tests), `simhub-plugin/Frame.cs`, and the sender (`sender/src/main.rs`). Bump `PROTOCOL_VERSION` when the layout changes.
- **Car colours are mirrored** in `simhub-plugin/CarColours.cs` and in the Hideous-dashboard repo (`plugin/CarColour.cs`): same palette, same key rule, same hash.
- Keep `NUM_LEDS` / `MAX_BRIGHTNESS` in `firmware/src/render.rs`. 31 pixels is the real strip; each pixel is three LEDs.
- Secrets never go in source: `firmware/build.rs` reads `WIFI_NETWORK`, `WIFI_PASSWORD` and `OTA_TOKEN` (1 to 32 bytes) from the environment or the git-ignored `firmware/wifi.env` (see `wifi.env.example`). A fresh checkout needs that file.
- **Flash layout** (`firmware/memory.x` and `bootloader/memory.x`, keep identical): boot2 + bootloader (24 KB), state (4 KB) at 0x10006000, active slot (640 KB) at 0x10007000, spare slot (644 KB) at 0x100A7000. The application is linked at 0x10007000; never flash an ELF with `elf2uf2-rs` (its boot2 section would erase the bootloader). Use the scripts.
- The OTA wire format is in `firmware/src/ota_image.rs`, shared with `sender/src/bin/ota.rs`.
- Nothing here can run a game: values SimHub supplies are read by property name through reflection and each game fills different ones. Do not assume; use the plugin's "What this game provides" report.

## Commands

```
cd sender && cargo test                                   # protocol, smoothing, rendering (host)
cd sender && cargo run -- <pico-ip> --mode field          # modes: position field flags sectors revs
scripts/build.sh                                          # bootloader + app into build/ (needs rustup target thumbv6m-none-eabi, llvm-tools)
scripts/first-flash.sh                                    # USB, board in BOOTSEL: bootloader + app (also recovery)
scripts/ota.sh <pico-ip>                                  # WiFi update of the app
cd firmware && cargo run --release                        # app only: USB (BOOTSEL), or WiFi with OTA_HOST=<ip>
cd simhub-plugin && dotnet build -p:InstallToSimHub=true  # on the PC, needs SimHub installed (SimHubDir)
```

USB flashing: hold BOOTSEL while plugging the board in (it mounts as `RPI-RP2`).
There is no USB serial and no defmt output without a probe: the strip's colours are the status display (blue joining, yellow waiting for an IP, red join failed, dim red LED 0 = connected and idle).
