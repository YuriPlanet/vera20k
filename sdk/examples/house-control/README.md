# House Control

A demo of RFC 0001 0.3.0's house production control and of a small custom sidebar built by a client module. The Chinese [README](README.zh-CN.md) has the full description.

| Panel toggle | Message | API |
| --- | --- | --- |
| Instant production | 1 | house property `InstantProduction` (every factory kind) |
| Prerequisites off | 2 | house property `IgnorePrerequisites` |
| Build times ×0.25 | 3 | house `BuildTimeMultiplier` modifier (group 7), removed with `RemoveModifiers` |
| World `BuildSpeed=0.05` | 4 | `rules_set("General", "BuildSpeed", ...)` during the match, for every house |
| Kirov for this house | 5 | a `ProductionAllowed` decision bound to `ZEP`, answering 2 |

The sidebar lists the first six types this player can build (`find` over types, `Buildable=1`) with their queued copies (`ProductionQueued`); a click queues one through `client_send_order`, which a click sends as the player's own input. "Place" enters the game's own building placement (`BeginPlacement`), and `PlacementEnded` reports how it ended.

Build with `cargo build --release`, rename the two `.wasm` files to `rules.wasm` and `ui.wasm`, and put them beside `mod.ini` in `Mods/HouseControl/`. The engine test `house_control_demo_switches_its_controls` runs them when `VERA20K_TEST_HOUSE_CONTROL` names `rules.wasm|ui.wasm`.
