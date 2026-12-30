# Dedicated lockstep prototype

This optional command-line tool runs a private match outside VERA Online.
Start it only for people you trust. Joining a match lets the host supply both
the map and the native launch settings. Ordinary players can keep using the
in-game lobby without installing Node.js or running these commands.

One host handles one match at a time. Players and independent spectators
use the existing native multiplayer engine.

- `vera20k-relay` is the dedicated gameplay server. Its native Rust
  sequencer owns the clock, admits/orders input batches, writes the command
  journal and distributes sealed frames by UDP.
- `main.mjs host` keeps the service alive across explicitly configured matches;
  `serve` is the one-match convenience command. Each match runs a separate
  native relay child and supplies the standalone
  match admission/ticket-renewal API already used by the native `-SPAWN`
  launcher contract. No account or online lobby is required.
- `main.mjs play` obtains a fresh player ticket and the immutable match
  setup, verifies the authored map, writes an isolated profile and starts
  the normal game executable. All normal simulation, rendering, sidebar,
  audio and input run through the engine's original online gameplay code.
- `main.mjs watch` obtains a separate read-only watch ticket for the same
  relay. It starts a separate game process in its native observer view.
  Its full simulation follows the server's command journal. The spectator does not take a player seat or vote
  at the player start/latency barriers, cannot issue player commands, and
  may be launched after the match starts.

The relay has an opt-in, credential-free local status receipt for the selected
match's sealed frame, sequence and active, ready and silent sources. The supervisor
requires that receipt before publishing invitations, detects missing heartbeats,
and never treats a client's HTTP finish or a ready message as a proved native
match result. This is still frame-order authority, not a server-owned world
simulation, and does not run the native AI independently of playing clients.

## Requirements

Node.js 22+ (only built-in modules), a native client and native relay built
from the **same checkout**, and the user's locally installed game data on each
playing or observing machine. The server requires only the map file supplied
by the operator. Keep invitations and local profiles private. The host
generates a new signing key in memory for each match and passes it only
to its relay child.

Build **both** binaries from the updated checkout; the old relay lacks local status telemetry (on Windows it also loses some of the players' packets), and the old Windows client lacks isolated profile locking:

```powershell
python -m tools.cargo_run -- build --profile fast -p vera20k-relay --bin vera20k-relay
python -m tools.cargo_run -- build --profile fast -p vera20k --bin vera20k
node --test tools/dedicated_lockstep/match.test.mjs tools/dedicated_lockstep/host.test.mjs
```

## First run — local 1v1 AI with a separate live observer

Open three terminals at the repository root. Choose directories that **do not
exist yet** and replace executable / retail paths with the actual local
paths (these are examples; the Cargo runner prints the real binary location).
Use a stock authored two-start map, e.g. the project's existing
`tests/maps/match.map` if available in your checkout.

Server terminal:

```powershell
node tools/dedicated_lockstep/main.mjs serve --state E:\DS-L2-test --relay-bin E:\build\vera20k-relay.exe --map tests/maps/match.map --players 1 --ai 1 --watchers 1
```

Wait for `Dedicated lockstep ready`. The server owns a new match ID, unique
per-seat invite files, and a relay journal. The default service is loopback
HTTP port 8787 and UDP relay port 5000. The relay's certificate explicitly
orders a solo player versus AI; it does not silently fall back to offline
Skirmish. Fixed clock pacing leaves a slow recipient to the relay's normal
recovery/lag handling instead of adaptive global slowing.

Player terminal:

```powershell
node tools/dedicated_lockstep/main.mjs play --invite E:\DS-L2-test\player-1.json --profile E:\DS-L2-player --ra2 G:\YR --game-bin E:\build\vera20k.exe
```

Wait until the battlefield is on screen. Deploy, build power, barracks and a
refinery; produce and move a few units normally.

Observer terminal:

```powershell
node tools/dedicated_lockstep/main.mjs watch --invite E:\DS-L2-test\watch-1.json --profile E:\DS-L2-watch --ra2 G:\YR --game-bin E:\build\vera20k.exe
```

Close **only** the observer. Continue playing; the server/player should
continue. Reopen with a new profile directory and the same observer invite,
after closing its previous process. Stop the match server explicitly with
Ctrl+C after the test. Check the player and watcher logs, their
`spawn_result.json`, and the server's `relay.log`.

Use `--players 2 --ai 0` for a human versus human test on a new instance.
Launch both invitations close together. Players have 30 seconds at each
startup barrier and all advertised humans must join. If someone misses
the start, end that attempt and start a fresh match.

On Windows, the launcher creates a separate directory for each player or
observer. Only a `-SPAWN` launch with `VERA20K_ISOLATED_SPAWN=1` and
`--settings-dir` pointing at its working directory may lock the launcher's
`.vera20k-isolated-spawn` marker and run alongside another instance. The
loaded VERA.INI must resolve to that directory without migration. Keep these
profiles separate from your usual settings. Dedicated windows use the title
`VERA20K [Dedicated]` so reopening the normal game can still find its window.
Ordinary launches and replays keep their existing single-instance check and
never need this marker.

For troubleshooting, add `--prepare-only` to play/watch/rejoin to prepare the
native profile without opening a window. With the same opt-in environment
variable, run `vera20k.exe --settings-dir PROFILE -SPAWN -WIN` from that
profile promptly. A new player has a 120-second initial ticket. Timing
confirmation, rejoin and watch tickets last 300 seconds. Do not reuse a ready player's
invitation with the ordinary `play` command.

## Persistent instance and explicit match setup

Use a new root and keep the console open. The administration interface is
local JSON Lines on stdin; it is not a remotely exposed admin API.

```powershell
node tools/dedicated_lockstep/main.mjs host --state E:\DS-L2-instance --relay-bin E:\build\vera20k-relay.exe
```

Enter one JSON command per line. The first supplies a match configuration;
human rows are in SourceIndex order, then AI rows. Omit `seats` for the previous
defaults, or provide exactly one entry per seat. Starts and teams are native
zero-based numbers; omitted starts are Auto. Explicit colors must be distinct
(stock priorities 0–7), countries must be stock indices 0–9, and AI difficulty
codes are 0 Hard, 1 Normal, 2 Easy, 3 VERA. Seeds range from 0 to 4294967295.
The launcher writes their signed 32-bit equivalent to spawn.ini. The native
engine still validates map waypoints and mode-specific rules.

```jsonl
{"cmd":"start","map":"tests/maps/match.map","players":1,"ai":1,"watchers":1,"credits":10000,"seed":4242,"seats":[{"name":"Player1","country":0,"color":0,"start":0},{"country":8,"color":1,"start":1,"difficulty":1}]}
{"cmd":"status"}
{"cmd":"end"}
{"cmd":"start","map":"tests/maps/match.map","players":2,"ai":0,"watchers":1}
{"cmd":"stop"}
```

Use invitations in `E:\DS-L2-instance\match-0001\`, then `match-0002\`.
No new match automatically starts on a game end or a relay crash. `end`
explicitly terminates the current relay and closes its admission endpoint;
`stop` also ends the host process. A new `start` is refused while a healthy
match is active. It can retire a terminal previous match and start another
after its child, log and HTTP listener have fully closed.

Each match preserves its frozen `match.json`, map bytes, private invitations,
native command journal, relay log, terminal receipt when observed, and final
`result.json` with the last observed relay frontier and exit status. These
records are local diagnostics, not a simulation snapshot or certified winner.
A crashed or unresponsive relay faults the match, stops its admission and
retains those files. The instance accepts a fresh match using a new UUID, key,
journal and invitations. It never attempts to reopen a crashed relay's
existing journal: the upstream relay deliberately refuses that operation.
An interrupted host process itself is not automatically recovered.

## Reconnect a retained player

If one client process crashes without sending Leave while the relay is still
running, first check the previous process is gone. Use its existing invitation
and a **new** profile:

```powershell
node tools/dedicated_lockstep/main.mjs rejoin --invite E:\DS-L2-instance\match-0001\player-1.json --profile E:\DS-L2-rejoin --ra2 G:\YR --game-bin E:\build\vera20k.exe
```

Wait until the relay reports that seat as silent (about 10 seconds after
the last packet). The host checks a recent report, sampled once per second.
A network outage can also cause silence, and the old client could reconnect
between reports. Confirm it has exited before starting its replacement.
The host refuses a rejoin when it sees an active connection, a retired seat
or an explicit finish. A silent seat stays available until retirement after ten
minutes without contact. A replacement reserves its seat for 30 seconds
while it starts. It receives a new session token, the original player
identity, a fresh ticket and the agreed `ResumePings` and `ResumeCursor`.
The previous session can no longer renew or report a finish.
The client replays the journal from the start, not a full-state snapshot.
A match-host/relay crash is not equivalent to a player crash and cannot be
recovered through this command.

## Trusted LAN deployment (optional, not the first acceptance gate)

The native game requires a trusted HTTPS service origin for non-loopback
HTTP. Keep the admission API bound to loopback; make it reachable through
your existing HTTPS reverse proxy. Advertise the reachable IPv4 UDP address
with `--relay-bind 0.0.0.0:5000 --relay-address 192.168.1.20:5000
--origin https://your-match-host.example`. These addresses are examples;
use your actual machine's reachable IP and trusted HTTPS DNS name. Share
only the appropriate invite securely with each participant. The receiving
machine uses its own executable, local game directory and a fresh profile;
the authorized match API supplies the selected map and fresh grant.
The Rust relay's authentication, frame admission and checksum checks remain
unchanged. Do not disable TLS checks or publish the signing key.

## Explicit limits

- 2–8 total active seats, fixed configuration per match, one active match per instance,
  1–16 independent watch invitations. The engine supports more; this
  prototype deliberately does not change or benchmark that limit.
- Uses the upstream signed ticket codec through the existing spawn grant
  helper. No public lobby, ranking or account integration; no security audit.
- Server broadcasts the authoritative **command timeline**, not an
  authoritative full Simulation. Native players and observer run local Sim.
  The sequencer checks peer agreement; it has no independent truth for
  unit state and does not offload client simulation.
- No full-state network snapshot, relay restart/resume of a failed match,
  autonomous headless world simulation, or mobile CPU offload. Rejoining
  players and watchers catch up from the command journal. A terminal receipt
  reports the relay timeline, not a trusted game outcome.
- The host is a local administrative process, with one-day admission expiry.
  It is not a hardened public service, and the journal/archives must be managed
  by the operator. Termination of a relay child is not proof of a graceful
  native shutdown; inspect the archived exit status.
- Native build and actual gameplay must be verified locally; passing Node
  protocol tests alone cannot prove the Rust relay or client really played.
