# Tutorial: a bot that plays a computer seat

[English](bot-tutorial.md) | [简体中文](../../zh-CN/wasm-modules/bot-tutorial.md)

This tutorial takes you from an empty project to a bot: a Wasm module that plays one
computer player in VERA20K, so it can fight the game's AI or someone else's bot while
you watch. The bot builds a base, trains an army and attacks what it can see.

- Who it is for: anyone who has written a little Rust. The
  [simulation module tutorial](rust-tutorial.md) explains the basics (projects, `log`,
  the build) more slowly; this one assumes them.
- Reference: the [Rust SDK reference](rust-sdk.md#bots) lists what a bot may call, the
  [guide](guide.md#bots) summarizes bots, and the design is
  [RFC 0001 section 6j](../rfcs/0001-wasm-extension-modules.md#6j-bot-seats).
- Preview: the API is a `0.x` preview; names and numbers may still change before
  version 1.

## Contents

1. [What a bot is](#1-what-a-bot-is)
2. [Set up](#2-set-up)
3. [A first bot: find your seat](#3-a-first-bot-find-your-seat)
4. [Watch it in the game](#4-watch-it-in-the-game)
5. [Your units and buildings](#5-your-units-and-buildings)
6. [Build a base](#6-build-a-base)
7. [Train and attack](#7-train-and-attack)
8. [Domains: what the game's AI still does](#8-domains-what-the-games-ai-still-does)
9. [Stay inside the budget](#9-stay-inside-the-budget)
10. [Fair play: `Visible` and `Revealed`](#10-fair-play-visible-and-revealed)
11. [Determinism](#11-determinism)
12. [Logs](#12-logs)
13. [Test it: headless and from `spawn.ini`](#13-test-it-headless-and-from-spawnini)
14. [What a bot may not do](#14-what-a-bot-may-not-do)
15. [The complete code](#15-the-complete-code)

## 1. What a bot is

A bot is a simulation module, the same kind of `.wasm` as a mod's `rules.wasm` and built
with the same SDK. It does not belong to a mod or a map: the player puts it in a
computer seat, and it plays that seat's house as a player would.

- **Its house.** When the match starts, the game hands the bot its seat's house and
  turns the game's own AI off for that house.
- **What it does.** It reads the game and gives its house orders: build this, place it
  there, move these units, attack that.
- **What it cannot do.** It cannot change the game directly (no damage, no creating
  units) and cannot touch any other house. It may only help its own house: give it money,
  finish its builds at once and skip its prerequisites (section 14). Two bots fight with
  the same rules: a bot's house plays by a player's economy, whatever difficulty its seat
  has, and gets none of the computer's extra money or harvest.
- **Bots against each other.** Each computer seat can hold a different bot. With the
  player watching (Observer), bots written by different people play each other.
- **The same on every machine.** Online, every player runs the same bot bytes in step:
  the match names each bot by its file name and SHA-256, and a game whose file differs
  refuses to start.

## 2. Set up

Install Rust from <https://rustup.rs> and add the WebAssembly target:

```sh
rustup target add wasm32-unknown-unknown
```

Get the SDK, which lives in its own repository:

```sh
git clone https://github.com/YuriPlanet/wasm-sdk.git
cd wasm-sdk
```

Make the bot's project by copying the smallest example. Copying keeps its
`.cargo/config.toml`, which builds only the WebAssembly features the game accepts:

```sh
cp -R examples/rust/minimal-rules examples/rust/first-bot
```

In `examples/rust/first-bot/Cargo.toml`, set `name = "first-bot"`. Keep the SDK
dependency as it is (`path = "../../../rust/vera20k-sdk"`), or point it at the SDK if your
project lives elsewhere.

## 3. A first bot: find your seat

Replace `src/lib.rs` with:

```rust
#![no_std]

use vera20k_sdk::prelude::*;
use vera20k_sdk::{Global, get};

fn start() {
    // SeatHouse is the house this bot plays. Look the property up by name
    // once: it is newer than some SDK copies' constant tables.
    let seat = Prop::named("SeatHouse").and_then(|prop| get(Global, prop));
    match seat {
        Ok(house) if house != 0 => log("I have a seat"),
        _ => log("no seat: this module is not a bot here"),
    }
}

vera20k_sdk::on_scenario_start!(start);
```

`on_scenario_start` runs once, on the match's first frame, after the houses exist.
`SeatHouse` is a global property: a bot reads its house reference there, and a mod's or
a map's module reads 0. The bot's house keeps its reference for the whole match, even
after it is defeated.

Build:

```sh
cd examples/rust/first-bot
cargo build --release
```

The bot is `target/wasm32-unknown-unknown/release/first_bot.wasm`. Rename it to
something players will recognize, such as `first-bot.wasm`: Skirmish lists bots by
file name.

## 4. Watch it in the game

1. Find the VERA20K folder, the one with `VERA.INI` in it:

   | System | VERA20K folder |
   | --- | --- |
   | Windows | The folder VERA20K is installed in, where `vera20k.exe` is |
   | macOS | `~/Library/Application Support/VERA20k/` |
   | Linux | `~/.local/share/VERA20k/` |

2. Make a folder `Bots` beside `Maps` and `Mods`, and put `first-bot.wasm` in it.
3. Open **Skirmish**. Each computer row's list now ends with **Bot · first-bot**, after
   Easy, Normal and Hard. Pick it for one row and Normal for another.
4. In your own row's Side list pick **Observer**: you watch, and the computers play.
5. Start. The chat shows `first-bot.wasm (seat 2): I have a seat` (the seat is the row's
   number).

A bot file name may hold letters, digits, `-`, `_`, `.` and spaces, at most 64 bytes,
ending in `.wasm`. Others are not listed. The page reads the folder when it opens.

## 5. Your units and buildings

Keep the house in a static: module memory is saved with the match and hashed, so plain
statics are safe state. `find` lists objects; `.owned_by(me)` keeps the bot's own.

```rust
static ME: AtomicI64 = AtomicI64::new(0);

fn me() -> House {
    House(ME.load(Relaxed))
}

/// The first object of `ty` that `house` owns.
fn owned(house: House, ty: TypeRef) -> Techno {
    if ty.is_none() {
        return Techno(NO_HANDLE);
    }
    Techno(Find::objects().owned_by(house).of_type(ty).first())
}
```

Type references come from names, looked up once at the start:
`TypeRef::techno_type("SMCV")`. The complete bot keeps a small table per side (Soviet
and Allied: MCV, yard, power plant, barracks, refinery, war factory, infantry, tank) and
finds its side from the MCV or yard it owns.

`find` also lists objects off the map: a building the factory holds while it waits to be
placed, units in a transport. Keep only those on the map with the `OnMap` property:

```rust
fn standing(building: TypeRef) -> bool {
    Find::objects()
        .owned_by(me())
        .of_type(building)
        .where_prop(on_map(), Op::Eq, 1)
        .first()
        != NO_HANDLE
}
```

`on_map()` is `Prop::named("OnMap")`, looked up once in `start`.

## 6. Build a base

Orders go through the house: `me().order(&Order::...)`. The game carries an order out
next frame, checked as that house's player input.

Deploy the MCV:

```rust
fn deploy() {
    let mcv = owned(me(), ty(MCV));
    if !mcv.is_none() {
        let _ = me().order(&Order::deploy_mcv(&[mcv]));
    }
}
```

The building factory reports its state as house properties:
`Factory.Building.Ready` (a building waits to be placed), `Factory.Building.Queued` and
`Factory.Building.Type`. Queue the next missing building; place a finished one:

```rust
fn build(yard_cell: Cell) {
    let house = me();
    if get(house, Prop::Factory_Building_Ready).unwrap_or(0) != 0 {
        let product = TypeRef(get(house, Prop::Factory_Building_Type).unwrap_or(0));
        place(product, yard_cell);
        return;
    }
    if get(house, Prop::Factory_Building_Queued).unwrap_or(0) != 0 {
        return;
    }
    if let Some(next) = (BUILD..BUILD + 4).map(ty).find(|&b| !b.is_none() && !standing(b)) {
        let _ = house.order(&Order::queue_production(next));
    }
}
```

To place, search cells near the yard where the building fits. `Placeable` is a viewpoint
property: `.seen_by(me())` asks it for the bot's house, and `.of_type(building)` names
the building:

```rust
let mut find = Find::cells()
    .near(yard_cell, 12 * 256) // 12 cells; 256 leptons are one cell
    .of_type(building)
    .seen_by(me())
    .where_prop(Prop::Placeable, Op::Eq, 1);
```

Page through the cells, pick one, and order
`Order::place_ready_building(building, cell)`. A placement can still be refused when it
runs, for example when a unit walks onto the cell. Listen for that with an
`OrderRefused` trigger and try further out next time:

```rust
const ON_REFUSED: i32 = 1;

// in start():
let _ = Trigger::on(Event::ORDER_REFUSED).enqueue(ON_REFUSED).done();

fn on_refused(r: &EventRecord) {
    if r.house == ME.load(Relaxed)
        && r.value == Command::PlaceReadyBuilding as i64
        && r.value2 == 7 // RefuseReason: cannot place
    {
        PLACE_FAILS.store(PLACE_FAILS.load(Relaxed) + 1, Relaxed);
    }
}

vera20k_sdk::on_events!(ON_REFUSED => on_refused);
```

A bot's triggers may only deliver records to the bot itself (`enqueue`, the `Module`
action); a trigger with any other action, or one that decides, is refused.

## 7. Train and attack

Factories for units work the same way: `Factory.Infantry.Queued` and `.Ready`,
`Factory.Vehicle.Queued` and `.Ready`. Queue units with `Order::queue_production`, and
let a finished one out of its factory with `Order::take_product(kind)` (2 infantry,
3 vehicle):

```rust
if get(house, Prop::Factory_Infantry_Ready).unwrap_or(0) != 0 {
    let _ = house.order(&Order::take_product(2));
}
if get(house, Prop::Factory_Infantry_Queued).unwrap_or(0) < 2 {
    let _ = house.order(&Order::queue_production(ty(INFANTRY)));
}
```

Collect the army with paged `find` calls into an array of at most `ORDER_UNITS` (64)
units, and attack-move it at a cell:

```rust
let mut army = [Techno(NO_HANDLE); vera20k_sdk::ORDER_UNITS];
let len = collect(ty(INFANTRY), &mut army, 0);
let len = collect(ty(VEHICLE), &mut army, len);
if len >= ATTACK_SIZE {
    let _ = me().order(&Order::attack_move(&army[..len], target));
}
```

Which `target`? The next two sections answer that fairly. Other house orders are
`move_to`, `stop`, `attack`, `guard`, `set_rally`, `sell` and `launch_super_weapon`
([Rust SDK](rust-sdk.md#missions-and-house-orders)). A module sends at most 256 orders and
4,096 unit entries a frame.

## 8. Domains: what the game's AI still does

A house's `ControlDomains` says which decisions modules have taken from the game's AI,
one bit per domain:

| Bit | Domain | What the game's AI stops doing |
| --- | --- | --- |
| 1 | `Production` | Choosing what to build, building placement, the MCV's deploy |
| 2 | `Forces` | AI triggers, teams, attacks and defense |
| 4 | `Abilities` | Deploying, garrisoning, engineers, spies, C4 |
| 8 | `SuperWeapons` | Choosing and firing superweapons |

A bot's house starts with all four (15), held by the bot. Units still react on their
own: they pick targets, return fire, harvest and deploy by their rules.

To give a domain back, write the bits you keep. Only your own house is allowed:

```rust
const SUPER_WEAPONS: i64 = 1 << 3;
// The game's own AI chooses and fires the superweapons from now on.
let _ = set(me(), Prop::ControlDomains, 15 & !SUPER_WEAPONS);
```

Write 15 again to take it back. Another module cannot claim your house's domains, and
you cannot claim another house's.

Keep `Forces` while you order engineers to capture or C4 units to plant charges. Without
it, the game's AI sends such a unit hunting before it sets off.

Keep `Forces` too while you order an attack on one of your own or your ally's objects. With
it, your units keep such a target and fire, as a player's force-fire does. Without it, the
game's AI makes them let go of it on their next turn.

## 9. Stay inside the budget

Every bot gets the same budget: 500,000 operations each frame, and 32 MiB of memory.
Searches and reads cost operations; a bot that runs out of budget in a call, or traps,
is stopped (section 12).

- **Run less often.** `on_frame!(every = 15, tick)` calls `tick` once a second at
  normal speed, which is plenty for a strategy.
- **Do one job a visit.** Spread the work over frames instead of doing everything at
  once:

  ```rust
  fn tick() {
      let visit = VISITS.load(Relaxed);
      VISITS.store(visit + 1, Relaxed);
      match visit % 3 {
          0 => build(yard_cell),
          1 => train(),
          _ => attack(yard_cell),
      }
  }
  ```

- **Search narrowly.** Add `.owned_by`, `.of_type` and `.near` before `.where_prop`, page
  results, and stop when you have enough. Look names up once and keep the IDs.
- **Memory.** Fixed arrays in statics are enough; a `no_std` bot without an allocator
  cannot run out of memory by accident.

## 10. Fair play: `Visible` and `Revealed`

A bot can read the whole game: the engine does not hide what its house cannot see. A
fair bot limits itself to what its player would see. The engine keeps a sight map for
every bot's house, as for a player, so two viewpoint properties answer honestly:

- `Visible` (objects): the bot's house sees the object now, counting fog, cloaking and
  disguises.
- `Revealed` (cells): the bot's house has uncovered the cell.

Ask with `.seen_by(me())` and a clause:

```rust
let seen = Find::objects()
    .owned_by(enemy)
    .seen_by(me())
    .where_prop(Prop::Visible, Op::Eq, 1)
    .where_prop(Prop::Category, Op::Eq, Category::Building as i64)
    .first();
```

When it sees no enemy, the tutorial bot scouts the map's start positions instead.
Every player knows where they are, and waypoints 0 to 7 hold them:

```rust
let start = get(Waypoint::number(n), Prop::Cell).map(Cell);
```

Keep one start as the target until the army gets there. An attack order every few seconds
that always picks the next start sends the army on before it arrives, and on a large map it
walks back and forth between starts without ever seeing the enemy. The complete bot keeps
its scouting target until a unit of the army is within a few cells of it (`ARRIVED`), or
until `SCOUT_TIMEOUT` frames pass for a start it cannot reach, and only then picks the next
one. An enemy building in sight still comes first.

Agree on fair play with the other bots' authors before a match; the engine does not
enforce it.

## 11. Determinism

Every machine in a network match runs the bot in step, so the bot must reach the same
decisions from the same game everywhere:

- No clock and no outside randomness exist in a module. Use `frame()` for time and
  `random(lo, hi)` for chance. Each bot has its own random stream, so its draws never
  change the game's or another bot's.
- Keep state in module memory (statics). It is saved with the match, restored on load and
  hashed in the online sync check.
- Floats work and are made the same everywhere, but integers are simpler for game values.
- Never depend on anything outside the game: a bot that differs between machines desyncs
  the match.

## 12. Logs

`log(text)` writes a line to the game's log file (`logs/ra2.log` in the VERA20K folder)
and shows it in the chat list. Every line a bot shows names it, for example
`first-bot.wasm (seat 2): frame 1785: attack with 6 at 40,80`, so no bot can pass its
words off as the game's or another bot's. The game shows 8 module lines a frame at most,
shared by every module; the log file keeps them all, as `Bot(1): ...` (the seat's row
from 0).

`core::fmt` pulls in code the engine does not load, so the complete code builds lines
with a small `Line` helper instead of `format!`.

When a bot traps or runs out of budget, it stops on every machine at the same frame.
Everyone is told which bot stopped, on which seat, and why. The game's AI then takes
over its house, with the base, units and money the bot left, and plays it to the end of
the match, so a match between bots always finishes. What the bot had queued is cancelled
and refunded. The house stays the bot's seat: no
other module can claim it. A tournament that counts a stop as a loss reads it from that
notice.

## 13. Test it: headless and from `spawn.ini`

**Headless.** `vera20k-play` plays a skirmish with no window
([its README](../../../src/play_cli/README.md)). Build it from the VERA20K source, put
both bots in one folder, and let opponents 1 and 2 be the bots while you watch:

```sh
vera20k-play --map Dustbowl.mmx --opponents 2 --spectate \
  --bot 1=bots/first-bot.wasm --bot 2=bots/rival.wasm --max-ticks 40000
```

Send `{"cmd":"tick","ticks":4096}` lines on standard input; the last answer is
`finished` with `match_ended` when one bot is left. Two runs with the same seed give the
same `state_hash`. If they do not, the bot is not deterministic.

**Many matches, with a report.** `sim-bench` plays a whole skirmish with no window and no
input, as fast as the machine allows, which suits evaluations and regression tests. Its
`--bot N=FILE` puts a bot on computer house N (from 1), and repeats for more seats; every
bot file must be in one folder, as for `vera20k-play`. Build it optimized from the VERA20K
source; it reads the game files from `--ra2-dir` or `RA2_DIR`:

```sh
python3 -m tools.cargo_run -- build --profile fast -p vera20k-core --bin sim-bench
sim_bench="$(python3 -m tools.cargo_run --resolve sim-bench --profile fast)"
"$sim_bench" --map amazon.mmx --scenario skirmish --computers 2 \
  --bot 1=bots/first-bot.wasm --seed 1 --ticks 3000
```

Here computer 2 plays the game's AI; add `--bot 2=bots/rival.wasm` for bot against
bot. For whole matches add `--watchers 1`, which ends the run when the match is decided,
and a larger `--ticks` such as 40000. The seat's `--difficulty`
chooses the AI that takes over if the bot stops. Every log line comes out as
`module_log tick=N ...` after its frame, so none is lost unless one frame logs more than
256 lines, and each bot seat ends the run with two lines:

```text
bot seat=1 house=Computer1 launch_seat=2 file=first-bot.wasm sha256=<64 hex digits> stopped=no stop_tick=- frames=3000 ops_p50=67 ops_p99=1550 ops_max=15786 domains=0xf domains_seen=0xf reason=-
bot_audit seat=1 add_money=0 add_money_credits=0 ignore_prerequisites=0 instant_production=0 ignore_prerequisites_end=0 instant_production_end=0x0
```

- `bot`: the file and its SHA-256; whether the bot stopped, the frame it stopped in and
  why (a JSON string; `-` while it plays); how many frames it played; the operations its
  `on_frame` used (median, 99th percentile and most, of the 500,000 a frame); and its
  house's `ControlDomains` at the end and over the whole run. `launch_seat` is the seat
  number the game's notices and log lines use.
- `bot_audit`: how often the bot gave its house money (`AddMoney`, and the credits it
  asked for in all) and switched `IgnorePrerequisites` or `InstantProduction` on, and
  those two settings at the end. Bots that compete for a result should all read zero here, or agree on the
  same help.

Its `final_hash` line is the match's state hash: two runs with the same seed and bots
print the same one.

**From `spawn.ini`.** A launcher seats bots with `[HouseBots]` and the SHA-256 of each
file in `[HouseBotDigests]` ([External launches](../spawn.md#bot-seats)). The files go in
the player's Bots folder:

```ini
[HouseBots]
Multi2=first-bot.wasm
Multi3=rival.wasm
[HouseBotDigests]
Multi2=<64 hex digits>
Multi3=<64 hex digits>
```

Compute a digest with:

| System | Command |
| --- | --- |
| macOS | `shasum -a 256 first-bot.wasm` |
| Linux | `sha256sum first-bot.wasm` |
| Windows (PowerShell) | `Get-FileHash -Algorithm SHA256 first-bot.wasm` |

Upper- or lower-case digits both work. `vera20k --probe` also lists the Bots folder with
each file's digest (`bots`).

## 14. What a bot may not do

These return `Refused` for a bot:

| Call | Refused |
| --- | --- |
| `order` | Any house but its own |
| `set` | Every property except `ControlDomains`, `IgnorePrerequisites` and `InstantProduction` on its own house, `Mission` on its own units and `Enabled` on its own triggers |
| `action` | Every action except `AddMoney` on its own house |
| `modify`, `unmodify`, `var_set`, `rules_set`, `send_notify` | Always |
| `trigger_create` | A trigger with an action other than `Module`, or with a decision |
| `trigger_remove`, `trigger_bind`, `trigger_unbind` | Another module's trigger |
| `ini_register` | Always |

A bot that exports `on_rules` or declares variables (`vera.vars`) is not seated, and the
match does not start. Every read is allowed. The full table is in the
[Rust SDK reference](rust-sdk.md#bots).

A bot may help its own house past what a player does, as the developer trainer helps a
player: `Action::add_money(me, amount)` gives it credits (a negative amount takes them; the
balance can go below zero),
`set(me, Prop::InstantProduction, kinds)` finishes its builds of those factory kinds at
once (each step still paid; bit 0 `Building` … bit 5 `Aircraft`) and
`set(me, Prop::IgnorePrerequisites, 1)` lets it build what its tech would not allow yet.
The game does not announce any of it, so agree on it before a match, as with the fair-play
rules of section 10. These calls are a bot's only bonuses: its house plays by a player's
economy at every difficulty, without the computer's opening money, virtual purifiers or
full sale refund.

## 15. The complete code

The whole bot, under 500 lines. It builds as shown in section 3, deploys, builds a power
plant, a barracks, a refinery and a war factory, trains infantry and tanks, and attacks
what it sees or scouts the starts. Set `GIVE_BACK_SUPER_WEAPONS` to `true` to try
section 8.

```rust
//! The bot tutorial's bot (docs/en/wasm-modules/bot-tutorial.md): it plays
//! the one computer seat the game gives it (RFC 0001 section 6j). It deploys
//! its MCV, builds a power plant, a barracks, a refinery and a war factory,
//! trains infantry and tanks, and attacks what its house can see, scouting
//! the start positions when it sees nothing.
#![no_std]

use core::sync::atomic::{AtomicI64, Ordering::Relaxed};

use vera20k_sdk::prelude::*;
use vera20k_sdk::{Global, NO_HANDLE, get, set};

// ------------------------------------------------------------ Constants

/// `Domain` bits of `ControlDomains` (appendix 8.3, enum 25).
const PRODUCTION: i64 = 1 << 0;
const FORCES: i64 = 1 << 1;
const ABILITIES: i64 = 1 << 2;
const SUPER_WEAPONS: i64 = 1 << 3;
const ALL_DOMAINS: i64 = PRODUCTION | FORCES | ABILITIES | SUPER_WEAPONS;

/// Set to `true` to let the game's own AI run the superweapons.
const GIVE_BACK_SUPER_WEAPONS: bool = false;

/// Units an attack waits for, and frames between attack orders.
const ATTACK_SIZE: usize = 6;
const ATTACK_EVERY: i64 = 450;
/// A scouted start counts as reached once a unit of the army is this many
/// cells from it; the army tries the next start only then, or after
/// `SCOUT_TIMEOUT` frames (a start it cannot reach).
const ARRIVED: i64 = 6;
const SCOUT_TIMEOUT: i64 = 3000;
/// `RefuseReason` "cannot place" (appendix 8.3, enum 26).
const REASON_CANNOT_PLACE: i64 = 7;
/// `Factory.<Kind>` indices `TakeProduct` takes.
const KIND_INFANTRY: i64 = 2;
const KIND_VEHICLE: i64 = 3;
/// The dispatch key of the bot's one trigger.
const ON_REFUSED: i32 = 1;

// --------------------------------------------------------------- Memory
// Module memory is saved with the match and hashed, so plain statics are
// safe state.

fn ld(a: &AtomicI64) -> i64 {
    a.load(Relaxed)
}

fn st(a: &AtomicI64, value: i64) {
    a.store(value, Relaxed)
}

/// The house the bot plays (`SeatHouse`), 0 until it is known.
static ME: AtomicI64 = AtomicI64::new(0);
/// The side's row in `SIDES`, -1 until the bot sees its MCV or yard.
static SIDE: AtomicI64 = AtomicI64::new(-1);
/// `OnMap`'s property ID, looked up by name.
static ON_MAP: AtomicI64 = AtomicI64::new(-1);
/// Visits so far: which job this visit does.
static VISITS: AtomicI64 = AtomicI64::new(0);
static DEPLOY_FRAME: AtomicI64 = AtomicI64::new(0);
static PLACE_FAILS: AtomicI64 = AtomicI64::new(0);
static ATTACK_FRAME: AtomicI64 = AtomicI64::new(0);
/// The start position the army scouts next.
static SCOUT: AtomicI64 = AtomicI64::new(0);
/// The start the army is scouting now (a `Cell`, 0 for none), and the frame
/// it was chosen.
static SCOUT_TARGET: AtomicI64 = AtomicI64::new(0);
static SCOUT_SINCE: AtomicI64 = AtomicI64::new(0);

fn me() -> House {
    House(ld(&ME))
}

fn on_map() -> Prop {
    Prop(ld(&ON_MAP) as i32)
}

// ---------------------------------------------------------------- Sides

struct Side {
    mcv: &'static str,
    yard: &'static str,
    /// Power plant, barracks, refinery, war factory.
    build: [&'static str; 4],
    infantry: &'static str,
    vehicle: &'static str,
}

const SIDES: [Side; 2] = [
    Side {
        mcv: "SMCV",
        yard: "NACNST",
        build: ["NAPOWR", "NAHAND", "NAREFN", "NAWEAP"],
        infantry: "E2",
        vehicle: "HTNK",
    },
    Side {
        mcv: "AMCV",
        yard: "GACNST",
        build: ["GAPOWR", "GAPILE", "GAREFN", "GAWEAP"],
        infantry: "E1",
        vehicle: "MTNK",
    },
];

const MCV: usize = 0;
const YARD: usize = 1;
const BUILD: usize = 2;
const BARRACKS: usize = BUILD + 1;
const WAR_FACTORY: usize = BUILD + 3;
const INFANTRY: usize = BUILD + 4;
const VEHICLE: usize = INFANTRY + 1;
const SLOTS: usize = VEHICLE + 1;

/// Type references by side and slot, looked up once.
static TYPES: [[AtomicI64; SLOTS]; 2] = [const { [const { AtomicI64::new(0) }; SLOTS] }; 2];

fn ty(slot: usize) -> TypeRef {
    let side = ld(&SIDE).max(0) as usize;
    TypeRef(ld(&TYPES[side][slot]))
}

// -------------------------------------------------------------- Searches

/// The first object of `ty` that `house` owns.
fn owned(house: House, ty: TypeRef) -> Techno {
    if ty.is_none() {
        return Techno(NO_HANDLE);
    }
    Techno(Find::objects().owned_by(house).of_type(ty).first())
}

/// The side whose MCV or yard `house` owns.
fn side_of(house: House) -> Option<usize> {
    (0..SIDES.len()).find(|&side| {
        let mcv = TypeRef(ld(&TYPES[side][MCV]));
        let yard = TypeRef(ld(&TYPES[side][YARD]));
        !owned(house, mcv).is_none() || !owned(house, yard).is_none()
    })
}

/// Whether a `building` of the bot's stands. `find` also lists the one the
/// building factory holds off the map, so only those on the map count.
fn standing(building: TypeRef) -> bool {
    !building.is_none()
        && Find::objects()
            .owned_by(me())
            .of_type(building)
            .where_prop(on_map(), Op::Eq, 1)
            .first()
            != NO_HANDLE
}

/// The bot's units of `ty` on the map, appended to `army` from `len`.
fn collect(ty: TypeRef, army: &mut [Techno], mut len: usize) -> usize {
    let mut find = Find::objects()
        .owned_by(me())
        .of_type(ty)
        .where_prop(on_map(), Op::Eq, 1);
    let mut page = [NO_HANDLE; 16];
    let mut after = 0;
    while len < army.len() {
        let Ok((count, next)) = find.page(&mut page, after) else {
            break;
        };
        for &unit in &page[..count] {
            if len < army.len() {
                army[len] = Techno(unit);
                len += 1;
            }
        }
        if next == 0 {
            break;
        }
        after = next;
    }
    len
}

fn distance2(a: Cell, b: Cell) -> i64 {
    let dx = i64::from(a.x()) - i64::from(b.x());
    let dy = i64::from(a.y()) - i64::from(b.y());
    dx * dx + dy * dy
}

// ----------------------------------------------------------------- Start

fn start() {
    for (side, names) in SIDES.iter().enumerate() {
        let mut all = [""; SLOTS];
        all[MCV] = names.mcv;
        all[YARD] = names.yard;
        all[BUILD..BUILD + 4].copy_from_slice(&names.build);
        all[INFANTRY] = names.infantry;
        all[VEHICLE] = names.vehicle;
        for (slot, name) in all.iter().enumerate() {
            if let Ok(found) = TypeRef::techno_type(name) {
                st(&TYPES[side][slot], found.0);
            }
        }
    }
    st(&ON_MAP, Prop::named("OnMap").map_or(-1, |p| i64::from(p.0)));
    // The house this bot plays.
    let seat = Prop::named("SeatHouse").and_then(|prop| get(Global, prop));
    let Ok(house) = seat.map(House) else {
        log("no seat: this module is not a bot here");
        return;
    };
    if house.is_none() {
        log("no seat: this module is not a bot here");
        return;
    }
    st(&ME, house.0);
    let domains = get(house, Prop::ControlDomains).unwrap_or(0);
    Line::new()
        .text("seated on house ")
        .num(get(house, Prop::Index).unwrap_or(-1))
        .text(", domains ")
        .num(domains)
        .log();
    if GIVE_BACK_SUPER_WEAPONS {
        // The game's own AI chooses and fires the superweapons from now on.
        let _ = set(house, Prop::ControlDomains, ALL_DOMAINS & !SUPER_WEAPONS);
    }
    let _ = Trigger::on(Event::ORDER_REFUSED).enqueue(ON_REFUSED).done();
}

fn on_refused(r: &EventRecord) {
    if r.house == ld(&ME)
        && r.value == Command::PlaceReadyBuilding as i64
        && r.value2 == REASON_CANNOT_PLACE
    {
        st(&PLACE_FAILS, ld(&PLACE_FAILS) + 1);
    }
}

// ---------------------------------------------------------------- Frames

/// Every 15 frames: one job a visit, so no visit does all the work.
fn tick() {
    let house = me();
    if house.is_none() || get(house, Prop::IsDefeated).unwrap_or(1) != 0 {
        return;
    }
    if ld(&SIDE) < 0 {
        match side_of(house) {
            Some(side) => st(&SIDE, side as i64),
            None => return,
        }
    }
    let yard = owned(house, ty(YARD));
    if yard.is_none() {
        deploy();
        return;
    }
    let Ok(yard_cell) = get(yard, Prop::Cell).map(Cell) else {
        return;
    };
    let visit = ld(&VISITS);
    st(&VISITS, visit + 1);
    match visit % 3 {
        0 => build(yard_cell),
        1 => train(),
        _ => attack(yard_cell),
    }
}

/// Deploys the MCV, once a second at most.
fn deploy() {
    let mcv = owned(me(), ty(MCV));
    let frame = i64::from(frame());
    if mcv.is_none() || frame - ld(&DEPLOY_FRAME) < 60 {
        return;
    }
    if me().order(&Order::deploy_mcv(&[mcv])).is_ok() {
        st(&DEPLOY_FRAME, frame);
    }
}

/// Places what the building factory finished, else queues the next missing
/// building of the build order.
fn build(yard_cell: Cell) {
    let house = me();
    if get(house, Prop::Factory_Building_Ready).unwrap_or(0) != 0 {
        let product = TypeRef(get(house, Prop::Factory_Building_Type).unwrap_or(0));
        place(product, yard_cell);
        return;
    }
    if get(house, Prop::Factory_Building_Queued).unwrap_or(0) != 0 {
        return;
    }
    if let Some(next) = (BUILD..BUILD + 4).map(ty).find(|&b| !b.is_none() && !standing(b)) {
        let _ = house.order(&Order::queue_production(next));
    }
}

/// Places `building` on a `Placeable` cell near the yard, further out after
/// each refused placement.
fn place(building: TypeRef, yard_cell: Cell) {
    let target = 20 + 12 * ld(&PLACE_FAILS).min(8);
    let mut find = Find::cells()
        .near(yard_cell, 12 * 256)
        .of_type(building)
        .seen_by(me())
        .where_prop(Prop::Placeable, Op::Eq, 1);
    let mut cells = [NO_HANDLE; 64];
    let mut best = NO_HANDLE;
    let mut best_score = i64::MAX;
    let mut after = 0;
    for _ in 0..8 {
        let Ok((count, next)) = find.page(&mut cells, after) else {
            break;
        };
        for &raw in &cells[..count] {
            let score = (distance2(Cell(raw), yard_cell) - target).abs();
            if score < best_score {
                best = raw;
                best_score = score;
            }
        }
        if next == 0 {
            break;
        }
        after = next;
    }
    if best != NO_HANDLE {
        let _ = me().order(&Order::place_ready_building(building, Cell(best)));
    }
}

/// Keeps a barracks and a war factory busy, and lets finished units out.
fn train() {
    let house = me();
    let lines = [
        (BARRACKS, INFANTRY, KIND_INFANTRY, Prop::Factory_Infantry_Queued, Prop::Factory_Infantry_Ready),
        (WAR_FACTORY, VEHICLE, KIND_VEHICLE, Prop::Factory_Vehicle_Queued, Prop::Factory_Vehicle_Ready),
    ];
    for (factory, unit, kind, queued, ready) in lines {
        if !standing(ty(factory)) {
            continue;
        }
        if get(house, ready).unwrap_or(0) != 0 {
            let _ = house.order(&Order::take_product(kind));
        }
        if get(house, queued).unwrap_or(0) < 2 {
            let _ = house.order(&Order::queue_production(ty(unit)));
        }
    }
}

/// Sends the army at the nearest enemy building the bot's house can see,
/// else at a start position to scout, once it is big enough.
fn attack(yard_cell: Cell) {
    let frame = i64::from(frame());
    let last = ld(&ATTACK_FRAME);
    if last != 0 && frame - last < ATTACK_EVERY {
        return;
    }
    let mut army = [Techno(NO_HANDLE); vera20k_sdk::ORDER_UNITS];
    let len = collect(ty(INFANTRY), &mut army, 0);
    let len = collect(ty(VEHICLE), &mut army, len);
    if len < ATTACK_SIZE {
        return;
    }
    let target = match visible_enemy(yard_cell) {
        Some(cell) => {
            // A building in sight comes first; scouting starts afresh once
            // no enemy building is in sight.
            st(&SCOUT_TARGET, 0);
            cell
        }
        None => match scout_target(&army[..len], yard_cell, frame) {
            Some(cell) => cell,
            None => return,
        },
    };
    if me().order(&Order::attack_move(&army[..len], target)).is_ok() {
        st(&ATTACK_FRAME, frame.max(1));
        Line::new()
            .text("frame ")
            .num(frame)
            .text(": attack with ")
            .num(len as i64)
            .text(" at ")
            .num(i64::from(target.x()))
            .text(",")
            .num(i64::from(target.y()))
            .log();
    }
}

/// The nearest building of another playing house that the bot's house sees
/// now (fair play: `Visible` for its own viewpoint).
fn visible_enemy(from: Cell) -> Option<Cell> {
    let mut houses = [NO_HANDLE; 32];
    let (count, _) = Find::houses().page(&mut houses, 0).ok()?;
    let mut best: Option<Cell> = None;
    for &raw in &houses[..count] {
        let other = House(raw);
        if raw == ld(&ME) || side_of(other).is_none() {
            continue;
        }
        let seen = Find::objects()
            .owned_by(other)
            .seen_by(me())
            .where_prop(Prop::Visible, Op::Eq, 1)
            .where_prop(Prop::Category, Op::Eq, Category::Building as i64)
            .first();
        if seen == NO_HANDLE {
            continue;
        }
        let Ok(cell) = get(Techno(seen), Prop::Cell).map(Cell) else {
            continue;
        };
        if best.is_none_or(|b| distance2(cell, from) < distance2(b, from)) {
            best = Some(cell);
        }
    }
    best
}

/// The start the army scouts: the same one until a unit of the army is
/// within `ARRIVED` cells of it, or `SCOUT_TIMEOUT` frames have passed, so
/// the army is not sent on before it gets there; then the next one.
fn scout_target(army: &[Techno], own: Cell, frame: i64) -> Option<Cell> {
    let current = ld(&SCOUT_TARGET);
    if current != 0 {
        let cell = Cell(current);
        let reached = army.iter().any(|&unit| {
            get(unit, Prop::Cell)
                .map(Cell)
                .is_ok_and(|at| distance2(at, cell) <= ARRIVED * ARRIVED)
        });
        if !reached && frame - ld(&SCOUT_SINCE) < SCOUT_TIMEOUT {
            return Some(cell);
        }
    }
    let next = next_start(own)?;
    st(&SCOUT_TARGET, next.0);
    st(&SCOUT_SINCE, frame);
    Some(next)
}

/// The next of the map's start positions (waypoints 0 to 7) away from the
/// bot's own yard: every player knows where the starts are.
fn next_start(own: Cell) -> Option<Cell> {
    for _ in 0..8 {
        let n = ld(&SCOUT) % 8;
        st(&SCOUT, n + 1);
        let Ok(cell) = get(Waypoint::number(n as u32), Prop::Cell).map(Cell) else {
            continue;
        };
        if distance2(cell, own) > 20 * 20 {
            return Some(cell);
        }
    }
    None
}

// ------------------------------------------------------------------ Text

/// A log line without an allocator (`core::fmt` pulls in code the engine
/// does not load).
struct Line {
    buf: [u8; 160],
    len: usize,
}

impl Line {
    fn new() -> Self {
        Self {
            buf: [0; 160],
            len: 0,
        }
    }

    fn text(mut self, text: &str) -> Self {
        let mut end = text.len().min(self.buf.len() - self.len);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        self.buf[self.len..self.len + end].copy_from_slice(&text.as_bytes()[..end]);
        self.len += end;
        self
    }

    fn num(self, value: i64) -> Self {
        let mut digits = [0u8; 20];
        let mut at = digits.len();
        let mut rest = value.unsigned_abs();
        loop {
            at -= 1;
            digits[at] = b'0' + (rest % 10) as u8;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        let line = if value < 0 { self.text("-") } else { self };
        line.text(core::str::from_utf8(&digits[at..]).unwrap_or("?"))
    }

    fn log(&self) {
        if let Ok(text) = core::str::from_utf8(&self.buf[..self.len]) {
            log(text);
        }
    }
}

vera20k_sdk::on_scenario_start!(start);
vera20k_sdk::on_frame!(every = 15, tick);
vera20k_sdk::on_events!(ON_REFUSED => on_refused);
```

### Ideas for a better bot

- Expand: a second refinery, more harvesters, a base defense.
- Group the army and retreat damaged units (`HealthPercent`).
- Use `Engage` to check that the army can hit a target before attacking it.
- Read the enemy's army with `Visible` and build what counters it.
