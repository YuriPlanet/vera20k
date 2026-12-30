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

## TikFinity gift presets

In **Skirmish → Game Options**, turn on **Viewer Gifts**. Start an offline
desktop skirmish. A separate **Viewer Gifts** window opens automatically.
Press **Ctrl+Alt+V** in the game to bring it back. You can leave **Allow
cheat codes** off. Enabling cheats adds a wrench button for the Cheat Panel.

In OBS, choose **Window Capture** and select **VERA20K**. On a Mac use
**macOS Screen Capture → Window Capture**. Keep Viewer Gifts open over the
game while checking the OBS preview. Capturing the entire display or all
windows of the application can expose the controls.

Only gifts with saved presets trigger reinforcements. The defaults send
five GIs to the streamer for a Rose, five Conscripts to AI 1 for TikTok,
two Rhino tanks to the streamer for a Finger Heart and three Kirov Airships
to AI 1 for a Lion. Share the active presets with your viewers. Chat, likes
and follows have no effect. Gifts cannot launch superweapons.

You can try the presets before starting a stream.
**Test spawn** and live spawns place real units and end replay recording for
the match.

1. Choose **Rose** to try five GIs at your base, or **+ New** to add a gift.
   Enter its name or a numeric gift ID prefixed with `#`. The ID takes priority
   if a gift matches two presets.
2. Search for a unit by name or ID, check the match above the field, and
   choose a count from 1 to 50. Use the arrows to select the receiving
   player and their base or a waypoint on this map.
3. Choose **Test spawn** to try the current fields. **Save preset** makes
   those settings active. Check the player colours and waypoints when you
   change maps. An unavailable destination won't redirect units to you.
4. Start [TikFinity Desktop](https://tikfinity.zerody.one/tiktok/dapi) on the
   same computer, connect it to your stream and choose **Connect** in
   **Viewer Gifts**. VERA20k listens to its local gift feed on port 21213.
   Closing the window keeps the connection active. **Use last** fills in
   the latest gift.
5. **Pause** discards queued gifts and ignores new arrivals until **Resume**.
   Press **Ctrl+Alt+P** to pause or resume gifts from the game.
   **Disconnect** or leaving the match stops the connection.
   Reconnect explicitly for the next match. If the connection drops,
   the skipped counter includes undelivered groups. They do not carry
   over to a new connection.

**Connected** confirms the link to TikFinity Desktop. Check your LIVE
connection in TikFinity itself. Viewers see a brief announcement for each
successful live delivery. The gift controls, connection status and last ten
attempts (including tests and failed placements) stay in the separate window.
Open **Activity** to review them.

The game acts on the final count of a gift streak. A group has a maximum of
50 units and the game places up to two groups per second. Excess or stale
groups are skipped. Saved rules are in `StreamerGifts.json` beside
`VERA.INI`. To share one, select its row and click **Copy**. Another player
can **Paste** the text into their editor and check it before saving.

## Local JSON-RPC endpoint

On the desktop, open **General → JSON-RPC** in the Cheat Panel and choose
**Start RPC**. The game listens only on this computer. The panel shows
the address and port. Use **Copy token** to paste the current token into
a trusted local tool. Clipboard history may retain it. Choose **Stop RPC**
to revoke it. Each start creates a new token.

Closing the panel leaves the listener running. Leaving the match or losing
access to offline cheats stops it. It is unavailable during network play,
replays and spectating. To start it automatically in eligible offline matches,
set `CheatRpc=yes` in the `[VERA]` section of `VERA.INI`.

Send a JSON-RPC 2.0 `POST` to `http://127.0.0.1:<port>/rpc` with the
`Authorization: Bearer <token>` header. Keep the token out of URLs, command
lines and logs. The game never displays it or saves it to a file.

Local tools can inspect a running match or trigger panel actions, including
from a streaming integration. Skirmish actions recorded by the panel are
also recorded through RPC. Trainer actions end the recording.
Use `rpc.capabilities` to list the methods.

| Method | Purpose |
| --- | --- |
| `rpc.capabilities` | List methods and parameter shapes |
| `match.get_state` | Tick, map size, local player, houses, selected units |
| `match.get_houses` | Detailed house rows (credits, power, roster) |
| `match.get_entities` | Filter by `owner`, `category`, `type_id`, `limit` |
| `match.get_catalog` | Active rules' spawnable unit and building IDs |
| `cheat.add_credits` / `cheat.set_credits` | `{"amount": integer}` |
| `cheat.spawn` | `{"type_id": "GAPOWR", "count": 4, "x": 30, "y": 28}`. Omit `x`/`y` for At Base |
| `cheat.set_flag` | `{"toggle": "infinite_money", "on": true}` |
| `cheat.trainer_action` | `{"action": "heal_all"}` (also `veteran_all`, `promote_selected`, `superweapons_ready`, `reveal_map_once`) |

```json
{"jsonrpc":"2.0","id":1,"method":"match.get_state","params":{}}
{"jsonrpc":"2.0","id":2,"method":"cheat.spawn","params":{"type_id":"GAPOWR","count":4,"x":30,"y":28}}
{"jsonrpc":"2.0","id":2,"result":{"placed":4,"requested":4,"type_id":"GAPOWR"}}
```
