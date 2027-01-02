# Skirmish cheat codes

During an offline skirmish, press **Enter** or **Backspace** to open chat.
Type a message and press **Enter** to display it in your match. Long messages
appear a chunk at a time as you type. **Esc** cancels the text still on the line.
Local chat works even with cheats off.

To use commands, tick **Allow cheat codes** in **Skirmish → Game Options**
before the match. Open chat, type the full command (for example, `/help`),
and press **Enter**. With cheats on, **/** also opens chat with the slash
already entered.

On desktop, open **Esc → Game Controls** and tick **Cheat Panel**. Choose
**Back → Resume Mission** to use it. Untick the box to hide it, or press
**Ctrl+Alt+C** during play to show or hide it. Active cheats stay on when
you hide the panel.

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

## TikFinity viewer interactions

1. Start **TikFinity Desktop** on
   the game computer and check your TikTok LIVE connection there.
2. In an offline desktop skirmish, open **Esc → Game Controls** and tick
   **Viewer Gifts**. Untick it to hide the window without ending the session.
   **Ctrl+Alt+V** opens the window without pausing. You can keep cheat
   codes off. To open the window automatically in future skirmishes, enable
   **Viewer Gifts** in **Skirmish → Game Options**. For **Audience War**,
   start a fresh skirmish with exactly one enemy computer player.
3. In **Viewer Gifts → Play**, choose a mode from the **Mode** list.
   **Connected** means that the game found TikFinity Desktop on local port
   21213. Open **Viewer guide** to preview the rules for free, show them
   in the game or copy them for chat. The arrows page through longer lists.
4. If you opened the window with Esc, choose **Back → Resume Mission** in the game.
   Then press **Start interactions**. The window shrinks to show the latest three
   interactions, plus the round and score in Audience War. Wait for **Live**
   before inviting gifts. This indicator means the game is accepting events.
   Check the broadcast itself in TikFinity. Gifts sent before Start or while
   paused are ignored.
5. **Pause** keeps the compact view. **Customize** shows the active rules
   without changing the guide viewers see. **Activity** lists the last ten
   attempts, including tests and errors. Return to **Play** for the compact
   view. Stopping or losing the connection returns you to setup. Reconnecting
   requires another press of **Start interactions**.

Open **?** for capture tips, rate limits and keyboard shortcuts.

In OBS, use **Window Capture** and select **VERA20K**. On macOS use
**macOS Screen Capture → Window Capture**. Check the preview with the
controls over the game. Full display and application capture can show both
windows. Closing the controls leaves interactions running. **Ctrl+Alt+V**
reopens them and **Ctrl+Alt+P** pauses or resumes interactions.

### Which gifts do what?

| Gift | Reinforcements for the streamer | Audience War for the viewer's team | Total Chaos |
| --- | --- | --- | --- |
| Rose | 2 GIs | 2 GIs | 250 credits for the streamer |
| TikTok | 3 Conscripts | 3 Conscripts | 1 Rhino tank for AI 1 |
| Finger Heart | 1 Rhino tank | 1 Rhino tank | Temporary Iron Curtain at the streamer's base |
| Galaxy | — | — | Nuclear strike on AI 1 |
| Lion | 2 Kirovs | 2 Apocalypse tanks | Lightning Storm at the streamer's base |

**Audience War** assigns team 1 to the streamer and team 2 to the opponent.
Type `1` or `2` in TikTok chat to join. A first choice grants a GI.
Switching affects future gifts. A gift from an unassigned viewer picks the
smaller team, alternating on ties. Each side receives matching waves.
Only these units and audience drops are automatically sent to attack.
On separate islands, ground attackers land on the opposing island when a suitable landing exists.
Normal base management and the computer player's AI stay active.
A win or loss starts the next round on the same map with the score and
team choices intact. No queued gifts cross rounds. **Stop** before the
round ends or quit the match to end the series. Loading a save starts no series.

The game remembers your last mode across matches and restarts. Switching
modes leaves your custom rules intact. Each new match starts with interactions
off, except for automatic rematches in a live Audience War series.

### Find a gift or reward screen taps

Choose **Stop → Customize** to change rules. Select an existing row or
**+ New** to type a gift name or `#ID`. A numeric ID takes priority over a
matching name. You can also choose a trigger with these buttons.

- **Find gift** searches a local list by name or numeric ID. Try `Rose`,
  `#5655` for Rose, or `5879` for Doughnut. The list shows reference coin prices.
  Prices and available gifts can vary. For gifts outside the list, enter
  the name or `#ID` directly.
- **Recent gifts** shows the last 30 distinct gifts received while
  interactions were live in this match, including gifts without a rule.
  Click a row to open its preset or start a new one. **Use last** does
  the same for the newest gift. The picker uses the ID when available.
  Your existing rules stay unchanged until you save.
- **Screen taps** sets one shared likes goal for Custom mode. The draft
  starts at one Rhino tank per 100 likes with a five-second cooldown.
  Choose 1–999999 likes and 1–300 seconds. All viewers contribute.
  The compact window shows progress from the likes reported by TikFinity.

Use the top arrows to choose the effect. Select a player and, for map
effects, a base or waypoint. Check destinations on each map. An unavailable
player is never replaced by another. **Save preset** selects **Custom**
and saves to `StreamerGifts.json` beside `VERA.INI`. To share a row use
**Copy**. The recipient can **Paste** it and review it before saving.
Return to **Play** and press **Start interactions** to use the new rules.

Gifts take priority over tap rewards. Extra likes carry toward the next
goal. One earned reward can wait during cooldown and further completed
goals count as skipped. Pausing clears the waiting reward and ignores new
likes, keeping partial progress. Stopping or losing the connection resets
progress.

**Test effect** makes a real change without a gift or likes. Tests and live changes
end replay recording for this match. Credits are capped at 5,000 per
group. A shield protects nearby, unprotected friendly machines and
buildings for 150 game frames under standard rules. It leaves infantry
alone. Each strike has a 30-second cooldown and the shield has a 15-second
cooldown. Tests share these cooldowns. Storms cannot overlap. Gifts use no sidebar charges.

Only the final streak total counts. Built-in packs cap groups at 12 infantry
or 4 vehicles. Custom groups allow up to 50 units. Strikes and shields
fire once per group. At most two groups run per second. Excess groups,
orders over ten seconds old and effects still recharging can be skipped.
Pausing clears the queue and ignores incoming gifts. **Stop** keeps
detection active. **Disconnect** disables it until **Connect**. A dropped
link automatically reconnects in standby and requires a new **Start**.
Viewer names and chat text never appear in the guide or saved presets.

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
