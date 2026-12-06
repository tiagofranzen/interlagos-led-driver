# Interlagos LED — SimHub plugin

Sends one UDP frame per SimHub update (about 60 per second) to the Pico W that drives the LED strip.
The frame layout is defined in `../firmware/src/telemetry.rs` (version 3); `Frame.cs` is its C# encoder. Change both together.

**Not compiled yet.** It was written without a C# compiler or the SimHub DLLs. Build it on the PC and fix whatever the compiler finds.

## Build and install

```
dotnet build -p:SimHubDir="C:\Program Files (x86)\SimHub\"            # build only
dotnet build -p:InstallToSimHub=true                                   # build and copy InterlagosLed.dll into SimHub
```

Restart SimHub, enable "Interlagos LED" in Settings > Plugins, then open "Interlagos LED" in the left menu.

## Settings page

- **Mode**: Position, All cars, Flags, Sector times, Rev lights. Takes effect at once.
- **Pico address / port**: default `192.168.178.198:5005`. Give the Pico a fixed address in the router.
- **What this game provides**: which values the current game really delivers (see below).

Settings are saved by SimHub (`PluginsData\Common`, name `InterlagosLedPlugin`). Learned data goes to `<SimHub>\PluginsData\InterlagosLed\` (`tracks\` sector boundaries, `maps\` AC EVO track shapes).

## Modes and what they need

| Mode | Reads from SimHub | Notes |
|---|---|---|
| Position | `TrackPositionPercent`, `SpeedKmh`, `CurrentLap`, `TrackLength`, `IsInPitLane`/`IsInPit` | Header only. `TrackLength` (metres) lets the Pico compute speed as lap fraction per second. |
| All cars | `Opponents[]`: `TrackPositionPercent`, `IsPlayer`, `IsCarInPit`/`IsCarInPitLane`, `CarNumber`, `Name`, `CarClass`, `CarClassColor` | Colours: `CarColours.cs` (mirrored in Hideous-dashboard). Cars in the pits are left out; at most 32 cars (nearest to you). |
| All cars, AC EVO | Shared memory `Graphics.car_coordinates`, `active_cars` (and `car_ids`, `focused_car_id_*`, `player_car_id_*` when present) | SimHub lists only the player in EVO. The track shape is learned from your own laps (1000 bins, saved per track), so **one full lap on each track is needed first**. |
| Flags | `Flag_Red/Black/Yellow/Blue/Checkered/White/Green`, `Flag_Name` | Priority red, black, safety car, VSC, yellow, blue, checkered, white, green. Safety car / VSC come from words in `Flag_Name` (logged once per value). Per-sector yellow only if the game's raw block has `globalYellow1..3` (ACC); otherwise yellow covers all sectors. |
| Rev lights | `CarSettings_CurrentDisplayedRPMPercent` (0-100, SimHub's rev bar), else `Rpms` / `MaxRpm` | Your comet in rev-light colours: head shows the current level (green, yellow, red), the tail grows from 2 to 12 pixels and runs back to green. |
| Sector times | `CurrentSectorIndex`, `Sector1..3Time`, `Sector1..3LastLapTime`, `Sector1..3BestTime`, `LastLapTime`, `BestLapTime`, `SessionFastestLapTime`, `IsLapValid`/`LapInvalidated`, opponents' `BestSector1..3`, `BestLapTime` | Purple = best of everyone, green = personal best, yellow = slower, red = invalid lap. Previous lap's colours stay lit while sector 1 is driven. |

Sector boundaries (where sector 2 and 3 start) are not a SimHub property: they are learned from where `CurrentSectorIndex` changes, saved per track, so the first lap on a track is the only blind one.

## Diagnostics: what this game provides

SimHub does not document which game fills which value. The report on the settings page (and in the SimHub log) lists, for the
running game, every name above as `ok <value>`, `no value` or `missing`, plus the opponent count, the first opponent's fields and
what the game's own shared-memory block (`GetRawDataObject`) contains. It is built 1 s and 8 s into each session and by the button.
**Run each game once (Assetto Corsa, AC EVO, iRacing, Assetto Corsa Rally), copy the report, and use it to see what is missing.**

## Unverified (no live SimHub available when written)

- Which games fill: `Opponents[].TrackPositionPercent`, opponent sector/lap bests, `Sector3Time`, `Sector3BestTime`, `TrackLength` (assumed metres), `IsLapValid`, `LapInvalidated`, `SessionFastestLapTime`.
- Whether `CurrentSectorIndex` is 0- or 1-based (detected at runtime and logged).
- AC EVO: the layout of `car_ids` and the id fields (all guarded; falls back to matching your speed), and the numeric values of `flag` / `global_flag` (only logged, not mapped).
- Assetto Corsa Rally: SimHub supports it, but nothing about its data is confirmed; use the report.
- Only `Info` and `Error` of SimHub's logger are used (the ones proven in the Hideous plugin).
