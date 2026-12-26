# Skirmish cheat codes

During an offline skirmish, press **Enter** or **Backspace** to open chat.
Type a message and press **Enter** to display it in your match. Long messages
appear a chunk at a time as you type. **Esc** cancels the text still on the line.
Local chat works even with cheats off.

To use commands, tick **Allow cheat codes** in **Skirmish → Game Options**
before the match. Open chat, type the full command (for example, `/help`),
and press **Enter**. With cheats on, **/** also opens chat with the slash
already entered.

| Command | Effect |
| --- | --- |
| `/money 10000` | Adds 10,000 credits to your current balance. |
| `/money` | Toggles infinite money (keeps the balance topped up). |
| `/build` | Toggles instant build for your house. |
| `/build anywhere open` | Toggles build-anywhere for your house (`close` turns it off; the bare form toggles). Placement still keeps occupancy and map bounds. |
| `/power` | Toggles infinite power for your house; the panel's Infinite Power card is the same switch. |
| `/repair` or `/autorepair` | Repairs your damaged buildings for free by 1% of maximum health per tick. While active, it replaces paid repairs. |
| `/reveal` | Toggles persistent full-map visibility; `/spysat` is the one-shot reveal. |
| `/ai easy` | Moves every computer player to that difficulty. |
| `/ai hard Computer1` | Moves one computer; `/ai` alone lists them. |
| `/ai income 150` | Scales what every computer house is paid per refinery deposit (25–400%; 0 or 100 restores retail). |
| `/ore` | Toggles infinite ore: a cut fills the harvester but does not lower the cell. |
| `/elite` | Promotes the selected units to Elite (three stars). |
| `/spysat` | Reveals the map for your house once. A later shroud reset can hide terrain again. |
| `/rhino 200` | Places up to 200 Rhino Tanks where you click. |
| `/spawn ZEP 100` | Places up to 100 Kirov Airships where you click. |
| `/help` | Lists the commands. |

`/build` (including `/build anywhere`), `/power`, `/repair`, `/ore`, `/reveal`, `/elite`, `/ai`, and `/money` without an amount
are trainer writes: they need **Allow cheat codes**, close replay recording for
the match, and never enter a network match. `/money <amount>` stays a recorded
cheat command that replays like `/spysat`.

`/ai income <pct>` scales only computer deposits: the human house, a passive
house, the Brutal commander playing with player rules and a bot seat's house
keep the retail payment. A low percent rounds a dirty deposit half up and still pays at least
one bale. `/ai` takes effect on the house's next read: combat multipliers and every
difficulty-indexed AI table change at once (a bot seat's house keeps the
player's combat row), while the current team timer keeps
its deadline, so the next team can still arrive on the old schedule. Leaving
Hard drops the Brutal VERA commander, a Hard-only seat; returning to Hard does
not seat one again.

`/ore` applies to every harvester, human or computer: a cut fills the hold from
the cell's ore or gem type while the cell keeps its density, and a density-0
cell still yields nothing. `/reveal` also accepts `/map` and `/fullmap`;
`/build` accepts `/instantbuild`; `/elite` accepts `/promote`.

`/spawn` accepts infantry, vehicle, ship, aircraft and building IDs from the
active rules, including units and buildings added by a mod. Both `/spawn` and
`/rhino` accept 1 to 2,000 objects per order.

Building IDs (including walls and building upgrades) arm the same foundation
placement cursor as ordinary construction, with its occupied-area grid and
ghost preview. Cheat placement skips the completed factory product and the
build-area proximity ring and shroud, but keeps the terrain, slope, bridge,
occupancy and map-bounds checks. Unexplored cells show their foundation preview
and accept placement. The first building aligns its foundation with the clicked
cell; further buildings fill suitable origins around it. The Cheat Panel's
**Unit Spawner** lists these buildings under the **BLD** filter.

To place a group, type the command and press **Enter**. You can move the camera
to find your spot, then **left-click the battlefield** to spawn the group.
Click water for ships. **Right-click** or press **Esc** to cancel before placing.
Opening chat again also cancels the pending group.
The game starts at the clicked cell, fills suitable cells around it and reports
how many units fit. The units belong to your house, whichever side you play.
`/money`, `/spysat` and `/help` take effect as soon as you press **Enter**.

Cheat codes default off. The checkbox saves to `[VERA] SkirmishCheats=` in
`VERA.INI` and applies only to offline skirmishes. Replays play back the cheats
you used.

## Local JSON-RPC endpoint

The Cheat Panel's **General** tab has a **LOCAL RPC** section with a **Start
RPC** / **Stop RPC** button. Starting it binds a loopback-only
`127.0.0.1:0` listener (the OS picks a free port) and displays the address and
port in the panel. The complete URL, including its per-launch random token, is
written to `logs/cheat-rpc-url.txt` and printed to the local terminal. The
token is the credential for the endpoint; the file is removed when the endpoint
stops. Set `[VERA] CheatRpc=yes` in `VERA.INI` to start the endpoint
automatically when an offline cheat match begins.

Closing the Cheat Panel does not stop the endpoint; leaving the match or losing
offline cheat admission stops it and clears pending requests. Network sessions,
replay playback and observer watching are rejected. The endpoint exposes the
same offline cheats as the panel — writes go through the same authority and
admission gates, so recorded `SkirmishCheat` actions replay while trainer
actions close the recording.

Typical uses:

1. **Live debugging** — let an agent read live in-game state (`match.get_state`,
   `match.get_houses`, `match.get_entities`, `match.get_catalog`) directly from a
   running match instead of scraping the screen or parsing memory.
2. **Streaming middleware** — bridge Twitch.tv or Bilibili.com chat/gift events:
   a viewer message or gift triggers an in-game effect such as spawning units or
   buildings, or granting credits.
3. **Direct agent intervention** — an LLM or agent can actively intervene in a
   match through the same cheat actions as the panel, to play with or alongside
   the player.

Send JSON-RPC 2.0 `POST /rpc` with `Authorization: Bearer <token>` or
`?token=<token>` in the URL. Call `rpc.capabilities` for the full method list:

| Method | Purpose |
| --- | --- |
| `rpc.capabilities` | List methods and parameter shapes |
| `match.get_state` | Tick, map size, local player, houses, selected units |
| `match.get_houses` | Detailed house rows (credits, power, roster) |
| `match.get_entities` | Filter by `owner`, `category`, `type_id`, `limit` |
| `match.get_catalog` | Active rules' spawnable unit and building IDs |
| `cheat.add_credits` / `cheat.set_credits` | `{"amount": integer}` |
| `cheat.spawn` | `{"type_id": "GAPOWR", "count": 4, "x": 30, "y": 28}`; omit `x`/`y` for At Base |
| `cheat.set_flag` | `{"toggle": "infinite_money", "on": true}` |
| `cheat.trainer_action` | `{"action": "heal_all"}` (also `veteran_all`, `promote_selected`, `superweapons_ready`, `reveal_map_once`) |

```json
{"jsonrpc":"2.0","id":1,"method":"match.get_state","params":{}}
{"jsonrpc":"2.0","id":2,"method":"cheat.spawn","params":{"type_id":"GAPOWR","count":4,"x":30,"y":28}}
{"jsonrpc":"2.0","id":2,"result":{"placed":4,"requested":4,"type_id":"GAPOWR"}}
```
