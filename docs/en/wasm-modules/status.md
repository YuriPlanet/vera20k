# Wasm extension modules: development status

The current checkpoint for implementing [RFC 0001](../rfcs/0001-wasm-extension-modules.md)
(API in the [appendix](../rfcs/0001-wasm-extension-modules-api.md)). Replace this file's
content as work lands; do not append a diary.

## Where the work is

- Repository: `YuriPlanet/vera20k`. Phase 1 (#5183), the control points (phase 2a,
  #5245) and the client modules (phase 2, `ui.wasm`, #5251) are all on `main`.
- Scope: RFC phase 1 (`rules.wasm`), then phase 2 (`ui.wasm`), then phase 3. Module authors can use the
  [Rust SDK](rust-sdk.md) or the [TypeScript SDK](ts-sdk.md).
- Feedback: the RFC draft PR
  [YuriPlanet/vera20k#4653](https://github.com/YuriPlanet/vera20k/pull/4653) carries
  two comments asking for review: the modding tutorial and the four playtest mods.

## Map of the code

| Piece | Where |
| --- | --- |
| Sandbox: load checks, budgets, delivery, saves of memory/globals, one `SimModule` over a runtime | `crates/wasm-ext/src/module.rs` |
| Load-time rewrite every runtime runs: basic-block metering, bulk-memory charges, weighted call depth, NaN canonicalization, float globals stored as integer bits, memory maximum capped at the limit, exported mutable globals | `crates/wasm-ext/src/instrument.rs` |
| The `vera:sim` imports, written once over a `Guest` view and linked into both runtimes. A new import is a function here plus one line in `for_each_import!`; neither runtime file changes | `crates/wasm-ext/src/host.rs` |
| Runtimes: Wasmtime (desktop), wasmi (standalone WASI tools), the browser's own WebAssembly engine through js-sys (browser) | `crates/wasm-ext/src/native.rs`, `crates/wasm-ext/src/browser.rs`; rewrite tests in `rewrite_tests.rs` |
| ABI types: import table, `Status`, `SimHost` trait, `PROPERTIES`, `Query`/`Clause` parsing | `crates/wasm-ext/abi/src/lib.rs` |
| Action kind names and numbers (stock 0..149, atomic from 1000), `lookup`/`name_of(ActionKind)` | `crates/wasm-ext/abi/src/action_kinds.rs` |
| `TriggerDef`/`EventDef`/`ActionDef` parsing, `EventRecord`, event and action numbers | `crates/wasm-ext/abi/src/triggers.rs` |
| Custom sections `vera.vars`, `vera.actions`, `vera.delivery` (one reader) | `crates/wasm-ext/src/sections.rs` |
| Sandbox tests with a fake host | `crates/wasm-ext/src/sandbox_tests.rs`, `trigger_tests.rs`, `sections_tests.rs` |
| Simulation side: slots, module phase, host (`Host` holds `&mut Simulation`, the overlay registry and the frame effects during a call), saves, hash, checksum | `src/sim/ext_modules/mod.rs`, `src/sim/ext_state/mod.rs`, tests in `ext_modules_tests.rs` and `ext_modules_trigger_tests.rs` (XMP03T4, retail) |
| Modifier store and the per-object cache the combat and movement owners read; house modifiers (`BuildTimeMultiplier`, 0.3.0) compose into `HouseState::module_build_time_factor`, read by `object_time_to_build` | `src/sim/ext_state/modifiers.rs` |
| Declared variables (`vera.vars` values, IDs from 1000) | `src/sim/ext_state/vars.rs` |
| Module triggers: raising events, clauses, firing, delivery | `src/sim/ext_modules/triggers.rs`; registry `src/sim/trigger_runtime/module_triggers.rs` |
| Event coverage: which kinds are raised (`events::raises`), event scopes, stock-event and poll glue | `src/sim/ext_modules/events.rs`; stock predicates shared with map triggers in `src/sim/trigger_runtime/events.rs` (`house_event_holds`, `near_waypoint`), glue in `trigger_runtime/module_events.rs` |
| Chain caps (depth 8, 256 chained firings per frame, deferred firings) | `src/sim/ext_modules/chains.rs` |
| Decisions: `on_decide`, `DecideRecord`, decision budget and random substreams | `src/sim/ext_modules/decide.rs`; constants `crates/wasm-ext/abi/src/decide.rs` |
| INI-declared triggers (`Wasm.Tags`, tag and trigger sections of the mod's `rulesmd.ini`) | `src/sim/ext_modules/ini_triggers.rs`; event names `crates/wasm-ext/abi/src/event_kinds.rs` |
| Property writes (`Health`, `Owner`, `Rank`, `Mission`, `Ammo`, `Online`) | `src/sim/ext_modules/writes.rs` |
| Object, type and global property reads beyond the basics; viewpoint reads (`read_in`) | `src/sim/ext_modules/props.rs` |
| Action state kept across frames: `AllowType` forbids, timed `Convert` reversions, the house production controls `IgnorePrerequisites` and `InstantProduction` (0.3.0), and attached micro routines (`AttachRoutine` 1043 / `DetachRoutine` 1044, 0.6.5) | `src/sim/ext_state/held.rs`, `src/sim/ext_state/routines.rs`; read in `production::can_build`, `production::step_factories` (`FactoryEdit::complete_now`, shared with the trainer), and stepped in `Simulation::step_ext_module_routines`; tests `ext_modules_production_tests.rs`, `src/sim/ext_modules/routine_tests.rs`, `routines::tests` |
| Live production rules (RFC 8, 0.3.0): `[General] BuildSpeed=` and `BuildTimeMultiplier=` written by `rules_set` during a match | `src/sim/production/live_rules.rs`, held in `ProductionState`, read by `time_to_build_inputs` and `type_build_time`; the write is the module host's `rules_set` in `src/sim/ext_modules/mod.rs` |
| INI registration (RFC 0001 section 6h): registered names, event IDs, string table | `src/sim/ext_state/ini_names.rs`; start records `ini_start.rs`; `RaiseEvent` in `actions.rs`; `Event=Wasm:`, `Wasm:name(target,text)` in `ini_triggers.rs`; tests `ext_modules_ini_register_tests.rs`, demo smoke `ini_demo_mods_reach_their_marks` |
| Modder guide | `docs/en/wasm-modules/guide.md` (Chinese: `docs/zh-CN/wasm-modules/guide.md`) |
| Tutorials | `docs/en/wasm-modules/rust-tutorial.md` (Rust simulation module), `docs/en/wasm-modules/rust-ui-tutorial.md` (Rust client module); `docs/zh-CN/wasm-modules/ts-tutorial.md` (TypeScript, Chinese) |
| Rust SDK reference | `docs/en/wasm-modules/rust-sdk.md` |
| The `action` import and trigger actions: `run_action` (atomic actions through their owners, stock actions mapped onto the map trigger executor) | `src/sim/ext_modules/actions.rs`; a stock action's executor input without a live trigger `src/sim/trigger_runtime/untriggered.rs` |
| House orders: `order` checks and queues per module slot; `take_due_orders` turns them into player commands | `src/sim/ext_modules/orders.rs`; executed by `Simulation::run_ext_module_orders` (`src/sim/world/command_schedule.rs`) from `run_network_command_tail` in `master_frame.rs` |
| Cell and global properties, `find` over cells | `src/sim/ext_modules/cells.rs` |
| House domain claims (RFC 6i): `ControlDomains`, the claim store, "mod AI" seats, `Simulation::module_claims` that the native AI asks | `src/sim/ext_state/claims.rs` (gates listed in its module doc); seats from `SkirmishLaunchSession::mod_ai_slots` in `initialize_skirmish_launch_houses`; tests `ext_modules_claim_tests.rs` |
| Bot seats (RFC 6j): `ModuleSource::Bot(seat)`, the bot's permissions (`Host::set`, `Host::action`, `order`, `trigger_create`, `order_mission`), `SeatHouse`, a stopped bot's house going to the native AI | `src/sim/ext_modules/mod.rs`; seats in the claim store (`HouseClaim::bot_seat`, `seat_bot_houses`) in `src/sim/ext_state/claims.rs`, called from `initialize_skirmish_launch_houses`; files and digests `src/skirmish_launch/bot_files.rs`, read by `PreparedExtModules::add_launch_bots`; launch `SkirmishLaunchSession::bot_seats` (`src/skirmish_launch/mod.rs`); spawn.ini `[HouseBots]` in `src/app/frontend/spawn_ini.rs`; Skirmish `SkirmishAiRowType::Bot` and `BotChoices` (`src/ui/skirmish_shell/state`); tests `src/headless_scenario/ext_module_tests/ext_modules_bot_tests.rs` |
| Superweapon references, properties and `find` over superweapons | `src/sim/ext_modules/supers.rs` |
| 6i reads: `Visible` (`Simulation::object_seen_by`, `techno_ai/common_body.rs`), `Engage` (`Simulation::engage_check`, `techno_ai/target_scan.rs`), factories (`FactoryRegistry::owner_view`, `production/factory.rs`); tests | `src/sim/ext_modules/props.rs`; `ext_modules_drive_tests.rs` |
| Rules stage: `[VeraWasm]` policy, `VeraMinVersion`, `PreparedExtModules` (the `ExtRulesHook`), `RulesHost` for `vera_init`/`on_rules`, `rules_get`/`rules_set` | `src/sim/ext_modules/rules.rs`; hook trait `ExtRulesHook` and the extra pass in `src/rules/native_processing.rs`; entry `NativeRulesProcessOwner::load_scenario_with_ext_rules` (`process_owner.rs`) |
| Build version and `version_serves` (mods and maps) | `src/util/version.rs` (`GAME_VERSION`) |
| Module phase hook | end of the Triggers arm in `src/sim/world/master_frame.rs` |
| State hash / MP checksum / save restore | `world_hash.rs`, `multiplayer_checksum.rs`, `snapshot/simulation_restore.rs` |
| Player notice when a module stops | `TriggerEffect::ExtModuleStopped`, handled in `src/app/match_runtime/sim_tick.rs` |
| Map embedding (`[VeraWasm]`, `[VeraWasmRulesPack]`) | `src/map/ext_module_pack.rs` |
| Loading | `headless_scenario.rs`, `app/loading/init.rs`: `PreparedExtModules::load` (mod folder `rules.wasm`, then map) before the rules load, `install_scenario_ext_modules` after the simulation exists |
| `asset wasm-check / wasm-embed / wasm-extract` | `src/asset_tools/verb_wasm.rs` |
| Rust SDK | `wasm-sdk/rust/vera20k-sdk` (no_std; `props.rs`, `vars.rs`, `triggers.rs`); examples `wasm-sdk/examples/rust/minimal-rules`, `modifier-vars`, `panic-triggers`, `actions-demo`, `orders-rules`, `decide-damage`; the tutorial's `tutorial-bounty`; playtest mods `playtest`, `veteran-fury`, `siege-doctrine`, `meteor-storm`, `trigger-lab` (these four split the API by area without overlap, see `docs/en/wasm-modules/guide.md`); the small game `muster-field` (with its `ui.wasm`); the benchmark `control-bench`; the house production control demo `house-control` (0.3.0, with its `ui.wasm`) |

Build an example: `cd wasm-sdk/examples/rust/<name> && cargo build --release` (its
`.cargo/config.toml` targets wasm32 with the allowlisted features). The engine tests
`a_rust_built_module_runs`, `a_rust_built_modifier_module_runs`,
`a_rust_built_trigger_module_receives_its_records`,
`a_rust_built_actions_module_runs`, `a_rust_built_orders_module_runs` and
`a_rust_built_decide_module_halves_damage` run them when `VERA20K_TEST_RULES_WASM`,
`VERA20K_TEST_MODIFIER_WASM`, `VERA20K_TEST_TRIGGERS_WASM`, `VERA20K_TEST_ACTIONS_WASM`,
`VERA20K_TEST_ORDERS_WASM` and `VERA20K_TEST_DECIDE_WASM` name the built `.wasm` files.
`playtest_modules_keep_running` plays 2000 frames of a Battle against one computer
house with each module that `VERA20K_TEST_PLAYTEST_WASM` lists (`:`-separated) and
checks it keeps running with no trigger refused; `--nocapture` prints the module logs.
These tests need `RA2_DIR` (the retail install) or they return early and pass
without running.
The benchmark mod `wasm-sdk/examples/rust/control-bench` reaches nearly every phase-1 control
point in one module (222 marks in a rules stage, four areas and a finale, all by
frame ~2900) and runs
through `control_bench_reaches_every_mark` (`VERA20K_TEST_CONTROL_BENCH` the built
module, `VERA20K_TEST_CONTROL_BENCH_FRAMES` the frames, 6000 by default;
the bench's `mod.ini`, `rulesmd.ini` and `map.ini` come from the nearest folder
above the module that holds a `mod.ini`): the test
makes a mod folder as a modder ships it (`rules.wasm`; the retail `rulesmd.ini`
with the bench's merged in, since a mod's `rulesmd.ini` replaces the game's;
`mod.ini`; `ControlBench.map`, XMP03T4 with the bench's `map.ini` TeamTypes) and
loads the Battle against one computer house through that mod
(`headless_scenario::load_with_mod_folder`), so `vera_init` and `on_rules` run
at the rules stage. The finale starts when the areas are done or at frame 4800.
It exercises `SuspendProduction`, vetoes then allows `Defeat`, and calls `EndFor`.
The test requires `DEMO-OK bench.all` and fails on any `BENCH-FAIL` or refusal.
It reports the failures and marks still missing. Its `README.zh-CN.md` lists what
it leaves out and why. The examples' `.cargo/config.toml` is ignored by the root
`.gitignore`; add a new one with `git add -f`.

Writing modules: `core::fmt` (`write!`, `format_args!`, `{:?}`) in a `no_std` module
pulls in an encoding the load checks refuse (`zero byte expected`); the examples
format numbers with a small `Line` builder instead. One `on_frame!` export per
module (merge timers into one function).

## Playtest setup

- Fast client: `python3 -m tools.cargo_run -- build --profile fast -p vera20k --bin
  vera20k --bin asset`, with `CARGO_TARGET_DIR` set to a build directory of your
  choice; the binaries land in `owned-worktrees/<sha256(worktree path)[:16]>/fast/`. Put a
  `VERA.INI` beside them (`[Paths] GameDir = "<retail install>"`), or the client
  finds no `ra2md.mix` and the mod fails to start. `cargo_run`'s cache retention
  deletes the namespaces of removed worktrees, binaries included.
- Mods go in the user data folder (`~/Library/Application Support/VERA20k/Mods/<Name>/`
  on macOS) as `mod.ini` plus `rules.wasm`; start with `vera20k --mod <Name>`. A mod
  that failed to start is skipped once on the next start (crash guard).
- Module `log` lines appear in the chat list (8 per frame) and in `logs/ra2.log`
  under target `ext_module`.

## Done (phase 1)

- Loading and validation, operation budgets, deterministic NaN, module random stream,
  disable-on-fault with an in-game notice, saves, state hash, MP checksum.
- Browser runtime (open question 1): the browser build runs modules with the
  browser's own WebAssembly engine (`WebAssembly.Module`/`Instance` through js-sys;
  imports are wasm-bindgen closures into the engine, `i64` as BigInt). Measured in
  headless Chrome on 2026-11-24 with 200,000-operation calls after the rewrite: per
  call 0.025 ms computation, 0.045 ms calls (fib), 0.22 ms host calls (`get`),
  against 0.9 / 2.4 / 0.4 ms for the wasmi 2 interpreter, which missed the 2 ms bar
  on calls in the browser. Standalone WASI tools use wasmi. All runtimes execute the same rewritten bytes
  (`instrument.rs`, RFC sections 3 and 4): each basic block is charged in full
  before it runs, one operation per original instruction; `memory.copy/fill/init`
  and `table.copy/init` add one per 8 bytes of length; each function adds 4 +
  parameters + declared locals to a depth counter capped at 8,192 slots (2,048
  frames: a Chrome Web Worker held about 10,500 empty frames, the main thread
  20,600); float results that may be NaN are replaced with the canonical NaN;
  mutable float globals live as integer bits, so JavaScript reads them exactly; the
  memory maximum is the module's limit, so `memory.grow` fails at the same size.
  Wasmtime's fuel and Cranelift's NaN canonicalization are off. The instance is a
  JavaScript object of the main thread, so a browser match with modules never lends
  ticks to the simulation worker. Module memory is copied page by page for the
  digests. Played together on 2026-11-24: a desktop client (`--no-default-features
  --features wasm-net`, the build a browser package matches) and a browser page in
  one relay match with VeteranFury and with MeteorStorm (`tools/spawn/run.sh browser`,
  `BROWSERS=1 MOD=…`, one AI), 5,091 frames each, no desync, the page's module log
  equal to the desktop's.
- Map embedding, mod-folder `rules.wasm`, `asset` verbs.
- Imports: `frame`, `random`, `log`, `has_kind`, `lookup`, `name_of`, `get`,
  `get_many`, `set`, `modify`, `unmodify`, `var_get`, `var_set`, `find`, `action`,
  `trigger_create/remove/bind/unbind`, `rules_get`, `rules_set`, `order`; exports
  `on_events` and `on_rules`.
- `action` and trigger actions share one entry, `run_action`. Atomic actions:
  `LaunchSuperWeapon` (Fire_SW `0x004FAE50`), `Remove`, `Kill`, `Damage`,
  `CreateObject`, `ClearTarget` (Assign_Target `0x006FCDB0`), `AddMoney`, `SetOwner`
  (ChangeOwner), `SetVar` (the `var_set` writer), `DetonateWarhead` (Apply_area_damage
  `0x00489280`), `EndFor`, `Log`. Stock actions 0..149 run through
  TActionClass::Execute `0x006DD8B0` with no live trigger, operands mapped as
  `TActionClass::Read` stores them (table in `actions.rs`). `has_kind(Action)` answers
  what runs; invalid parameters disable the module.
- One host path: `on_frame`, `on_scenario_start`, `vera_init` and `on_events`
  delivery all run through `Simulation::with_ext_module` with the full `Host`
  (registry, frame effects, the slot's order queue and the merged rules text);
  event sites reach the same function for clause reads and immediate actions. The
  one exception is a module that exports `on_rules`: its `vera_init` and `on_rules`
  run on the rules stage's `RulesHost` (below). `has_kind` and the rules-backed
  name kinds are shared by both hosts.
- Rules access and `on_rules` (RFC 8): the loader builds `PreparedExtModules` (both
  modules loaded, policy read) before the scenario rules load and hands it to
  `load_scenario_with_ext_rules` as the `ExtRulesHook`. The mod's modules run after
  `RULESMD.INI`, `LANGRULE.INI` and the mode layer, the map's after the map layer
  (both inside the Scenario layer of `RulesLayerStack::process_internal`). Only a
  module exporting `on_rules` runs there: `vera_init` once, then `on_rules`, which
  sees the rules processed so far (`get` on type references, `rules_get` on the merged
  text plus its own writes). `rules_set` collects INI text that the rules owner
  processes as one more pass (native readers, clamps, postprocessing); the writes are
  folded into the rules content hash only when there are any. A fault refuses the
  scenario (`RulesError::ExtModule`). Initialization there resolves rules type names,
  declared variables (IDs as the match numbers them) and `has_kind`. Modules without
  `on_rules` still run `vera_init` at install, after every module's variables are
  declared. In the match, `rules_get` reads the merged rules text and `rules_set`
  answers `Refused` (empty allowlist).
- House orders (6g): `order` for a computer house that is not defeated and not the
  local player's; the command table (appendix 8.3) checks target and value kinds,
  units must be object references, at most 256 orders and 4096 unit entries per module
  per frame. Orders queue in the module's slot (saved, hashed, cleared when the module
  stops) and execute in the next frame's command step, after the player commands
  (`run_ext_module_orders` in `run_network_command_tail`), as the player commands the
  house's player would send, through the same receiver (`apply_one_due_command`).
  Units that died or changed owner drop out; a defeated house's orders are dropped.
  Orders never enter the network stream. Every command of the table but `EjectBunker`
  runs: `Guard` with a cell is the area-guard click, `Harvest` the harvest click,
  `Enter` the entry click's MEGAMISSION (Eaten at a Grinder), `SuspendProduction`
  SUSPEND for the type's production category, `TakeProduct` the mobile PLACE of the
  factory kind (Infantry, Vehicle, Naval, Aircraft). `PlanWaypoint`, `PlanConnect` and
  `PlanCommit` (RFC 0.6.2) are the house's player's Planning Mode records, built in
  `sim::world::planning::encode_house_planning_record` with the house's own command
  source and run by the PlanMgr receiver: a waypoint is the MEGAMISSION of the command in
  `value` with planning flag 1 and the target as NavComAux, one per unit; a connect is
  the 0x2A click on a planned waypoint (a loop on the unit's own path), gated at
  execution by 63AC70 and widened by 0x0063AD50 (`Simulation::house_connect_group`);
  a commit the 0x2B of leaving Planning Mode. `order` also asks Planning Mode's press
  checks over the house's listed units (no building, no Aircraft without
  `ExtendedAircraftMissions`) and, for a waypoint, the homogeneous selection and the
  planner's capacity. They answer `Unsupported` under custom control grants, for a
  shared house with no source of its own, and from `client_send_order`. With modules
  loaded, Execute_DoList also runs a computer house's plan dispatches (planning flag 2,
  generated on every machine and never received; `DoListHost::admits_ineligible`),
  which natively only player houses get. A module order is its house's own
  sender (`CommandSender::HouseOrder`): custom control grants do not refuse its
  house-wide commands, and its `QueueProduction` asks the prerequisites the house's
  player would be asked (`production::buildable_by_player`).
- Order results (6i): `Commanded` (1016, object) on each actor of a command the
  receiver applied, `value` the 8.3 number, `other`/`cell` the target, `value2` a serial
  shared by one module order or by consecutive same-target commands of one house (a
  click); `OrderRefused` (1043, global) for a refused command, once per actor or once
  with subject 0 and `id` the type for a house-wide command, `house` the issuer, `value2`
  the `RefuseReason`. A command applied with no actor subjects also raises the local
  provisional `OrderSucceeded` (1056, global, not an RFC-frozen number) once: subject
  0, `house` the issuer, `value` the command, `other`/`cell` the target, `value2` the
  same serial as `Commanded`, and `id` the issuer (`Player` 0 or `SimModule` 2). Only a
  `StandardPlayer` seat can listen to it; other modules get `Unsupported`.
  Actor commands keep per-actor `Commanded` and never raise it, and a refusal raises
  only `OrderRefused`. All three are module-trigger events, not new client-forwarded
  `SimEvent` kinds, raised for player commands and module orders after the receiver
  in `apply_one_due_command`, and only when a module trigger listens. The
  receiver (`apply_command_with_overlays`) returns `Result<(), CommandRefusal>`:
  MEGAMISSION actor gate `Gone`, token gate `IllegalTarget`; `CommandAllowed` and
  `ProductionQueued` vetoes `Vetoed`; PRODUCE without a factory (or, for a module
  order, without the player's prerequisites) `Prerequisite`, a refused append or a busy
  building factory `QueueFull`; PLACE without a finished product `NotReady`, a refused
  placement or exit `CannotPlace`; a superweapon not granted `Prerequisite`, not charged
  `NotReady`; every other refusal `Other`, read as `Gone` when its actor is no longer
  alive.
- Mod policy (`[VeraWasm]` in the mod's own `rulesmd.ini`): `Budget`, `MapBudget`
  (clamped to 1..=200000 operations: the most one call may use, and the frame's
  use past which no more event batches start), `MapWasm=no` refusing maps with
  modules, `MapUI`, `Api`. A map's `[Basic] VeraMinVersion=` above this build refuses
  the map with a message; `version_serves` moved to `util::version` and serves mods
  and maps.
- Modifiers: Add/Multiply/Override with duration, source, group (same origin, object
  and group replaces) and origin; expiry at the start of the module phase; saved,
  hashed, dropped with their object; `get` reads the effective value; modifier
  properties (7.3) and `find` scope `Modifiers`. Wired: `FirepowerMultiplier`
  (FireAt's Phobos firepower stage `0x006FE352`, also EstimateDamage and bullet
  init), `ArmorMultiplier` (Phobos receive armor divide `0x00701966`, also
  EstimateDamage), `SpeedMultiplier` (Phobos GetCurrentSpeed stage `0x4DB218`). Each
  composes onto the Phobos AttachEffect product; without modifiers the owners
  compute what they did before.
- Variables: `vera.vars` parsed and checked at load; global, house and object scope
  with defaults; wrong scope disables the module; `lookup(Variable)` with `mod.`/`map.`;
  object values go with their object; saved and hashed; `find` variable clauses on the
  candidate; trigger `Where` variable clauses (Global/Subject/Other/House target,
  checked against the declared scope at `trigger_create`) and the immediate `SetVar`
  action (object scope writes the action's target object, house scope the house
  target, global ignores the target) read and write declared variables through
  `VarStore`, the write through the host's `var_set`.
- Writes through owners: `Health` (no kill credit; 0 or less refused), `Owner`
  (ChangeOwner, as the stock change-house action), `Rank` (SetRookie/Veteran/Elite).
- Runtime triggers: each module may register up to 256 triggers and 16 object
  polling events across those triggers. Creating a trigger beyond either limit
  returns `Refused`. Removing a trigger frees capacity. The trigger runtime
  saves and validates the registry and includes it in hashes and checksums
  when populated. It removes object-bound state when the object leaves play. Events `TakeDamage` (after the Strength write, Object5F5390), `Killed` (end
  of a terminal `record_the_kill`, Techno702D40), `Fire` (after a FireAt that launched
  its bullet, Techno6FDD50), `Timer` (start of the module phase). Object and TechnoType
  bindings; filter clauses on Subject/Other/House properties and variables; immediate
  actions are every kind `run_action` implements, with the trigger house for house 0
  (`trigger_create` checks the kind and SetVar's scope); `Module` actions queue 112-byte `EventRecord`s delivered to
  `on_events` in subject order, at most 16 a call. Each call has the whole
  budget. The first call of a frame always starts, and another starts while the frame's use is below it. Delivery drops records for
  disabled or removed triggers and stops when the game ends. After up to 1024
  records are delivered, a backlog beyond 16384 records stops the module. Enqueueing a record beyond the 17408 pending
  records limit also stops the module before further delivery
  (`Fault::Backlog`). Trigger `Enabled`/`House`/`Repeat` via `get`/`set`.
- Custom sections: `vera.vars`, `vera.actions` and `vera.delivery` are read and
  checked at load by one parser; `lookup(ModuleAction)` answers from `vera.actions`.
- Readable properties: objects `Type`, `Owner`, `Category`, `Health`, `Strength`,
  `HealthPercent`, `X`, `Y`, `Z`, `Cell`, `Rank`, the three wired multipliers; houses
  `Index`, `Money`, `PowerOutput`, `PowerDrain`, `LowPower`, `IsDefeated`, `IsHuman`;
  TechnoType `Strength`, `Cost`; cells (by cell or waypoint reference) `LandType`,
  `Height`, `Overlay`, `Ore` (Get_Tiberium_Value `0x00485020`), `Waypoint` (the
  lowest waypoint on the cell, from `ScenarioSession::waypoint_at`'s index of the
  waypoint table, one lookup a read), `Cell` (the cell's own reference, so a
  waypoint reference reads its cell), `CellTag`; global `Frame`, `PlayerCount`,
  `GameSpeed`.
- `lookup`/`name_of`: TechnoType, Weapon, Warhead, SuperWeapon, Country, TeamType,
  Variable, ModuleAction, Property, ActionKind. `find`: Objects, Houses, Cells (cell
  index order, map, circle or rectangle), Modifiers. An area's centre may be a cell
  or a waypoint reference (`Reader::area_cell`; `NotFound` for a waypoint the map
  does not set).
- One reference decoder (`decode_ref`): waypoints (kind 3) and the global reference
  (kind 4, payload 0) decode there; `run_action` uses it too.
- Rust SDK: raw bindings for every import, wrappers for the above (`Order` and
  `House::order`, `Rules::get/set`, `Global`, `Cell` properties, `Find::cells`,
  `TypeRef::super_weapon`), export macros including `on_rules!`,
  `Prop::<Name>` constants for every property (a wasm-ext test checks them against
  `PROPERTIES`), `Modifier`, `vars!`, the `Trigger` builder, `ActionDef`
  constructors, event views, `on_events!` and `named_actions!`, one `Action` function
  per implemented atomic kind (`Action::*` holds the kind numbers `ActionDef` uses).

- Event coverage for module triggers: stock object events 1, 4, 6, 7, 29, 34, 35,
  38..44, 48, 49 (object Tag funnel `0x006E53A0`); cell events 25, 26, 31 (cell binding; 31 since 0.6.0);
  stock house events 5, 8..12, 15..22, 30, 32, 52, 55..58 (polled every 8th frame) and
  logic events 13, 14, 27, 28, 36, 37, 45..47, 60, 61 (every frame), all through the
  stock predicates map triggers use. New events `Birth` (RecordLastBuilt `0x004FB6B0`),
  `TransportEntered`/`PassengerAdded` (AddPassenger `0x00710670`), `HouseTransferred`
  (ChangeOwner `0x007014A0`), `SuperWeaponLaunched` (SuperClass::Launch `0x006CC390`);
  polls `PropertyPoll`, `VariablePoll` (a variable write restarts its timers, stock and
  declared). Weapon/warhead type bindings (`Fire`), cell bindings; `Killed` carries the
  lethal warhead.
- Chains (open question 17): a firing raised by a module trigger's own actions nests
  at most 8 deep and 256 times per frame; past that it waits, with its record, for the
  next module phase (saved, hashed); more than 4096 waiting stops the module.
- Decisions (6f, open question 10): `TakeDamage` final damage (Object5F5390, before the
  Strength write), `ProductionQueued` (Begin_Production `0x004FA350`, Factory_AI start)
  and `Defeat` (house defeat gate before Blowup_All `0x004FC6D0`). `on_decide` runs
  synchronously, mod links then map links; every write import disables the module;
  20,000 operations per call from a pool of half the frame budget
  (`ProductionAllowed` from the frame budget, keeping its last refusal when that
  is used up; `Defeat` from a quarter of its own, vetoing when that is used up); `random` uses a substream of
  (seed, source, frame, subject, kind) and leaves the main stream. A decision raised
  inside a module call can ask the other module while its pool lasts.
- INI triggers: the mod's `rulesmd.ini` `Wasm.Tags` on TechnoTypes, tag sections and
  trigger sections (`Event`, `Where`, `Action` as `Wasm:name` or `name(target,…)`,
  `Decide=Wasm:name`, `House`, `Difficulty`, `Repeat`) become module triggers through
  `trigger_create`'s path, bound to the tagged types, saved with the registry. A
  mistake refuses the match with the section and key named.
- More atomic actions through their owners: `Heal`, `SetMission` (the player's
  MEGAMISSION order), `SpawnAnim` (stock 41's owner) and `DetonateWeapon` (a full detonation) at a cell,
  `AddExperience`, `AddAmmo`, `Teleport`, `ClearDisguise`, `ClearMindControl`,
  `Convert`, `SetScore`, `AddScore`; `SetProperty`, `Modify`, `RemoveModifiers` route
  to the `set` and modifier owners. Writes `Mission`, `Ammo`, `Online`. Trigger
  actions keep their text (`Log`, stock text actions). The MP checksum covers
  modifiers and declared variables.
- Rules registries: warheads and projectiles are numbered in a fixed order
  (`[Warheads]` order; projectiles in weapon order). Their HashSet order differed per
  process, so a module's Warhead ID did too.

- Phase-1 finish:
  - Events: Ares events 62..86 when Ares is on (TEventExt::HasOccured `1004F7A0`),
    stock 23 and 50, `AttackedBy`, `FatalDamage`, `TransportExited`,
    `PassengerRemoved`, `ModifierStart`/`Stacks`/`Expire`; polls `HousePowerPoll`,
    `ModifierCountPoll`, `DistancePoll`; projectile type bindings; `Timer` together
    with object events; `Birth` for reinforcements, Chrono reinforcements and
    trigger-made objects; `HouseTransferred` value 1 for mind control.
  - Decisions: `ProductionAllowed` (CanBuild `0x004F7870`, asked once per frame) and
    `CommandAllowed` (EventClass::Execute `0x004C6CB0`, every player command, module
    order and `SetMission`). A decision inside module A's call still asks module B's
    links.
  - Actions: `FireWeapon` (GetFireError `0x006FC0B0`, then the direct fire visit),
    `AttachAnim` (as team script 51), `AllowType` (checked in CanBuild),
    `AddPassenger`, timed `Convert`. Modifiers wired for ROF, weapon range
    (multiplier and extra), crit (Phobos builds), `Unkillable` (Phobos builds),
    `Cloakable`, `ForceDecloak`, `DisableWeapons`, `ImmunityFlags` (preview, see
    `ext_state/modifiers.rs`; the modifier `Stat::Immunity` changed the save
    layout).
  - Properties: most of 7.1 (layer, target, experience, storage, transport,
    passengers, disguise, moving, facings, armor, relation with a viewpoint), 7.6
    `Passable.<SpeedType>`, `Revealed`, `Placeable` (cells `find` with a type), 7.7
    TechnoType/Weapon/Warhead keys, 7.8 `Difficulty`, mission timer, ambient light,
    ion storm. `lookup`/`name_of` for Projectile, Anim, VoxelAnim, ParticleSystem.
  - INI: `Wasm.Tags` on weapon, warhead and projectile sections; names for anim and
    enum parameters; a match notice when a map sets `Wasm.Tags`; event names for the
    4.4 and 4.5 kinds.
  - Hash and checksum: module memory is digested per 64 KiB page and each page
    re-digested with XXH32 on frames where `page ≡ frame (mod 15)` (a new page
    counts at once, with digest 0 until its turn); the hash
    and checksum read the digests (RFC 4/15). Digests are saved.

- The `Seldom` size ceiling in `object_turn_lookup_tests.rs` is 680 bytes:
  sparse radio contacts, distributed-fire state, slave links, per-viewer sight
  clocks, particle links, airstrike state, passenger/drain state and
  building-only type facts leave room for the Wasm modifier cache pointer.

## Done (phase 1b: INI registration)

RFC 0001 section 6h (0.0.21): modules give
modders INI names.

- `ini_register` (import 24, `vera_init` only; elsewhere invalid) registers a key on
  a section kind (`IniSection` 0..6), a registry (list section) or a module event
  (object or global). Names 1..63 bytes of `[A-Za-z0-9._]`, unique per kind across
  mod and map (the later one gets `Refused`), `Vera.` refused, 4096 per module. Both
  init paths register: `RulesHost` (modules with `on_rules`, kept in
  `PreparedExtModules::ini` until install) and the install-time `Host`.
- Before each module's `on_scenario_start` the module phase delivers `IniEntry`
  (1041; each distinct entry of its registries, `args` the entry name, `value` its
  position) then `IniKey` (1042; each section of the key's kind with a non-empty
  value, `subject` its type reference, `args` the value) from the merged rules text,
  out of the one-time budget, outside the per-frame record limits.
- `ModuleEvent` (1040, `EventDef.id` the event ID) raised by atomic action
  `RaiseEvent` (1042; 1041 `ApplyEffect` reserved); INI `Event=Wasm:name` and
  `RaiseEvent(target,Name,value,value2)`. Object events go through the type and
  object bindings, global ones to every global trigger with them.
- Module actions carry `args` (parameter text as a string ID, interned once at
  `trigger_create` into the `Module` action's unused `value`) and `target`; INI
  `Wasm:name(target,text)`. Name kind 18 `String` reads string IDs, 24
  `ModuleEvent` looks events up.
- `EventRecord` is 120 bytes (`args` 108, `target` 112), `DecideRecord` 160; the SDK
  delivery area holds 8 records. Registrations and strings are saved
  (`SavedExtModules::ini`) and in the state hash and checksum.
- Demo mods, configured only in INI (`wasm-sdk/examples/rust/ini-shield`, `ini-aura`,
  `ini-counter`, `ini-academy`, each with `rulesmd.ini` and a Chinese README):
  `ini_demo_mods_reach_their_marks` plays 3000 frames with each (or the entry's
  optional fourth field) and checks its `DEMO-OK` marks when `VERA20K_TEST_INI_DEMOS`
  lists `module.wasm|rulesmd.ini|marks[|frames]` entries (`;`-separated): shield
  `entry,key,absorb,broken,restore`, aura `entry,key,apply,event,action`, counter
  `entry,count,reward,event`, academy `entry,key,enter,promote,event,action`. All
  pass (2026-11-24). Known gaps they found: `CreateObject` cannot target a factory
  (rewards appear beside it), INI triggers cannot hear a global module event (only
  code triggers), no stock evict action (the academy unloads by mission).
- Rust SDK: `ini::{key, registry, event}`, `IniKeyRecord`, `IniEntryRecord`,
  `ModuleEventRecord`, `Trigger::on_module_event`, `Action::raise_event`,
  `ActionDef::module_with`, args helpers (`ini::split`, `ini::int`, `ini::ints`).

## Done (phase 1c: house domain claims)

RFC 0001 section 6i, the claim part (`OrderRefused`, the read properties and the
seat budgets are separate work).

- House property `ControlDomains` (`Domain` mask, appendix 8.3 enum 25): `get` reads
  it, `set` claims and releases. The value is the set of bits the writer holds on
  that house; bits outside `DOMAIN_ALL` are invalid; `Refused` for a human,
  defeated or local player's house and for a bit the other source holds; leaving a
  bit out releases only the writer's own. A stopped module releases all its bits.
  Saved (`SavedExtModules::claims`), hashed and in the checksum only while any claim
  exists. `ExtModules::claimed_seats(source)` counts a source's seats.
- "Mod AI" seats: `SkirmishLaunchSession::mod_ai_slots` (AI `raw_slot_index`
  values, left out of the launch JSON while empty) names the seats. The modules are
  installed before the launch houses exist, so `initialize_skirmish_launch_houses`
  calls `Simulation::seat_mod_ai_houses`, which claims all four bits for the mod
  module when the mod's `[VeraWasm] Controller=yes` (`WasmPolicy::controller`) and
  its module runs; otherwise the native AI keeps the seat and the log says so.
- Seat sight (RFC 0.4.1): every house a module claims keeps a player's sight map
  to the end of the match (a released house keeps the claim store's `SEAT_SIGHT`
  bit). `Houses::module_seats` mirrors the claim store
  (`claims::sync_module_seats`, called by every claim write and by the load; a
  release keeps every seat) and
  `shroud_refresh::fog_viewers` lists the seats after the players' maps, so the
  sight sources, gap generators, whole-map transitions (Spy Satellite) and the
  alliance walks write their maps as a player's (`walk_map_sight` gives a seat's
  own objects the Human arm on its map). `Simulation::admit_module_seat_sight`
  fills a map when a house becomes a seat during a match, and at the end of a
  load for each seat the save holds no map for (a save made before 0.4.1 with a
  claim; `admit_unmapped_module_seats`). A seat's map notifies
  nothing (`reveal_notifies_viewer`, the 120-frame edge pass): discovery and its
  Tags stay with the players' maps (`represented_player_maps`). Its walks
  (reveals, sight borders, the edge pass, whole-map transitions, fog of war,
  aircraft shroud probes) run inside `seat_map_walk`, a
  `SharedCellDummy::detach` run, so their off-map lookups leave the shared,
  saved Dummy cell where it would be without the seat. A hostile Gap Generator
  keeps a deposit for a seat's map as for a player's
  (`GapGeneratorRuntime::viewers`), so a seat also changes that building's
  hashed state (the `entities` owner), not only the fog. A seat's map no longer
  makes Paranoid's alliance walk visit every map (`any_notified_fog_client`),
  and a release (`release_viewers`) puts seats after the other maps.
  `computer_seat_map` (a seat that is not a represented player's map, the same on
  every peer online) also keeps a seat's drop-zone reveal and playfield See on
  its own map. Its planes are kept out of the object pass's
  deferred writes, since decisions may read them. A claim made inside the object
  pass (an atomic `SetProperty` at a safe point) seats the house at the pass's end
  (`settle_module_seats`), since the pass keeps its viewers. Offline, a seat's map
  notifies nothing even where a caller admits it as the notification viewer (fire
  disclosure, RevealToAll), and it takes its sight borders as a represented map does
  online. A house claimed during a match with a clear map (Spy Satellite, Reveal
  crate) takes the whole map. The scenario's first sight walk visits the seats.
  Residuals: trigger and script actions that reveal, shroud or grow the shroud for
  the player (trigger 16, 17, 31, 51, 101, the waypoint zone; script 35, 36), the
  timed shroud regrowth and the talk-bubble reveal reach only the players' maps;
  in a campaign under fog of war the regrowth does not treat a seat's own objects
  as its player's. Tests: `ext_modules_drive_tests.rs` (`a_seat_*`,
  `a_house_claimed_during_the_match_sees_at_once`,
  `an_old_save_with_a_claim_gives_the_seat_its_map_on_load`),
  `world/seat_sight_tests.rs`, `paranoid_skips_settled_maps_beside_a_seat_map`.
- Native AI gates (`Simulation::module_claims`, one emptiness check without
  claims):
  - `Production`: the chooser block of `HouseClass::Update`
    (`update_production_choices`), `Factory_AI`'s start of production
    (`factory_ai`), `AI_Manage_Build_Queue` and `Fire_Sale` in the strategy tick,
    the house AI's MCV deploy (`owner_builds_its_own_base`); a refused deploy falls
    back to Guard instead of Hunt (`finish_initial_attempt`), and a claim that newly
    covers `Production` turns an MCV the house AI already sent to Hunt into Guard
    (`mcv_deploy::yield_base_hunts`), so Mission_Hunt's deploy arm does not deploy it.
  - `Forces`: team creation and AI triggers (`update_team_creation`), the house's
    teams in `TeamClass::AI` (`team_ai`, the teams stand still), `All_To_Hunt` in the
    strategy tick, the regroup after an MCV deploys, `Mission_Capture`'s computer
    Hunt for a capturer or C4 unit with no target (`mission::capture`, so a
    `CaptureBuilding` or `PlantC4` order walks to its building), the base defense
    response (`combat::base_defense_response`, so the house's units keep their
    orders when its base is attacked), and the computer Hunt (a human house's
    Guard, Move or nothing instead) for a unit that calms down from berserk
    (`techno_ai::berserk_step`), the survivors, crew and passengers leaving a
    destroyed building or vehicle (`crew_survival`) and a vehicle its driver takes
    (Ares, `vehicle_theft`).
  - `Abilities`: the computer-only unit arms: the AI auto-deploy of `Deployer=`
    infantry, `Mission_Hunt`'s computer undeploy, the computer capture arm
    (engineer capture, spy infiltration, garrisoning).
  - `SuperWeapons`: `AI_TryFireSW` (`superweapon::ai_fire::try_fire`).
- With `Production` claimed (0.6.8), a module may use `UndeployBuilding`
  to pack up a computer-controlled Construction Yard on the map. The usual
  multiplayer, MCV redeployment and mind-control checks apply. VERA AI's
  own orders keep the normal computer restrictions. The scenario
  `a_bot_packs_up_its_construction_yard_as_a_player` covers both settings
  of the redeployment option.
- Residuals (also in `claims.rs`): the strategy tick's enemy search, anger and timer
  draw keep running; a building already in the yard when `Production` is claimed is
  still placed; the production mode still steps at exits; `Abilities` has no
  house-level entry (house AI ability orders mostly come through team scripts);
  ungarrisoning and other computer Hunt arms (paradrop and unit-delivery riders,
  Psychic Dominator minions, EMP recovery) are not gated; a claimed house's
  emptied team stays together until the claim ends. Computer-controlled units
  still cannot fire at targets protected by the Iron Curtain.
  The lobby does not offer "mod AI" yet (it must send `mod_ai_slots`; an older
  game refuses such a launch, `deny_unknown_fields`).
- Demo mod `wasm-sdk/examples/rust/ai-takeover` (`rulesmd.ini` with `Controller=yes`, Chinese
  README): claims every computer house and plays it through orders only (MCV deploy,
  a four-building order placed at `Placeable` cells, infantry and tanks let out with
  `TakeProduct`, `AttackMove` at the player's base), hearing `Commanded`,
  `OrderRefused` and `Birth`; it attacks once its war factory stands. Its
  `ini_demo_mods_reach_their_marks` marks, over 4500 frames (the refinery and war
  factory take about 1260 frames each):
  `claim,deploy,build,place,train,attack,order-rejected,native-idle,base|4500`; the
  house stands all four buildings by frame 2400 and attacks with 40 units. `find`
  also returns the product a factory holds (off the map), so the demo counts a
  building as standing only beyond the one the building factory holds. SDK:
  `Event::ORDER_REFUSED`, `Order::take_product`.

## Done (phase 1c: reads for driving a house)

RFC 0001 section 6i's read surface (claims and orders are separate work):

- Objects: `Destination` (NavCom, cell or object), `WeaponReady` (rearm timer run
  out), `Deployed` (`is_fully_deployed`), `UnderConstruction` (BState 0),
  `Parasite` (ParasiteEatingMe); `ControlGroup` answers `Unsupported` (client only);
  `Armor` was already readable. `OnMap` (0.4.3): IsAlive and not InLimbo, so a
  module tells a factory's product, a passenger or a garrison from what stands
  on the map (`find` over objects lists both).
- `Visible` checks the viewpoint house's sight, cloak detection and sensors.
  Under Fog of War, simulation modules use current sight. In skirmish, LAN
  and online matches, each player’s interface also includes the 25% bonus
  to mobile unit sight on explored ground. `Engage` returns an `EngageResult` after checking
  firing eligibility without range, the selected warhead's `Verses` against
  the target's armor, then range.
  `Query.viewpoint` may be an object: `Engage` reads for it, house viewpoint
  properties for its owner; filter clauses keep the trigger house. A clause on a
  "derived, high" property (`HIGH_COST_PROPERTIES`: `Engage`, `NearbyEnemyCount`,
  `TargetInRange`, `CanFireAtTarget`) costs `HIGH_CLAUSE_COST` (60) more per
  candidate.
- Houses: `Factory.<Kind>.Type/Progress/Ready/Queued` for the six kinds, from the
  House slot factory or, for a computer house, the first building-held one.
- Cells: `Zone.<MovementZone>` (MapClass::GetZoneID `0x0056D230`), `Obstructed`
  (a building in the cell, or a wall or impassable overlay).
- Bridges (0.6.0): object `OnBridge` (OnBridge `Object+0x8C`; a low bridge is ground,
  so 0 there), cell `BridgeDeck` (1 for the structural bit `0x100` of a high deck, 2
  for an ordinary low bridge overlay short of its collapsed caps, 0 otherwise; in
  `src/sim/ext_modules/cells.rs`), and stock event 31 for module triggers bound to a
  cell, raised after the map's CellTag at the collapse's per-cell span walk
  (`Simulation::dispatch_bridge_cell_tag_event`). A repair raises no event. Tests
  `src/headless_scenario/ext_module_tests/ext_modules_bridge_tests.rs`.
- Global `AutomationAllowed` reads 0 until the lobby offers the room switch.
- Superweapons: references (bit 46, house index and `[SuperWeaponTypes]` index),
  `Type`, `Owner`, `Ready`, `ChargePercent` (writing runs stock action 129), and
  `find` scope 8 `SuperWeapons` over granted Supers, by house then type.

## Done (phase 2a: RFC 0.0.21 gaps and unit control points, RFC 0.0.22)

Items 1 and 2 of the control-point plan:

- Gaps the RFC already promised: stock `SpiedBy` (2) and `ThievedBy` (3) for module
  triggers (module-only raises; no native site raises them on a Tag); `Birth` for
  deployed buildings, undeployed units, survivors, crew and Ares pilots; garrison
  `TransportExited`/`PassengerRemoved` (`value2` 1) on ejection and on removal inside;
  `FatalDamage` on deaths without a damage commit (every `record_the_kill` terminal
  caller with Strength left; a sale is no death); `DamageIncoming` (preview) at the
  Techno receiver's entry; `SpeedMultiplier` on Fly, Jumpjet and Rocket (module
  modifiers alone on their type speed); `Crushed` and `Detonated` (fired projectiles
  only).
- Control points (`ext_modules::control`): decision-only `FireAllowed`, `Retaliate`,
  `DestinationSet`, `CrushAllowed`, `HarvestCell`, `DeployAllowed` (preview, 1044..1050
  without 1048); delivered `TargetChanged`, `Deployed`, `Promoted`, `ExperienceGained`,
  `Cloaked`, `Decloaked`. No new saved state: every decision completes at its commit
  point and every event is raised there.
- `DeployAllowed` is asked before every deploy: an MCV's (after its placement test), a
  simple deployer's start, and every infantryman's Do_Action(Deploy). Mission_Unload
  asks before its forced Do_Action; the unforced requests
  (`deploy::infantry_request_deploy`: the pending deploy, the computer's automatic
  deploy, the Approach arm) wait as a note that the first caller holding the world
  asks about right after the call (the pending deploy once the stop that runs its
  callback has returned), so a unit's stop never calls a module. A refusal leaves a
  DeploysInto unit queueing Guard, a simple deployer's or infantryman's Unload ending
  in Guard without deploying, the others standing. Undeploys are not asked (RFC 4.5).
  Tests: the Control Bench's `movement.DeployInfantry`, `movement.DeployMcv`,
  `movement.DeployAllowed` (chopper).
- Deferred by the maintainer: `MissionChanged` (1048, tier `later`; no raise
  point: mission transitions are written from many callers without rules or frame
  effects). `has_kind` answers 0 for it (`ext_modules_control_tests.rs`).

## Provisional numbering (open question 5)

- Property IDs: section 7 names in first-appearance order, duplicates merged
  (`vera20k_wasm_ext::PROPERTIES`).
- New events from 1000 in appendix order, 4.3 then 4.4 then 4.5: `TakeDamage` =
  1000, `Killed` = 1004, `Fire` = 1005, `Birth` = 1011, `TransportEntered` = 1012,
  `PassengerAdded` = 1014, `HouseTransferred` = 1019, `Timer` = 1023,
  `SuperWeaponLaunched` = 1024, `Commanded` = 1016, `OrderRefused` = 1043;
  local provisional `OrderSucceeded` = 1056 (not RFC 100056; actor commands keep
  `Commanded` and do not raise it); polls 1026..1030 (`PropertyPoll`, `HousePowerPoll`,
  `ModifierCountPoll`, `DistancePoll`, `VariablePoll`); decision-only 1031..1036
  (`ProductionAllowed` 1031, `ProductionQueued` 1032, `Defeat` 1033, `CommandAllowed`
  1034, `Launch` 1035, `ProjectileFrame` 1036); unit-level decision-only events
  from 1060 (`IdleMission` 1060, RFC 100060; `MissionStep` 1062, RFC 100062;
  `MoveFrame` 1063, `PathFound` 1064 and `ApproachPoint` 1065, RFC
  100063..100065; no INI names yet);
  `HarvestCell` is
  1049 (RFC 100049), asked in every ore scan. Stock events keep 0..88. One name table: `crates/wasm-ext/abi/src/event_kinds.rs`.
- `Passable.<SpeedType>` properties are appended to `PROPERTIES` (IDs 173..180).
- Houses stay on the bit-47 reference: putting them on the shared creation counter
  would renumber every object in every game, modules or not (stock state hash, saves,
  replays), and would break the SDK's `const fn House::from_index`. Documented at
  `HOUSE_REF_BIT`.
- Atomic actions from 1000 in appendix 5.3 order (`ATOMIC_ACTIONS`): `LaunchSuperWeapon`
  = 1001, `Remove` = 1004, `Kill` = 1005, `Damage` = 1006, `CreateObject` = 1008,
  `ClearTarget` = 1011, `AddMoney` = 1015, `SetOwner` = 1017, `SetVar` = 1024,
  `DetonateWarhead` = 1026, `EndFor` = 1030, `Log` = 1033, `Module` = 1036; stock
  actions keep their numbers 0..149. A wasm-ext test checks the trigger constants
  against the table.
- TechnoType ID: position in the rules object registry; Weapon/Warhead ID: position
  in the rules' weapon/warhead registries (weapons in rules-processor order, warheads
  in `[Warheads]` order) (`RuleSet::weapon_index`/`warhead_index`);
  Country ID: `CountryIdx`; TeamType ID: map definition ordinal; superweapon ID:
  `[SuperWeaponTypes]` order; overlay ID: overlay type index; waypoint reference kind 3,
  global reference kind 4.
- References: object = entity `stable_id`; house = bit 47 over the house index (the RFC
  wants houses on the shared creation counter); superweapon = bit 46 over
  `(house index << 16) | [SuperWeaponTypes] index` (same reason; documented at
  `SUPER_REF_BIT`); trigger/modifier = bit 45 over `(frame << 16) | n`
  (`MODULE_HANDLE_BIT`, RFC 0001 0.5.1, kept off the object serial counter so passive
  watches do not renumber later objects); type `(1<<48)|(kind<<32)|id`;
  cell `(2<<48)|(x<<16)|y`; global `4<<48`.
- `Command` numbers (appendix 8.3) 0..25 as the SDK's `Command` lists them; the
  `Order` layout is a 24-byte header (kind, count, target, value) and the unit handles.
- Modifier and trigger handles: kind-0 handles from the module handle band
  (`MODULE_HANDLE_BIT`, `Simulation::allocate_module_handle`), never from the objects'
  shared creation counter.
- Variable IDs: 1000 on, mod module's declarations then the map's, in declaration order.

## Cost without modules (2026-11-24)

`sim-bench` release builds of 52857e028 (the engine before any extension
code: no `wasm-ext`, the same non-extension engine commits) and bad49319b (phase 1,
INI registration, 6i, browser runtime), no modules, retail Death.mmx, 5 interleaved
runs each. Every final state hash is identical: skirmish 9000 ticks
`9d2f3b9e068b45ec`, march 20000 units 150 ticks `fc907cef24f6b40f`, match 1800
ticks `89503a631feffc5c`. Mean frame time, median of 5 (without / with extension):
skirmish 0.61 / 0.60 ms, march 33.85 / 33.67 ms, match 31.74 / 31.42 ms; main-thread
CPU likewise (match 22.05 / 21.74 ms). The machine was loaded (load average 15 to 43)
but the runs were interleaved. Without modules the extension adds only emptiness
checks: `module_claims` (empty claim store), `module_listens` (empty kind list)
before `Commanded`, `OrderRefused`, garrison and other module events, the seat
budget loop over no slots.

## Remaining in phase 1

- RFC 0.0.21 section 6i: the simulation side is implemented (claims and native AI
  gates, "mod AI" seats, `Commanded`/`OrderRefused`, the command table, the read
  properties, budgets 500,000/100,000/`SeatBudget`, `[VERA] WasmBudget` as a personal
  rule, 8 MiB per "mod AI" seat). The client side (`SimEvent`, `AutomationAllowed`,
  the client order rate limit) came with phase 2 (below). Left: the lobby and launcher
  offering "mod AI" seats (`mod_ai_slots`); a random map's seats get no extra memory.

Phase 1 is complete as far as this engine has owners for the RFC's tables; what is
left is listed under residuals. Small follow-ups found by the playtest mods:

- Read the house property `IsCivilian` (`house_property` in `ext_modules/mod.rs`).
- An SDK helper that turns numbers into text without `core::fmt`.
- Build-dependent effects: `Unkillable` and the crit modifiers exist only in Phobos
  builds; a module cannot tell up front (raised on the RFC PR).

Before version 1 (RFC "Process"): phase 3 (a real mission with
modules, external modders, freeze), and the later items (peer calls,
`MissionChanged`).

## Done (control points, preview, RFC 0.0.23)

- Result areas in `on_decide` (`crates/wasm-ext/abi/src/decide.rs` `ResultArea`,
  `ProjectileSpec`, `PathSpec`, `ProjectileStep`; SDK views `FireDecision`,
  `LaunchDecision`, `ProjectileFrameDecision`).
- `Fire` decision form, the shot plan: `src/sim/combat/fire_plan.rs`, asked in
  `world_fire::emit_admitted_fire` before `BulletClass::Fire` (`0x006FF014`).
- `Launch` and `ProjectileFrame`, projectile references and properties (7.4),
  per-projectile module data and paths: `src/sim/ext_state/projectiles.rs`;
  `ProjectileStore::reaches_candidate_step`, `ModuleMotion` in
  `src/sim/projectile.rs`; asked from `combat::projectile_delivery::admit_fired_bullet`
  and `Simulation::visit_logic_bullet`. Tests `ext_modules_flight_tests.rs`.
- `FatalDamage` decision form, the death plan: `src/sim/combat/death_plan.rs`,
  read at the entry of `world_receiver::handle_death`; tests
  `ext_modules_death_tests.rs`. Bit 6 is Ares' TiberiumRemains (the engine has
  no wreck object): the death arm places the remains only from the plan
  (`Simulation::ares_leaves_tiberium_remains` is its native value); its
  round trip is tested in `death_plan.rs` (no Ares scene in the harness).
- `IdleMission`: `src/sim/ext_state/unit_ai.rs` (`HarvestCell` is in
  `control.rs`, its test with the idle one); the computer
  mission arms the 6i claims had missed are gated (`claims.rs` module doc);
  tests `ext_modules_unit_ai_tests.rs`.
- `MissionStep` (MIS-S3..S6, preview), the outcome of the Guard, Sticky, Area
  Guard, Hunt and Attack bodies of infantry and vehicles: a `MissionStepResult`
  (target, destination, mission to queue, delay) in the result area, asked in
  `mission_handlers::dispatch_foot_mission` after the body and before
  `MissionClass::AI`'s queue and timer write (`0x005B3060`), applied in
  `src/sim/ext_state/unit_ai.rs` through the class setters. The body runs in
  full first, so its scenario draws are unchanged (list 4.4); what else it did
  (shots, deploys, a mission queued on going idle) stands. No saved state.
  SDK `MissionStepDecision`; tests `ext_modules_unit_ai_tests.rs`.
- Movement (step 6): `MoveFrame` (result `MoveStep`), `Push` and `SetFacing`
  (atomic 1035, 1045) in `src/sim/ext_state/motion.rs`, raised from
  `Simulation::process_active_locomotor` (`world/object_turn.rs`, FootClass::AI's
  Process call `0x004DA877`) for Drive/Ship/Walk/Mech/Hover movers with no step in
  flight; pushes are saved and hashed (`ExtModules::motions`, save field
  `motions`); standing infantry stay awake while module movement is active
  (`world/idle_sleep.rs`). `PathFound` (result `PathCell`s) in
  `src/sim/ext_state/paths.rs`, asked in `movement/foot_path.rs`
  `search_foot_path` (Find_Path `0x004D3920`, before the copy at `0x004D3E82`);
  the path batch stays on (the decision is at the adoption, in the Foot's turn).
  SDK `MoveFrameDecision`, `PathFoundDecision`, `Action::push`,
  `Action::set_facing`. Tests `ext_modules_movement_tests.rs`.
- `ApproachPoint` (MOV-S18, preview, a cell reference): in
  `src/sim/ext_state/paths.rs` (`approach_point_ask`), asked in
  `movement/foot_approach.rs` `approach_foot_target` (FootClass::Approach_Target
  `0x004D5690`) once the ring search, a CloseRange= spot or a Jumpjet's first
  candidate chose the cell (`0x004D689A`), before the destination is set. The
  search and its spot draws run in full first. Not asked when the approach ends
  without a chosen cell. SDK `ApproachPointDecision`; test
  `ext_modules_movement_tests.rs`.
- `ROTMultiplier` (MOV-S14, preview), the body facing's turn rate:
  `src/sim/ext_state/modifiers.rs` (`ModifierStore::apply_rot`,
  `Simulation::set_body_rot`). Event-driven: written to the body's
  `FacingClass` when the object's modifiers change (start, replacement,
  removal, expiry, load) and at the engine's later type-rate writes (Ares
  conversion, Carryall drop, Phobos' Magnetron lift and landing); the turning
  code never reads modifiers. The native word is kept in the modifier store
  while the property holds (save field `native_rots`) and restored exactly.
  Tests in `ext_modules_movement_tests.rs` and `locomotor_lift_turn_tests.rs`.

## Done (properties past the first set)

`src/sim/ext_modules/props.rs` (its module doc has the owner of each):

- Objects: `Cloaked` (CloakState 2), `NearbyEnemyCount` (enemies of the owner
  within `Sight=`), `TargetInRange` and `CanFireAtTarget` against TarCom
  (`Simulation::target_check`: InRange and GetFireError with range of the slot
  SelectWeapon picks), `DoorOpen` (DoorClass not closed; war factories, gates,
  vehicles with `Passengers=`), `Animating` (BState Active). The three searches
  are "derived, high" (`HIGH_COST_PROPERTIES`).
- Types: TechnoType `Points` (`Points=`, parsed into `ObjectType::points`), any
  rules type's `Name` and the global `GameMode` (the session's multiplayer mode
  class, its `mpmodes` section) as string IDs; `get` adds the text to the string
  table (saved and hashed), a filter clause only finds a held one. `Name` reads
  in `on_rules` too.
- TechnoType `Buildable` (viewpoint: `production::buildable_by_player`) and
  `find` scope 3 `Types` (TechnoTypes, Weapons, Warheads; wildcard or one type;
  no area or owner). SDK `Find::types`, `TypeRef::any`.
- Tests: `ext_modules_drive_tests.rs` (the GI duel's reads, a war factory's door,
  names, points, `GameMode`, `Types` with `Buildable`),
  `ext_modules_control_tests.rs` (`Cloaked` under the cloak modifiers). Control
  Bench marks `basics.type-name` .. `basics.door-open`.

## Done (phase 2: client modules, RFC 0.0.24)

PR #5251 (merged). A mod's and a
map's `ui.wasm` run under `vera:client@1.0` on the presentation side.

- Sandbox: `crates/wasm-ext/abi/src/client.rs` (`ClientHost`, `ClientEvent`, records, kinds),
  `client_module.rs` (`ClientModule`: load checks, `client_init`, `client_on_start`,
  `client_on_events` batches in the delivery area, `client_on_render(dt, alpha)`),
  `client_host.rs` (the client imports; the reads both worlds share go through
  `host.rs` `Reads`). One budget per render frame, 500,000 operations for the mod's
  `ui.wasm` and 100,000 for a map's by default (`[VeraWasm] UIBudget`, `MapUIBudget`,
  read with the simulation's budgets in `WasmPolicy`), and 1,024 events per render
  frame; `client_init` and `client_on_start` get 5,000,000 each (an assumption by
  analogy with the simulation's one-time calls). Floats are allowed; the rewrite still
  canonicalises NaNs. `client_random` is the sandbox's own xorshift.
- Simulation (`src/sim/ext_modules/`): `Command::ModuleMessage` (VERA opcode `0x34`,
  98-byte body) through the command stream into `on_message` (`messages.rs`: 96 bytes,
  2 per player per source per frame, 16 in 15 frames, observers and ended games
  dropped, saved and hashed only while any wait); `send_notify` and `vera.notify`
  (`sections.rs`, FNV-1a IDs, load-time collision check); the client outbox
  (`client_outbox.rs`: notifications and forwarded `SimEvent`s, never saved or hashed,
  newest 4,096 kept); global `AutomationAllowed` from the room's rules
  (`HostRules`/`RulesSettings`, default off).
- Client reads: `sim::ext_modules::client_reads` (in the core crate, beside the
  simulation's own readers, which it calls behind a visibility gate:
  `object_seen_by`, disguise as the screen shows it, allies' `seen` properties only,
  spectators per the room). The app re-exports it (`src/app/ui_modules/reads.rs`).
- App (`src/app/ui_modules/`): `mod.rs` (loading the mod's and the map's modules
  under `MapUI=`, a fresh load and a save restore alike; the render-frame order;
  catch-up skips the modules and owes `client_on_start`; a fault disables one module
  and takes its nodes), `host.rs` (import routing), `tree.rs` (nodes on the match's
  own `Gui`, owners per RFC 10, names, the cursor, pointer routing, the map's
  `[VeraUI]` parts, button looks), `paint.rs` (the Panels and Overlay layers, pictures
  by name loaded on first use), `local.rs` (client actions, hotkeys, selection,
  `Notify`/`SimEvent` delivery, orders and messages; replays refuse both), `storage.rs`
  (`<settings>/wasm-storage/<key>/store.bin`, write-through at most once a second).
- `veraui.ini`: types `Image`, `Bar`, `List`; a button without `Command`; a text
  with `Label` (`docs/en/interface-layout.md`).
- SDK: `wasm-sdk/rust/vera20k-sdk/src/client.rs`, `notify.rs`; example
  `wasm-sdk/examples/rust/ui-reinforcements` (RFC 10's round trip).
- Saves: layout `CLIENT_MESSAGES` `0xF8E3612E` (`snapshot/migration.rs`); older
  worlds hold no waiting message and did not allow automation.
- Verified: the round trip `ui_reinforcements_round_trip` (message to one Rhino and
  one notification; a second purchase refused); no-module `sim-bench` release builds
  of 60d988324 and this branch give the same final hashes (skirmish 9000 ticks
  `9d2f3b9e068b45ec`, match 1800 ticks `89503a631feffc5c`) and the same frame times;
  a mixed relay room (`tools/spawn/run.sh browser`, `BROWSERS=1`, `MOD=` the
  `wasm-sdk/examples/rust/ui-ping` mod, desktop built `--no-default-features --features
  wasm-net`): each player's `ui.wasm` sent its message by itself, both machines'
  `rules.wasm` received both messages (each credits its sender), each player got
  only its own `Pong`, no desync.

Not yet: `asset` verbs for client modules (`wasm-embed` writes only
`[VeraWasmRulesPack]`, `wasm-check` loads only `vera:sim` modules, so a map's
`[VeraWasmUIPack]` has no tool); a look at the drawn module nodes in a real client; the lobby hint for
`MapUI=no` and the room switch "allow automation"; `Decoration`, `MapMarker`,
`ItemProgress` (`later`). Choices to review: one `ItemTooltips` value per grid (the
last writer wins); a module's `Art` on a `veraui.ini` part shows only pictures that
`veraui.ini` names; a text button's hover is a quarter shade; module calls skip a
render frame while a lent tick holds the world (its published frame has no objects);
`Storage::read` in the SDK asks the length with `Storage::len` instead of a second
read; a map whose file changed since a save loses its `[VeraUI]` parts on restore
(logged only).

## Done (battlefield visuals, RFC 0.2.0)

- `TintColor` and `TintIntensity` modifiers (preview): `ext_state/modifiers.rs`
  (`Stat::TintColor`, `Stat::TintIntensity`, `GameEntity::module_tint`); the colour
  takes only an override of `0xRRGGBB`, the intensity only additions. The frame
  record captures the tint and `lighting::custom_tint` ORs its RGB565 word into the
  Phobos shield and AttachEffect tints and adds its intensity, the same for every
  viewer. Tests `ext_modules_control_tests.rs`
  (`tint_modifiers_compose_into_the_module_tint`) and `lighting_tint_tests.rs`.
- `AttachRoutine` (1043) and `DetachRoutine` (1044, preview, code only, 0.6.5):
  `ext_state/routines.rs` and `ActionHeld::routines` (`ext_state/held.rs`) hold
  deterministic per-unit micro routines (`RoutineKind`: `Retreat`, `Kite`,
  `SpyApproach`, `AirSplit`), saved in player snapshots and included in the state
  hash and multiplayer checksum (skipping empty routine maps so hashes and
  checksums stay identical even with other held state present). Each module origin
  (`Mod`, `Map`, or each `Bot(seat)`) has an isolated 512-routine quota and cannot
  overwrite or detach another origin's routine. `Simulation::step_ext_module_routines`
  runs once per frame in the module phase with reusable 8×8-cell flat CSR
  `ThreatGrid` scratch buffers, ring-by-ring early-exit search, per-frame
  sight/cloak/disguise caching (`DetectDisguise=` respected), native weapon
  selection (`AA`/`AG`/warhead `Verses`/`MinimumRange`/`Range=-2`), passable
  retreat cells, neutral `Capturable=` support on `SpyApproach` with active armed
  evasion, multi-aircraft `AirSplit` target spreading with ammo/docking awareness,
  and duplicate-order deduplication. Emits house orders via `apply_routine_command`
  (`Commanded` with `id` 2 `SimModule`) and detaches on completion/fallback, owner
  change, defeat, switch to human/player control, death/limbo, stall/avoid caps, 4
  refusals, or module retirement. Tests in `routines::tests` and
  `src/sim/ext_modules/routine_tests.rs`.
- `AttachAnim` with `value2` and `DetachAnim` (1046, preview): `ext_state/held.rs`
  keeps each looping animation (`hold_loops`) with its object, origin and end frame;
  the module phase keeps exactly the wanted ones alive (`maintain_ext_module_anims`):
  destroyed when the time is up or the object left the game, taken off while the
  object is in a transport or fully cloaked, put back after or when the engine
  destroyed it. Saved and hashed with the
  other held state. SDK `attach_anim_for`/`detach_anim`, `attachAnim(.., frames)`/
  `detachAnim`. Test `attach_anim_holds_for_its_frames_or_until_detached`.
- `DoorOpen` write (preview): `ext_state/held.rs` holds the drawn door
  (`ext_module_door`); a war factory draws its `DeployingAnim=` door open at its
  last opening frame or not at all (`instances::shp::factory_unload_art`), a gate
  its open stage (`building_art::gate_held_body_frame`). The door's own state,
  read and run, is untouched. Test `a_war_factory_reads_its_door`.
- `ImageOverride` (230, preview): `ext_state/held.rs` keeps the drawn type by
  object (saved, hashed with the held state); `write_image_override` admits a
  TechnoType of the object's category that is not a building. The frame record
  carries it (`module_image`); `instances::units::drawn_model_id` and the
  infantry SHP choice in `instances::shp` draw it; the SHP atlas coverage loads it
  in every colour (`EntityAtlasCoverage`), the unit atlas admits a voxel one
  (`admit_world_and_image_models`), and a changed object with one asks the full
  atlas check. An infantry override draws with the object's own `Sequence=`.
  Test `image_override_takes_a_type_of_the_objects_category`.
- Status templates (`client_status`, client import 21, and `[VeraStatus]` in
  `veraui.ini` and the map; docs/en/wasm-modules/status-templates.md):
  `app/ui_modules/status.rs` parses them into `vera20k-gui` status templates
  (`Origin::External`), `app/ui_modules/field.rs` paints them at the objects
  `ui_overlays::module_status_anchor` admits and draws the battlefield layer
  after the objects; `HideNative=` clears the original's families from each
  `TechnoExtras` (`hide_families`). Amounts come from the frame record
  (`StatusFacts`), variables under their RFC 6e visibility. Tests in
  `status.rs`.
- `Decoration` (8) and `MapMarker` (9) nodes (preview): `app/ui_modules/tree.rs`
  keeps them as hidden GUI nodes with an `Attached` display (handles, owners and
  removal as every module node); `app/ui_modules/field.rs` draws them in the
  battlefield layer (pictures, numbers, labels, dots, lines and ground circles)
  and the markers as radar dots (`MinimapRenderer::build_marker_dots_in_rect`).
  A decoration's `Tint` and `HideAnchor` reach the frame records as local looks
  (`SimHost::set_local_looks`, `frame::LocalLook`): `lighting::custom_tint` folds
  the tint after the Phobos tints, and the body admission skips a hidden body
  (it stays selectable). `Palette` and `Anim` are not drawn yet. Test
  `decorations_and_markers_hold_their_display`.
- Found in the in-game check (BayOPigs, example `kill-stars`):
  a world copy kept no module state at all, so the battlefield layer drawn from
  the presentation copy found no variable declarations; `ExtModules`' clone now
  keeps them (values stay the simulation's). Templates offer no `Pips` (its
  length-of-amount row takes a whole share, which `vera20k-gui` gives only the
  host); `Segments` with a count does it. `AtMost` joins the conditions.

## Done (bot seats, RFC 0.5.0)

RFC 0001 section 6j: a bot module per computer seat, so bots by different authors play
each other while people watch.

- A bot is its own slot, `ModuleSource::Bot(seat)`, after the mod's and the map's, with
  its own random stream (seed tag 2 + seat), a fixed 500,000-operation budget
  (`BOT_FRAME_BUDGET`) and 32 MiB (`Limits::BOT`). `PreparedExtModules::add_bot`
  refuses one that exports `on_rules` or declares `vera.vars`. Bots are added to the
  prepared modules just before `install_scenario_ext_modules` (app and headless loaders),
  so a random map's early rules load needs no launch.
- The claim store is the one owner of which house a bot plays: `HouseClaim::bot_seat` and
  `by_bot`, with `DomainClaims::bot_house`. `seat_bot_houses` gives the house all four
  bits at launch and returns a notice for a seat it cannot give, which the launch
  publishes as an `ExtModuleNotice`. A bot claims only on its own house, and no other
  module claims on a bot's house.
- Permissions in the host: a bot reads everything; `order` reaches only its own house;
  `set` only `ControlDomains`, `IgnorePrerequisites` and `InstantProduction` on its own
  house, `Mission` on its own objects and `Enabled` on its own triggers; `action` only
  `AddMoney` on its own house; `trigger_create` only `Module` actions with no decide key; the
  trigger calls only its own triggers; any other `action`, `modify`, `unmodify`, `var_set`,
  `rules_set`, `ini_register` and `send_notify` are `Refused`. `order_mission` refuses
  another module's mission on a bot's object; `queue_order` refuses another module's
  order to a bot's house.
- A stopped bot releases its claims as any module does (`ExtModules::retire_source`), so
  the native AI takes over its house in the same frame: the module phase runs before the
  house and object AI (RFC 0.5.3). The house keeps `HouseClaim::bot_seat`, so no other
  module claims or orders it. At the end of every module phase, a stopped bot's house whose
  `Production` nobody claims loses, refunded, each house queue whose product its commander
  did not order (`clear_stopped_bot_house_queues`,
  `production::abandon_uncommanded_house_queues`): the VERA AI commander delivers only
  what it ordered (`PendingObject::commander_order`) and would wait behind them. Its stop
  reason and its shown log lines name its file and seat.
- A bot's house plays by the player's economy and combat rules (RFC 0.6.1, `RulePolicy::
  bot_seat_player_economy`): `HouseState::bot_seat`, derived from the claims
  (`Houses::mark_bot_seats` in `sync_module_seats`, so a load re-derives it), turns off
  `AIVirtualPurifiers=` (`effective_purifier_count`), the `MultiplayerAICM=` grant
  (`apply_skirmish_ai_opening_credits`), the `CompEasyBonus=` step and the computer's
  difficulty row (`populate_launch_houses`, `play_player_difficulty_row`), the full sale
  refund (`type_refund`), the Ares cash deposit and the trainer's computer-income percent,
  and aligns capture-keep, disguise detection, build limits, unit crates, Ares repair, and
  `Prop::Money` (`available_money()` including stored ore) with player rules.
  Earlier saves and replays keep the flag off and the computer's economy; a match without
  bots plays and hashes as before, and a bot's house adds `house-bot-player-economy-v1`.
- A bot holding `Forces` retains own and allied targets (RFC 0.6.9).
  This applies to both active and resting units.
  Releasing `Forces` restores the usual computer rules. Map and mod claims
  keep their existing behavior. The scenario
  `a_bot_seat_attacks_its_own_and_its_allys_units` covers both kinds of target.
- The state hash covers each bot's code digest (`Slot::code_digest`, derived from the
  module bytes, not saved); a match without bots hashes as before. Saves carry
  `SavedSlot::name` and the claims (layout `0xDFF2CD6E`, migrations and the frozen
  fixture `bot-seats-05756bb86.sav`). Replays record `bot_seats` in the blueprint.
- Launch: `SkirmishLaunchSession::bot_seats` (file name and SHA-256, written through
  `set_bot_seats`, left out of the JSON while empty). `bot_files::read_verified` reads the
  settings folder's `Bots` (the browser's `/bots`, which `import_bot_file` fills) and checks the
  digest. `spawn.ini` `[HouseBots]` with `[HouseBotDigests]` (with `[Relay] Room`, the room's
  `bot_seats` play, `SpawnRoom::apply`); `--probe` `house_bots` and `bots`;
  Skirmish's computer rows list `BotChoices`; `vera20k-play --bot`; `sim-bench --bot` (with a
  report per seat: stop, operations, domains and help to its own house); `tools/spawn` `BOTS=`.
- Tests: `ext_modules_bot_tests.rs` (two bots seated on the retail Battle, refusals,
  save/load, a trapped bot; the native AI taking over stopped bots on Normal, Brutal and
  VERA AI seats; the player's economy on Normal and Brutal bot seats beside native
  computers, after a load and for an earlier launch), `bot_seats_take_the_players_*` and
  `bot_seats_keep_the_players_*` (`scenario_vera_ai_retail_tests.rs`), `house_bots_seat_a_bot_with_its_digest`
  (`spawn_ini_tests.rs`), the probe key list. Docs: RFC 6j, the
  [bot tutorial](bot-tutorial.md), the SDK references' Bots sections, `spawn.md`.

## Done (budget introspection, RFC 0.6.3)

- `budget_left` (`vera:sim@1.0`, import 25) and `client_budget_left` (`vera:client@1.0`,
  import 22): `crates/wasm-ext/abi/src/{lib,client}.rs`, `crates/wasm-ext/src/{host,client_host}.rs`.
  Both charge `HOST_CALL_COST` (50 operations) and return the load-time meter's remaining
  count clamped to `i32::MAX` directly without a status, available in every export
  (including `vera_init`, `on_rules`, `on_decide`, `client_init` and `client_on_start`).
  Tests in `crates/wasm-ext/src/{sandbox_tests,decide_tests,client_tests}.rs`.

## Done (client order feedback and live ControlGroup, RFC 0.6.4)

- `CommandIssuer` (enum 28: `0 Player`, `1 ClientModule`, `2 SimModule`) on `Commanded.id`:
  `crates/wasm-ext/abi/src/lib.rs`, `src/sim/ext_modules/orders.rs`,
  `src/sim/world/command_schedule.rs`, `src/app/ui_modules/local.rs`. Simulation raises
  `0` for player-stream commands and `2` for house orders (`CommandSender::HouseOrder`);
  `LocalState` tracks in-flight `client_send_order` unit commands (two-pass exact then
  formation-spread match, consumed on `OrderRefused` as well as `Commanded`, cleared on
  catch-up or frame rewind) and rewrites matching local `SimEvent` records to `1` before
  fog-zeroing `other`. Zero wire or save changes.
- Dropped `client_send_order` refusal: `src/app/ui_modules/local.rs` emits a local
  `OrderRefused` `SimEvent` (`RateLimited` when local command slots are full, `Other`
  otherwise) to the sending module whenever `try_schedule_command` or command-owner
  resolution rejects a command accepted by `client_send_order`.
- Live `ControlGroup`: `src/app/ui_modules/mod.rs` flattens
  `Simulation::projected_control_groups()` (`0..=9` keyboard digits, empty for spectators)
  into `LocalFacts::control_groups` on each render frame instead of `&[]`.
- Tests in `src/app/ui_modules/{local,mod}.rs`, `src/sim/ext_modules/orders_plan_tests.rs`,
  and `src/headless_scenario/ext_module_tests/ext_modules_order_tests.rs`.

## Done (client rules reads, RFC 0.6.6)

- `client_rules_get` (`vera:client@1.0`, import 23): `crates/wasm-ext/abi/src/client.rs`,
  `crates/wasm-ext/src/client_host.rs`, `src/sim/ext_modules/client_reads.rs`,
  `src/app/ui_modules/{host,mod,reads}.rs`, `src/sim/ext_state/mod.rs`. Reads raw INI
  values from `Simulation::ext_modules().rules_ini()` when present, falling back to
  `NativeRulesProcessOwner::saved_scenario_rules().ini()` (working with or without
  simulation modules and after save restores). Uses a per-match O(1) `ClientRulesGate`
  built in `UiModules::install` to refuse map-scenario, `VeraDerelicts`, script,
  team/taskforce/script, house-plan (`RatioTeam*`, `RatioAITriggerTeam`, base nodes,
  etc.) and embedded pack (`VeraWasmRulesPack`, `VeraWasmUIPack`) sections/keys.
- Tests in `crates/wasm-ext/src/client_tests.rs`, `src/sim/ext_modules/client_reads_tests.rs`,
  and `src/app/ui_modules/mod.rs`.

## Done (AutomationAllowed & Player Co-pilot slot, RFC 0.6.7)

- `AutomationAllowed` backend & INI wiring: `[VERA] AutomationAllowed=` in
  `src/app/persistence/options_profile.rs`, `src/rules/process_owner.rs`,
  `src/app/process_assets.rs`, and `HostRules::automation_allowed` room wiring
  (`src/app/shell_network_setup/teams.rs`). Unhosted `-SPAWN` launches keep
  `automation_allowed = false` (`src/app/spawn_launch.rs`).
- Player-installed co-pilot client slot (`Source::Player = 2`):
  `crates/wasm-ext/abi/src/{lib,client}.rs` (`Limits::PLAYER`, `Source::Player`),
  `src/util/config.rs` (`PathsConfig::copilots_dir`, `WEB_COPILOTS_DIR`),
  `src/skirmish_launch/bot_files.rs` (`list_wasm_files_in_dir`, `read_wasm_in_dir`),
  `src/sim/ext_state/vars.rs` (`lookup_opt`/`find_opt`),
  `src/sim/ext_modules/{rules,client_reads}.rs`,
  `src/app/ui_modules/{mod,tree,local,status}.rs`, and `[VERA] Copilot=` persistence.
- Desktop Get Mods installs seat bots and player co-pilots separately, and asks whether to use
  a new co-pilot. Options → Extensions and Desktop Launcher Game Settings hold the co-pilot
  list and Allow Automation, the separate permission for client modules to issue automatic
  orders. Skirmish shows its Co-pilot menu only while an installed co-pilot is picked and
  automation is allowed, and a match loads the co-pilot only then. A play profile that hides
  Extensions still shows it while a co-pilot is installed, another automation source is
  available or automation is allowed. The list only offers installed co-pilots. Uninstalling
  the selected file clears the choice and leaves the independent permission available to revoke.
  The controls remain hidden in Pause, Play Profiles and Multiplayer Room Game Options.
- Tests in `src/skirmish_launch/bot_files.rs`, `src/app/persistence/options_profile.rs`,
  `src/app/shell_network_setup/teams.rs`, `src/ui/main_menu_dialogs/options/shell.rs`,
  `src/app/frontend/desktop_options/tests.rs`, `src/ui/skirmish_shell/page.rs`,
  `src/ui/multiplayer_setup/tests.rs`, `src/app/spawn_probe.rs`, and
  `src/app/ui_modules/mod.rs`.

## Done (Copilot interface `vera:copilot@1.0`)

- A Copilot guest is a module the host chose to run as a standard player: the local
  player's own Copilot (`src/sim/ext_modules/player_proxy.rs`,
  `offline_async/player_worker.rs`) or a bot seat with `BotSeatPolicy::StandardPlayer`.
  It loads through `SimModule::load_copilot` (`World::Copilot`), which links all of
  `vera:sim@1.0` plus the provisional imports of `vera:copilot@1.0`:
  `snapshot_capture`, `copilot_intents`, `async_submit`, `async_receipt` and
  `order_at` (`abi::COPILOT_IMPORTS`, `crates/wasm-ext/src/copilot_host.rs`).
- The synchronous standard bot uses `order_at(frame, ordinal, order)` with
  implicit own-seat identity. An ordinal counts accepted orders in the given
  current binary frame. The result under `Status::Ok` is an i64 admission
  code: 1 queued, 2 duplicate, 3 backpressure, 4 stale frame, 5 sequence gap,
  6 conflict. Only 1 admits new work; 2 refers to identical previously
  queued work. Neither is an execution or task-completion receipt. A host
  refusal never consumes an ordinal. Do not mix numbered and legacy
  order entry in a seat. Worker mailbox submission remains a separate
  protocol. This is a provisional contract, not a frozen RFC addition.
- Provisional `OrderDispatched` (1057) is the aggregate synchronous standard
  Bot receiver event on the issuing seat's house. Subscribe using a global
  repeating trigger (own-house or unbound); other seats and nonstandard
  modules cannot receive it. The native command drain emits at ReceiptEnd,
  independently of the runtime-only `recent_receipts` diagnostic journal.
  Queued event records use the existing saved/hashed event delivery path.
  `value` is the bit pattern of (submit binary frame:u32 << 32) | ordinal:u32;
  `value2` packs requested, applied, refused as three u16 words from low to
  high, upper 16 bits zero. `id` is 0 not dispatched, 1 receiver results, 2
  cancelled. `frame` is the dispatch binary frame, not the eventual callback
  frame. A single fully applied shared-route production command may carry
  its exact own product creation serial in `other`: Queue only for a newly
  started held object (not an append or resume), Place/Collect for the
  selected completed held object. Zero means unavailable. This is not
  proof of delivery; the guest still needs its complete own on-map census.
  Counts summarize native subcommand outcomes, not a claim of task success.
  Disabled/retired slots cannot receive callbacks; missing receipts remain
  unknown. Cancelled-order diagnostic records are not a durable guest feed.
  The event is a local provisional extension; no existing event renumbering
  or new import, no change to the worker/player proxy contract.
- A standard bot seat also reads these properties, which do not exist for any other
  module (`abi::standard_only_property`): a TechnoType's `BuildCost`; an object's
  `VisibleBombAttachment`, and in a `find` whose viewpoint is an own unit `CanEnter`,
  the own carriers it may enter with order 25; a house's `PerFactoryQueues` and
  `UsesPerFactoryQueues`; and `Factory.<Kind>.Exists`, `.Generation`, `.BalanceOwed`,
  `.Suspended`, `.OnHold` and `.ProductEntity` of its own house. The latter
  is zero for an existing empty holder, an exact own limbo entity ID for
  a materialized product, and NotFound if the holder/product identity is
  absent or unavailable. It is not the factory generation or a type handle.
  An own building answers every
  `Factory.<Kind>` property for the queue of that building, `.Waiting` for the demands
  of it alone, `NativeFactory.*` for its native factory and `IsPrimaryFactory`.
- `rules.wasm`, `ui.wasm`, map modules and ordinary bots never see that interface: a
  module of theirs that imports it does not load, and their import tables are unchanged.
- The operation budgets are the same as everywhere else. One call of an asynchronous
  worker may use 100 bot frame budgets (`offline_async::CALL_BUDGET`), then it stops.
- Offline, the player's Copilot may give orders 0 to 3, 6 and 21 (Forces), 9 and 11
  (Production), 12 (Placement) and 19 (Abilities), each within the permission the player
  granted. Order 6 presses the deploy key for one infantryman or vehicle, with the key's
  own checks: an MCV becomes its yard. It empties no building or aircraft. On a LAN only
  order 0 passes.
- `log` of an asynchronous worker goes to the log file (target `copilot`), 8 lines of 160
  characters per call, and never to the players' message list.
- Offline, the player's Copilot and the external bridge need Allow Automation in Options →
  Extensions (`[VERA] AutomationAllowed=yes` in the player's `VERA.INI`). On a LAN every player of the room
  accepts the host's module by its SHA-256 instead, which leaves the room's Allow
  Automation, and so every other module, as it was. An option changed after the first
  Start needs a new review: the next Start publishes one.
- When another player leaves a LAN match, the Copilot stops for the rest of it. A Move it
  already queued still runs, as any player order does.
- Tests: `sandbox_tests.rs` (`only_a_copilot_guest_may_import_the_copilot_interface`),
  `standard_reads_tests.rs`, `startup_handshake_tests.rs`, `lan_service/automation.rs`.

## Done (Phobos parts of a type conversion, RFC 0.6.11)

- With Phobos on, `convert_techno_type` (`src/sim/game_entity/type_conversion.rs`) ends
  with the slaves (`convert_slave_manager`), the spawn pool (`convert_spawn_manager`) and
  the type's own AttachEffects (`convert_phobos_attach_effects`), for every conversion.
- Still open: the mind-control, temporal and airstrike managers, the parasite, the
  locomotor target, the bomb sight and the move sound stay the old type's.

## Done (bot seat reads, RFC 0.6.10)

- House properties `BotStatus`, `BotSeat`, `BotFile`, `BotDigest`, `BotFrameOps` (243..247)
  appended to `PROPERTIES` (`crates/wasm-ext/abi/src/lib.rs`), with no new import or
  layout: read in `src/sim/ext_modules/bots.rs` from the claim store's seat
  (`DomainClaims::bot_seat`, `src/sim/ext_state/claims.rs`) and the seat's slot. A call
  holds its slot out of the list, so `with_ext_module` keeps the calling bot's facts in
  `ExtRuntime::calling` (`bots::CallingBot`) meanwhile; a bot reads its own seat, and so
  does a decision its call raises. The two strings go through `property_text`
  (`src/sim/ext_modules/props.rs`). House `Difficulty` reads 0 easy, 1 normal, 2 hard
  from `HouseState::difficulty`. Client reads: `Difficulty` public, `Bot*` in `SIM_HOUSE`
  (`src/sim/ext_modules/client_reads.rs`).
- Tests: `houses_tell_which_bot_plays_them` (`ext_modules_bot_tests.rs`: a bot's own seat
  in its own call, another bot waiting, playing and stopped, a native computer, `find`
  clauses, a save) and
  `house_difficulty_is_public_and_bot_properties_are_the_simulations`
  (`client_reads_tests.rs`, with an Easy campaign's player and computer rows).
- House `Difficulty` maps the native row by controller: hardest first for a computer, the
  campaign menu row for a house a player controls (`HouseState::is_controlled_by_human`).
  `Slot::name` is an `Arc<str>`, so a call lends it to `CallingBot` without a copy; the
  state hash covers it and the last completed frame cost beside the code digest (`hash_slots`).
- Still open: the SDKs' named constants for the five properties (wasm-sdk repository;
  `Prop::named` finds them meanwhile); client reads of `Bot*` (the presentation copy holds
  no slots or claims), though once a simulation module has read `BotFile` or `BotDigest`
  a client can find the text through `client_name_of(String, id)`, as for every string
  the shared table holds.

## Done (combat control, RFC 0.6.14)

- Events `HitByWarhead` (1001), `HitTarget` (1007) and `ProjectileIncoming` (1009); the
  decision form of `TargetChanged` (1008), asked in `apply_target`
  (`src/sim/mission/concrete_effects.rs`) through `target_changed_ask`
  (`src/sim/ext_state/control.rs`).
- Actions `CreateProjectile`, `DetonateProjectile`, `RemoveProjectile` (1027..1029), `find`
  scope 9 `Projectiles`, a writable projectile `Target`.
- Modifiers `PrimaryWeapon`, `SecondaryWeapon` (every per-object weapon read goes through
  `combat_weapon::own_weapon`), `DisableTargeting`, `Selectable`, `IgnoreOrders`
  (`obeying_actors`, refusal `IgnoresOrders`), `Targetable`, and the new
  `TurretIdleFacing` (248) and `TurretTurnLimit` (249); `TurretFacing` writes.
- Still open: a replacement weapon creates no manager (mind control, chrono erasure,
  parasite, spawner, airstrike), so without its own the object does nothing with it; the
  later legs of a running planned path ignore `IgnoreOrders`, as do clearing a rally
  point and Ares' trench redirect; the type-immune EMP test and Ares' Prism Forwarding
  read the type's weapons; the engine's bare target
  writes and the parallel scan do not ask `TargetChanged`; damage without a projectile
  raises no `HitTarget`.
- Tests: `ext_modules_combat_api_tests.rs`.

## Residuals

- `Deployed` and `DeployAllowed` on an MCV and `Birth` for its yard and for building
  survivors have no engine test (the duel scene's MCV does not deploy; survivor rolls
  are random draws); the Control Bench covers them in a Battle (`movement.DeployMcv`,
  `movement.BirthYard`, `movement.BirthSurvivor`). A vehicle crew's `Birth` is tested
  by neither.

- The stopped-module notice is translated (`VERA:ModuleStopped`), but the fault
  reason inside it is English only.
- Events not raised: stock 0, 24, 33, 51, 53, 54, 59, Ares 87, 88; 4.3
  `SpawnFire`, `HouseTransfer`, `ProductionCancelled`, `MissionChanged` (reasons in `events.rs` and `control.rs`).
  `Birth` misses paradrops, spawned aircraft, crate units and starting objects;
  non-departure cargo removal and Ares' trench traverse raise no passenger events;
  `TargetChanged` misses a new object's initial target; `DeployAllowed`/`Deployed`
  miss Ares' convert-on-deploy arms beyond the simple deployer; `CrushAllowed` is not
  asked by Can_Enter_Cell's crush codes (the crusher still drives in);
  `DamageIncoming` does not pre-check Ares rank immunities, CanTargetHouse,
  TypeImmune, bunker or warp gates; type-bound timers scan every object when due, and type-bound
  polls walk the IDs, reading only the due phase's types; `Timer` with only
  weapon/projectile bindings never fires.
- Decisions: decision triggers cannot have immediate actions; `ProductionAllowed`
  cannot lift CanBuild's own refusal and also asks Neutral/Special; `CommandAllowed`
  asks nothing for commands without an 8.3 number or an actor, nor for the AI's own
  missions; nested decisions get no merged rules text.
- Movement: `MoveFrame` and `Push` cover Drive, Ship, Walk, Mech and Hover only
  (not Fly, Jumpjet, Rocket, Tunnel, Teleport, transported, warping or train
  objects) and wait for a native step in flight to end; a module step checks the
  end cell only, treats Can_Enter's crush and traffic codes as blocked, never
  leaves a bridge deck and keeps an infantryman's sub-cell spot; a taken frame
  skips the native Process's own draws (Walk's sub-cell choice); a standing
  infantryman asleep when the first `MoveFrame` decider appears is asked from its
  next full turn; Scatter's immediate Walk Process may ask twice in a frame.
  `ROTMultiplier` scales the body (PrimaryFacing) only: not the turret, whose
  rate `Facing_Update` rewrites from `ROT=` on each aim, nor Fly's turns
  (SecondaryFacing), Hover's steering facing, Jumpjet's flight facing or
  Walk's snapped body; a Carryall's copied rate on its cargo is overwritten by
  a modifier change while carried. `Push` does not launch into the air. `PathFound` answers the
  route's first window only, is not asked for a train's queued extension or a
  route with a tube step, and is asked while the Foot is lifted (Mark0).
- Actions unsupported: `RemovePassenger`, team actions;
  house modifiers (`PowerOutage`); stock actions that
  need a live trigger (3, 6, 9, 13, 36..38, 52, 74, 75, 81, 91, 111, 113, 119..124,
  126, 130, Ares 146, 147), sound IDs (19, 98, 99), 40, 15, 39, 49, 50.
  Crit and `Unkillable` modifiers exist only in Phobos builds, as their owners do.
  `ROFMultiplier.ApplyOnCurrentTimer` is not applied; `Cloakable` Override 0 does
  not remove a type's own `Cloakable=`. Timed conversions are in the state hash, not
  the MP checksum.
- Properties not read: `Team`/`Tag` values (teams and tags have no kind 0
  handles: teams number from their own counter, tags are tag-storage indices,
  and a handle would change the save layout), a house's `Name` (player names are
  not simulation state), `ControlGroup` (client only: the local player's groups
  would desync the simulation), `DisguiseType` of a Mirage disguised as terrain
  (no name kind for terrain types), the house's `IsCivilian` (answers `Unsupported`,
  so a clause on it matches nothing; found by `wasm-sdk/examples/rust/veteran-fury`);
  `Animating` is not writable and reads 1 only for the missile silo's launch (art
  `AnimActive=` is not bound); a `DoorOpen` write holds only the drawn door; `lookup(Armor)`,
  `lookup(Sound)`; `Passable` ignores objects and overlays; `PropertyPoll` reads
  without a viewpoint.
- `Health` writes of 0 or less answer `Refused`; an `Ammo` write restarts a running
  reload clock; `AddExperience` uses the base Cost.
- Modifiers are clamped to `[0, 32768]` (armor at least 2^-16); `Override` replaces
  the Phobos product too.
- Rules stage: `random` writes 0 with `Ok`; `set` on a type reference in `on_rules`
  answers `Unsupported`; the merged rules text is saved with every module save;
  `MapUI` is not saved; the lobby compares neither `on_rules` results nor `Api=`.
- Orders: no receiver refuses for credits (no `CannotAfford`); `EjectBunker` answers `Unsupported`;
  `Enter` skips the entry click's What_Action rows (they read the local player's
  control view); classic native AI gives missions without commands, so its units raise
  no `Commanded`, whereas the VERA AI commander issues house orders that raise
  `Commanded` with `id` 2 (`SimModule`) alongside simulation modules; client
  `DeployMcv` (6), `UnloadPassengers` (16) and `ToggleInfantryDeploy` (20) encode as
  native `Unload`, which currently raises neither `Commanded` nor `OrderRefused`
  (dropped commands before stream entry still queue a local `OrderRefused`); a rally
  point `CommandAllowed` narrowed still raises `Commanded` on
  every producer named; a player's SUSPEND, mobile PLACE and wall sale refusals carry
  `id` -1; a MEGAMISSION record carrying NavComAux outside Planning Mode, a planned
  path's own leg dispatches and node deletes, and Ares' paid two-stage superweapon
  commands raise neither result event (each leg is still asked `CommandAllowed` as
  its own command); a shared-path `PlanWaypoint` appends to every member on that
  tail node when any member's append passes `CommandAllowed`; paths a module
  planned stay with their units after the module stops, until a unit gets another
  order.
- INI: sounds take numbers only; the map `Wasm.Tags` warning is a match notice, not
  a lobby warning; one module per trigger's `Wasm:` actions.
- 6i reads: `Engage` uses the target type's own armor (no `TargetArmor`), and a
  transient GetFireError answer (Rearm, Facing, Moving, Busy, ...) reads as `Ok` in
  range and can hide a later Illegal check; `Visible` uses current sight under
  FogOfWar for every client and counts a tunnel unit's ripple as visible;
  `Zone.<MovementZone>` reads the ground zone under a bridge deck; `Obstructed`
  ignores trees and units; a computer house with two factories of a kind reports
  the first built; `ChargePercent` 50 reads 49 for most recharge times
  (SetPercentage's f32 0.01). The Rust SDK has no `Find` helpers yet for scope 8
  or an object viewpoint (set `Query` fields directly).
- A type name shared by two categories resolves to the first. Houses queries with
  area, type or owner answer `Unsupported`.
- The Rust SDK's delivery area is fixed at address 8 (9 records); one
  `named_actions!` and one `vars!` per module.
- Call depth weighs parameters and declared locals, not operand stack height: a
  function with a very deep expression stack and deep recursion could reach an
  engine's own stack (Wasmtime's 512 KiB, a browser worker's) before the 8,192-slot
  limit; the module then stops with "call stack exhausted" on that machine only.
- Browser: speed measured in Chrome only (not Firefox, Safari or a slow device);
  trap texts differ by browser (only "stopped" enters the state hash); Chrome
  refuses synchronous compilation of a module over 8 MB on the main thread, so a
  rewritten module near the 8 MB input limit fails to load there.
- Bot seats (RFC 0.5.0): VERA's LAN and online rooms do not offer bot seats (the room
  options carry none). Bot log lines share the per-frame shown-line quota with every
  module. Several bots cost several modules' budgets, unmeasured against the
  20,000-unit baseline. The engine does not hide what a bot's house cannot see.
  Skirmish setups remember a bot row as Normal.

## Validation commands

```
export CARGO_TARGET_DIR=<your build directory>
python3 -m tools.cargo_run -- test -p vera20k-wasm-ext --lib
# Build each wasm-sdk/examples/rust/* with `cargo build --release`, then point the
# VERA20K_TEST_*_WASM variables (RULES, MODIFIER, TRIGGERS, ACTIONS, ORDERS, DECIDE)
# at the .wasm files. VERA20K_TEST_PLAYTEST_WASM takes the four playtest mods
# (veteran-fury, siege-doctrine, meteor-storm, trigger-lab), `:`-separated, and
# plays 2000 frames with each (playtest_modules_keep_running, --nocapture prints
# their logs). VERA20K_TEST_MUSTER_WASM takes muster_field.wasm and plays its first
# wave from player command records (muster_field_plays_a_round_from_player_orders)
# and a campaign lost with an empty company (muster_field_ends_when_the_last_banner_falls);
# VERA20K_TEST_MUSTER_UI_WASM adds its muster_field_ui.wasm and plays a muster from
# the interface's messages alone (muster_field_plays_from_its_interface).
# VERA20K_TEST_UI_REINFORCEMENTS takes `rules.wasm|ui.wasm` of
# wasm-sdk/examples/rust/ui-reinforcements (ui_reinforcements_round_trip).
# VERA20K_TEST_HOUSE_CONTROL takes `rules.wasm|ui.wasm` of wasm-sdk/examples/rust/house-control
# (house_control_demo_switches_its_controls, RFC 0001 0.3.0).
RA2_DIR=<retail> VERA20K_REQUIRE_RETAIL_ASSETS=1 VERA20K_TEST_..._WASM=... \
  python3 -m tools.cargo_run -- test -p vera20k-core --lib -- sim::ext_modules:: sim::trigger_runtime::
RA2_DIR=<retail> VERA20K_REQUIRE_RETAIL_ASSETS=1 python3 -m tools.cargo_run -- \
  test -p vera20k-rules -p vera20k-core --lib -- rules:: rules_in_core:: sim::combat:: \
  sim::production:: sim::world:: \
  sim::anim_class:: sim::superweapon:: sim::ammo:: sim::cloak_disguise:: sim::economy:: \
  sim::passenger:: sim::movement::
python3 -m tools.cargo_run -- check -p vera20k --lib --bins
VERA20K_SNAPSHOT_LAYOUT=1 python3 -m tools.cargo_run -- \
  check -p vera20k-core --lib --target wasm32-unknown-unknown --features wasm
python3 -m tools.group_tests check
```

Last run (after merging EncoreAlpha's review changes `4b4ed4243` and upstream main,
HEAD `fc78b8e90`): wasm-ext 21/21; `sim::ext_modules::` with `sim::trigger_runtime::`
395 passed, 5 ignored, all six Rust examples run; `rules::`, `assets::`,
`headless_scenario::`, `sim::attach_effect::`, `sim::capture_manager::`,
`sim::combat::`, `sim::crates::`, `sim::passenger::`, `sim::production::`,
`sim::team_script_vm::`, `sim::world::`, `sim::movement::` 5086 passed, 173 ignored,
2 failed for this machine only (Chinese retail CSF; no unlayered retail `ini/`);
client check, wasm32 check and `group_tests check` pass.

Since then (HEAD `6e8124e67`): `playtest_modules_keep_running` passes with the four
playtest mods. A `--profile fast` client loaded a mod module through the app loader
in a retail skirmish: the module ran, logged to the chat list and paid credits;
the waves of `veteran-fury` failed on `IsCivilian` until the module stopped using
it. The other three mods have run only in the headless test.


### StandardPlayer own lifecycle observations (AP022 integration round 14)

StandardPlayer may subscribe house-wide to `Killed`, `TransportEntered` and
`TransportExited` without binding each object. These are observation-only
subscriptions: the native emitter must still own the victim (Killed), both
cargo endpoints (ordinary transport, positive size, `value2 == 0`), or our
own garrison occupant (`value2 == 1`, any existing site). The delivered
Killed record is reduced to the own victim and house/frame; killer, warhead,
coordinates and other damage metadata are not exposed. Ordinary cargo records
carry the own pair and size; garrison records carry the own occupant, the
public site serial, the occupant count and `value2 == 1`. Other policies keep
their existing object/type event scopes. This is not a general object-removal
or cancellation feed.
Wire layout and property numbering are unchanged. The source regression is
authored but not executed in the overlay authoring environment.


### StandardPlayer shared-factory abandonment witness (AP022 round 15)

Provisional event `FactoryProductAbandoned` (1058) is a house-wide
StandardPlayer-only observation, emitted at the existing native AbandonTail
after an exact own shared-factory held limbo object is discarded. Its
`subject` is the product creation serial, `house` the factory owner, and
`frame` the publication frame. Other metadata is not populated; it is not
a refund amount or success receipt. No client forwarding or Compatibility
subscription. The native refund and factory lifecycle are unchanged.
The existing RFC `ProductionCancelled` (1025) remains unsupported.
Only the Rust SDK constant is added in this overlay; no property or record
layout change. Queue-only removals and per-factory abandonment are not
covered. Focused tests authored but not executed.

### StandardPlayer lifecycle feed completion (AP022 W01)

The StandardPlayer trigger scope is `Global` for its house-wide white-listed
events: `Commanded`, `OrderRefused`, `OrderSucceeded`, `OrderDispatched`,
`FactoryProductAbandoned`, `Killed`, `TransportEntered`, `TransportExited`,
`SpiedBy`, `SuperWeaponLaunched`, `HouseTransferred`, `Deployed`, `Birth`,
`PassengerAdded` and `PassengerRemoved`. `trigger_create` refuses any other
kind and any foreign fixed house. `raise_module_event` offers global triggers
as well as object-bound ones, and global triggers keep holder 0. A
StandardPlayer trigger for these kinds is `Global`, so an unbound own-house
subscription receives them; `trigger_bind` still accepts and records an own
object or public TechnoType binding on such a trigger for compatibility with
the seat binding rules (hidden objects remain `Refused`), without changing
emission filtering. `Commanded` joined this global list so the bot adapter can
subscribe house-wide and filter by its own `SimModule` issuer.

Every admitted lifecycle record is re-built inside `offer_module_event` with
only the own-house view: `house` is the seat, `Killed` drops killer/weapon/
coordinates, `SpiedBy` keeps the infiltrated building serial and our own spy,
`SuperWeaponLaunched` keeps only the launch type id, target cell and house,
`HouseTransferred` keeps the own object and mind-control flag (old owner is
rewritten to the seat; a gained vs lost object is read from current `Owner`),
`Deployed` keeps the became serial only when it is ours, `Birth` keeps the
producer only when it is ours, and cargo/garrison/passenger pairs carry only
their own endpoints and size/occupant count. Foreign subjects, foreign
cargo/passenger endpoints, foreign-to-foreign transfers and unseen objects
never reach the seat. A single shared event is emitted once per drain.

The SDK exposes pure decoders `standard_player::{house_transferred, birth,
deployed, passenger_changed}` for these normalized records. The bot adapter
subscribes to `Killed`, `HouseTransferred`, `Commanded`, `OrderRefused`,
`FactoryProductAbandoned`, `Birth`, `Deployed`, `PassengerAdded` and
`PassengerRemoved` as optional feeds (event keys 13..16 for the last four).
`HouseTransferred` reads the current `Owner` to dispatch a gain to
`object_gained` or a loss to `object_killed`; the other three decode through
the SDK decoders and call `object_born`, `object_deployed` and
`passenger_changed` (active `Session` or suspended lifecycle archive; the
suspended path records facts only and never restores old authority). These
are facts and hints only; exact dispatch receipts remain the primary result
path. A refused optional feed registration is recorded per seat in a bounded
bitmask and logged only on a state change or at the 600-frame cadence; a
missing feed withholds observations and never fabricates an event, grant,
completion or retry. With an old host the `LifecycleArchive` stays empty and
the expansion/recovery confirmation gates (recruit Birth, deploy/place
Deployed) conservatively do not confirm; only timeouts/retries occur. The
StandardPlayer-only economic events follow in the same seat-scoped global
path: `ProductionCancelled` (1025) is raised only after a real native
`AbandonProduction` refund credits the owner (`AbandonTail`), carrying the
exact held product serial, owner, TechnoType, refund and remaining balance;
`Sold` (1066) and `SaleRefund` (1067) are raised at the native Add_Credits
refund of a completed building sale (`sell_complete`) or Ares repair-depot
unit sale (`foot_on_sold`), with the same sold serial, owner, TechnoType,
exact refund and reason (0 building / 1 unit). `RepairToggled` (1068) is
raised after every real 0<->1 own-building `RepairByte` switch: explicit
`ToggleRepair` command, automatic repair start/repair-step stops, engineer
repair stop, capture/owner-change stop, selling stop and debug-trainer stop.
The event carries new/previous state and an exact origin in `other`:
`0`=explicit command, `1`=automatic, `2`=engineer, `3`=capture,
`4`=selling, `5`=debug trainer. Legacy SDK `repair_toggled` accepts only
`Command` (0), so automatic/other origins are refused and can never be
misattributed as an explicit command; `repair_toggled_with_source` exposes
all origins to source-aware consumers. `GrinderRefund` (1069) is raised only
where `credit_grinder_refund` actually credits Add_Credits for a victim
entering an own `Grinding=` structure (zero refund/failure raises none):
`house` = grinder owner, `subject` = victim serial, `id` = victim TechnoType,
`value` = exact credited i32 refund (negative allowed if native Cost_Of is
negative), `value2` = source (0 main victim, 1 cargo, 2 parasite), `other`=0;
SDK `grinder_refund_credited` decodes it (distinct from quote property 331).
Foreign houses, hidden objects and
illegal payloads are refused; compatibility modules cannot create or receive
these events. SDK constants and pure decoders
`standard_player::{production_cancelled, sold, sale_refund, repair_toggled,
repair_toggled_with_source}` mirror the same strict payload checks. With an old host these events are
absent; consumers must remain unconfirmed and never infer success from a
census gap, refusal or balance change. Focused source tests are authored, not
executed.


### StandardPlayer observation properties (AP022 W02)

Below, a cell in sight is one that a player in the seat would see objects on. With
Fog of War on, that is current sight, and a revealed-only cell is HIDDEN. With it off,
explored ground is in sight too. `CellVisible` (403) always means current sight. Every
machine of a network game gets the same answers: no read uses the longer sight that a
machine draws for its own player.

One hundred twenty append-only properties (IDs 318..437) follow `ServiceLinkClear`:
`ActiveWeapon` (318, live selected weapon index; StandardPlayer own object
only, seen foreign/disguised objects answer HIDDEN),
`OccupiedReach` (319, occupied building garrison reach in cells; StandardPlayer
own structure only, seen foreign/disguised structures answer HIDDEN),
`Controller` (320), `ControlledByOwn` (321), `ControlImmune` (322),
`FactoryHandoff` (323, native own war-factory contact/tether), `RepairBay`
(324), `Repairing` (325), `Warping` (326), `InvulnerabilityLeft` (327),
`ImpactCell` (328), `Homing` (329), `BuildingRepairing` (330, an own
building's native `BuildingClass+0x6E8` repair switch `RepairByte::is_on`;
an own non-building answers `Unsupported`) and `GrinderRefund` (331, an own
object's exact native `TechnoClass::GetRefund` quote including `Soylent=`,
owner/country/factory-plant modifiers and current policy; read-only quote,
not grinder/sale admission or execution; foreign/unseen objects are refused),
`RepairQuoteCost` (332, native `own_repair_quote` cost for an own alive,
non-constructing/selling repairable structure with missing health and
`RepairStep>0`; the current switch state is read separately via
`BuildingRepairing`, ineligible own structures answer `NotFound`, own
non-buildings `Unsupported`; foreign/unseen refused). `OwnSelected` (333) and
`OwnControlGroup` (334) are reserved and read `Unsupported`, with `has_kind`
false: the local player's selection and control groups differ between the
machines of a network game, and every machine runs the bots, so no simulation
module may read them. A guest that helps a player gets the units it may order,
without those the player holds, from `copilot_intents`; a client module reads
its own player's `Selected` and `ControlGroup`.
`TeamScriptMember` (335, this seat's own actor recruited by a live same-house
TeamClass script; local `owned_by_hand` membership only, never another
player's team roster or revocation) is an own-only seat-local AUTH-01/04 fact; `Earned` (336, own house wallet plus
cumulative SpentCredits with wrapping i32 add), `InPlayfield` (337, public
height-aware playfield geometry on a cell), `HasGroundGrid` (338),
`MapWidth`/`MapHeight` (339/340, fog buffer extent), `CanRepackYard` (341,
own object native repack prediction), `RulesDigest`/`RulesComplete`
(342/343, complete immutable RuleSet simulation_config_hash bit pattern as
u64 and completeness flag; empty/partial rules return 0/Unsupported, never a
Ready digest) and `PlayfieldWidth`/`PlayfieldHeight` (344/345, declared
ground extent, Unsupported without playfield bounds) and `AirSortieDock` (346,
own aircraft's compatible current/nearest own pad serial, 0 none; own-only
W13 observation, no radio handshake), `HasParasite` (347, own victim parasite
boolean only, eater identity never exposed) and `TankBunker` (348, own unit's
confirmed own live tank-bunker serial, 0 none; own-only W11/W12 fact),
`StrikeKind`/`StrikeRadius` (349/350, cell-only public stock non-Ares
superweapon warning projection at the warned strike **centre** cell: bitmask
1=Nuclear/2=Lightning/4=Dominator and max affected-cell radius to expand
around that centre; nuclear warning anims admitted by psi detection, active
lightning announced strike, stock Started/Rising announced Dominator; the
queried cell must be in current sight, fogged cells HIDDEN, out-of-playfield 0),
`OwnSellable` (351, own structure static native CanSell plus alive, non-passive
owner and explicit non-constructing/non-Selling/Construction gate; no manual
holds/group/owned_by_hand), and `ObservedWeaponRange`/`ObservedMindControlRange`
(352/353, OWN-ONLY broad authored firing reach and optional mind-control reach
in cells; every foreign object is refused before any weapon read — seen HIDDEN,
unseen Gone — so no gunner/IFV occupant, garrison crew or armed building-upgrade
loadout or mind-control presence leaks (critic F1). Own gunner units still use
`current_weapon`; alive/health>0/active/non-limbo contact gate; no target
admission/occupant ID/weapon index; -1 mind-control none),
`StrikeNuclearDamage`/`StrikeLightningDamage`/`StrikeDominatorDamage`
(354/355/356, OWN-ONLY stock centre-hit damage estimates on a live own
building: unseen/foreign answers Gone/HIDDEN before any invulnerability,
stock receiver or module-modifier read (N6/AUTH-05); -1 = no public warning of
that kind centred on the building's cell, >=0 = stock receiver centre-hit HP
delta (0 when invulnerable or no object damage), Unsupported = unknown/mod
receiver or missing stock payload; derived only from the public StrikeKind
projection and stock rules receiver — module modifiers / AttachEffect armor
make the result Unsupported, and no hidden inventory or upgrade is read) and
`StrikeSaleForecast` (357, provisional reserved legacy name and ID; migrated
StandardPlayer own reads return Unsupported, foreign ACL stays unchanged.
The previous strategic sale oracle is deprecated, not reinterpreted as damage.
Guests read 349/350 public warning geometry, 351 OwnSellable and 354–356
raw centre-hit damage and choose their own policy. The exact map-wide Cells
query `StrikeKind != 0` enumerates seat-public stock warning centres with
bounded pagination, including detected nuclear sensors over fog; Ares and
missing map terrain return Unsupported. No hidden warnings contribute rows.
The reserved-ID migration is a source proposal pending upstream API approval),
`Spyable` (358, standard-only visible-target filter: 1 = live, currently
visible, non-disguised enemy Spyable= building of a non-passive, non-allied
house; 0 for own/allied/neutral/non-Spyable buildings; unseen Gone, disguised
HIDDEN; `Find::objects().where_prop(Prop::Spyable, Eq, 1)` yields the legal
visible spy-target list without exposing unseen enemy buildings),
`LiberationTarget` (359, standard-only object property on a currently visible
hostile mind-controlled victim: returns the controller serial only when that
controller is also currently visible hostile, alive/healthy and its capture
manager records this seat as the original owner; otherwise 0; unseen Gone,
disguised HIDDEN; never reveals hidden controllers or foreign-origin victims),
`RepairBayAvailable` (360, OWN-ONLY actor existential projection of native
`own_repair_bay_available`: 1 when some own live/non-limbo/healthy
`UnitRepair=` structure, not constructing/Selling, has radio slot 0 free or
assigned to this own actor; 0 otherwise; returns no bay identity and performs
no CanLoad Roger admission; foreign seen HIDDEN, unseen Gone) and
`UndeployOrigin` (361, OWN-ONLY object property for an own building with
`UndeploysInto=`: positive `cell_ref` of native `own_undeploy_origin` —
`(rx+1, ry+1)` when foundation width or height exceeds 2, else `(rx, ry)`;
0 when the own type is not undeployable; foreign seen HIDDEN, unseen Gone;
read-only, does not pack or execute UndeployBuilding). `Find::spyable_targets()`
is the stable SDK query helper for existing `Prop::Spyable` (358).
`VisibleCrate` (362, Cell, standard-only) mirrors `visible_crate_at`: on a cell
currently in the seat's sight 1 = live crate overlay (or non-empty crate
slot when the host has no overlay grid), 0 = visible empty cell; fogged/unseen
cells HIDDEN; old hosts Unsupported, and
`RepairBayVisitAvailable` (363, OWN-ONLY own actor existential projection of
native `can_visit_own_repair_bay`: 1 when this own grounded Unit (not Fly
movement zone/jumpjet/balloon_hover, order-admitted) can visit some own
available `UnitRepair=` bay whose `can_load_query` answers Roger; 0 otherwise;
returns no bay identity; foreign seen HIDDEN, unseen Gone), `BunkerEntryAvailable`
(364, OWN-ONLY own actor existential projection of native `can_enter_own_bunker`:
1 when an own order-admitted actor can enter some own order-admitted free
`Bunker=` site that is not building up/down and whose `can_load_query` answers
Roger; 0 otherwise; no site identity/hidden state; foreign seen HIDDEN, unseen
Gone) and `OwnGarrisonAvailable` (365, OWN-ONLY own Infantry existential
projection of native `can_garrison` over own buildings: 1 when
`building_can_be_occupied_by` admits this own Infantry into some own live
non-limbo building; 0 otherwise; only own buildings scanned, so no hidden
foreign occupancy/upgrade/inventory is read; foreign seen HIDDEN, unseen Gone),
`VisibleBridgeNeedsRepair` (366, object property available on own or currently
visible non-disguised live objects: 1 when the type has `BridgeRepairHut=` and
the public `bridge_hut_can_repair` map query reports repair needed; 0 for a
visible non-hut or a hut needing no repair; fogged/unseen HIDDEN/Gone; only
current sight, never a remembered hut), and `EngineeringSite` (367, reserved historical strategy-filtered site;
migrated reads return Unsupported; unseen Gone, disguised HIDDEN).
SDK `Find::cells().visible_crates()` and
`Find::objects().visible_bridge_repair_huts()` remain observable native
query contracts. The historical `engineering_sites()` query is deprecated;
use public target rules and the guest's engineering policy.
`Factory.<Kind>.QueuedCost` (368..373, standard-only house/building
factory properties appended after `EngineeringSite`: sum over this own
factory's queued (not active) entries of the seat owner's current native
`Cost_Of`, each clamped nonnegative and saturated at `i32::MAX`; active held
product excluded (read `BalanceOwed`), own queue types only, old hosts
Unsupported; old IDs 189..212 `Factory.<Kind>.Type/Progress/Ready/Queued`
remain unchanged). Mind-control and Grinder observations (DR-12H-01):
`ControlledByForeign` (374, own object only: 1 when this own object has a
live controller owned by another house, else 0; no controller identity),
`OwnLiberationController` (375, own object only: for this own object with a
live foreign controller, the controller serial only when that controller is
currently a visible non-disguised hostile object, else 0; never a hidden
controller; visible hostile victims originally owned by this seat use
`LiberationTarget` 359), `VisibleEnemyInvulnerable` (376, own/non-hostile
answers 0; visible non-disguised hostile foreign object currently invulnerable
answers 1, visible non-invulnerable 0, unseen Gone, disguised HIDDEN; no timer
or mechanism), and `GrinderEnterAvailable` (377, own live order-admitted actor
existential projection of native `can_enter_grinder`: 1 when some own live
`Grinding=` building admits the actual module entry-click action Grind; 0
otherwise; no grinder identity; the Enter receiver still decides).
SDK adds `controlled_by_foreign`, `own_liberation_controller`,
`visible_enemy_invulnerable`, `grinder_enter_available` and
`Find::objects().visible_enemy_invulnerable()`; `own_hand_control` is for Guest
composition of native `owned_by_hand`: the Host answers its own-only
team-script part and leaves its selection and control-group parts
`Unsupported` (Host has no manual_actors/player_kept/grouped_only
policy state; Guest authority composes those with manual holds/owner/
revocation/epoch).
Pair/Spatial Query (DR-12H-04/07): existing `Query.viewpoint` may be one own
active object handle (`Find::viewed_by_object(actor)`); append-only pair
properties use the queried cell/object as subject and that own viewpoint
object as the other handle:
`CanReachBy` (378, Cell): 1 = the own viewpoint actor's MovementZone can reach
this map cell through the static map ZoneGrid (terrain/path/bridge topology;
no entity occupancy or dynamic path search, so hidden units/buildings cannot
alter the answer); 0 = unreachable; Unsupported (Unknown) when no zone grid or
zone map or no own viewpoint actor; SDK `Find::cells().viewed_by_object(actor)
.reachable_cells()/unreachable_cells()`; off-map cells NotFound.
`PairCanTakeBuilding` (379, Object target building): own actor viewpoint
against target via module-seat engineer action (Capture/Damage/Repair(true)),
visible bridge-repair hut needing repair, infiltrator action, or own-target
garrison; visible non-disguised foreign targets never evaluate the own-garrison
occupant predicate; foreign actor viewpoint HIDDEN; no viewpoint Unsupported;
SDK `Find::objects().viewed_by_object(actor).pair_can_take_building()`.
`CanGarrisonBy` (380, Object own building target): own infantry actor viewpoint
with native `building_can_be_occupied_by`; foreign target HIDDEN; SDK
`Find::objects().viewed_by_object(actor).can_garrison_by()`. All three are
standard-only, hidden/unseen objects never match, and old hosts answer
Unsupported (`can_reach_by_available()` / `pair_can_take_building_available()` /
`can_garrison_by_available()`).
Further Pair/Spatial queries: `ShoreReachBy` (381, Cell): subject = target
front cell, viewpoint = own afloat water actor; 1 when at least one native
long shore water-post offset (1,2,4,6,8,10,12,16,20,24; diagonal d=r for
r<=12 else r*2/3) around the target is an open-water cell in the same static
Water ZoneGrid zone as the actor, else 0; Unsupported (Unknown) when no zone
grid/Water map, actor not in a valid water zone, or no own viewpoint; static
map only (no entity occupancy, no visible-hostile safety claim; Guest combines
visible safety), SDK `Find::cells().viewed_by_object(actor).shore_reachable()`;
`GrinderAcceptBy` (382, Object own grinder building, viewpoint own actor): 1
when this own live healthy `Grinding=` structure answers the real module entry
click action Select == Grind for this own actor, else 0; own target/actor only,
foreign target/actor HIDDEN, unseen Gone, no viewpoint Unsupported; SDK
`Find::objects().viewed_by_object(actor).grinder_accept_by()`. Known water
connectivity Guest equivalent: `Cell::water_zone()` reads public static
`Zone.Water`, and `standard_player::water_connected(a, b)` returns true iff
both static water zone IDs are equal (callers first filter known water via
`Revealed`/`Passable.Float`/`BridgeDeck`); `Err(Unsupported)` is Unknown, never
disconnected. Old-host checks `shore_reach_by_available()` /
`grinder_accept_by_available()`.
Additional safe public GAP_ABI observations (DR-12H-07/01):
`CanControlNeutralBy` (383, Object pair: visible passive neutral vehicle
target, viewpoint own controller actor): 1 when native `can_control_neutral`
admits using the public current-weapon mind-control warhead and full
multi-slot fire-error `can_engage` answer, 0 for a valid public rejection;
foreign/absent viewpoint Unsupported/HIDDEN, target unseen Gone/disguised
HIDDEN; no hidden occupant/upgrade/inventory read; SDK
`Find::objects().viewed_by_object(controller).can_control_neutral_by()`.
`IsCampaign` (384, Global): 1 when the match plays a campaign mission,
cooperative ones included, 0 otherwise (public session fact; SDK `is_campaign()`). `WallAt`
(385, Cell) and `WallOwnerAt` (386, Cell): currently visible cells only
(fogged/unseen HIDDEN, never an overlay/wall-owner fog leak); WallAt = 1 when
the overlay is a rules wall, 0 visible non-wall; WallOwnerAt = `house_ref(index)`
of the wall owner or 0 when no wall/owner; no overlay grid Unsupported; SDK
`Cell::wall_at()`/`Cell::wall_owner()`. `VisiblePassiveStructure` (387, Object):
1 for a currently visible non-disguised foreign live Structure owned by a
`MultiplayPassive=` house; own/non-structure/non-passive 0; unseen Gone,
disguised HIDDEN; SDK `visible_passive_structure()` and
`Find::objects().visible_passive_structures()`. Old-host availability helpers
`can_control_neutral_by_available()`, `visible_passive_structure_available()`,
`wall_at_available()`, `wall_owner_at_available()`.
Additional safe GAP_ABI observations: `CanDisarmOwnBombBy` (388, Object
own visible bomb-carrier target, viewpoint own actor): 1 when own-visible bomb
seen/detachable own engineer infantry whose non-`NeverUse` weapons all carry
`BombDisarm` and public `can_engage` pass; 0 otherwise; own-only target/actor,
foreign HIDDEN, unseen Gone, no viewpoint Unsupported. Guest `owned_by_hand`/
manual-hold/authority is NOT read and remains the consumer command gate;
SDK `Find::objects().viewed_by_object(engineer).can_disarm_own_bomb_by()`.
`OwnRearmStart` (389, Object own-only): start frame of this own live actor's
rearm timer, -1 when absent; own-only, foreign HIDDEN, unseen Gone; SDK
`own_rearm_start()`/`decode_own_rearm_start()`. `EasyCaptureCandidate` (390, reserved historical prospective filter;
migrated reads Unsupported; unseen Gone, disguised HIDDEN). Use public rule
facts and visible target HP; `EngineerTakesInOne` (410) remains native
actor-target capture admission. No hidden foreign warping/queued mission
read for a prospective candidate. `NavalContactVisible` (391,
Object visible hostile foreign): live hostile contact in current sight and not
fully cloaked, or own sensor covers its cell; own/non-hostile 0; unseen Gone,
disguised HIDDEN; SDK `naval_contact_visible()` and
`Find::objects().naval_contacts_visible()`. `NavalContactSensedAt` (392,
Cell): visible cell 1 when the seat house has a sensor there, 0 when visible
without sensor; fogged/unseen HIDDEN (never exposes sensor coverage through
fog); SDK `Cell::naval_contact_sensed_at()`. `SpyUniformMatchesVisibleEnemyBy`
(393, Object visible hostile observer, viewpoint own actor): 1 when
`is_disguised_to` matches the own actor against that visible hostile observer;
0 own/non-hostile/no match; unseen Gone/disguised HIDDEN; no hidden spy
identity; SDK `Find::objects().viewed_by_object(actor).
spy_uniform_matches_visible_enemy()`. `Find::objects().visible_damaged_bridges()`
is the native visible_damaged_bridges alias of existing
`VisibleBridgeNeedsRepair` (366) Eq 1 (visible bridge repair huts needing
repair). Old-host checks `can_disarm_own_bomb_by_available()`,
`own_rearm_start_available()`, `easy_capture_candidate_available()`,
`naval_contact_visible_available()`, `naval_contact_sensed_at_available()`,
`spy_uniform_matches_visible_enemy_available()`.
Further safe GAP_ABI facts: `OwnBunkerContact` (394, Object pair: own
bunker/site target, viewpoint own actor; both own, actor radio slot 0 == site,
site alive/non-limbo/health>0 and site radio slot 0 == actor → 1; own-only,
foreign target/actor HIDDEN, unseen Gone, no viewpoint Unsupported; no foreign
radio/hidden occupant; SDK `Find::objects().viewed_by_object(actor).
own_bunker_contact_by()`), `IntelligenceContact` (395, Object: visible
non-disguised hostile foreign live object, cell visible, not invisible/
invisible_in_game, not fully cloaked unless own sensor covers its cell, not
disguised → 1; own/non-hostile/invisible/cloaked 0; unseen Gone/disguised
HIDDEN; SDK `intelligence_contact()`/`Find::objects().intelligence_contacts()`),
and own-superweapon facts on `Ref::SuperWeapon` for the seat's own superweapon
(SDK `SuperWeapon` reference; foreign super refs HIDDEN; old hosts Unsupported):
`OwnSuperEta` (396: -1 no ETA/inactive/suspended/manual/timer not positive,
0 ready to fire, >0 native remaining charge frames),
`ChronoSourceCell` (397: `cell_ref` of native SuperClass+0x62 Chronosphere
source cell, default `(0,0)` encoded as cell reference), `OwnChronoEligible`
(398, pair: superweapon subject + own actor viewpoint; native non-Ares
own_chrono_eligible conditions — own live Unit, not organic/naval/jumpjet/
balloon_hover, not warping/warped-out, not invulnerable, not in contact war
factory, no cargo/inside transport, order-admitted → 1/0; own-only/foreign
HIDDEN/Gone, no viewpoint Unsupported; Guest `owned_by_hand` remains a
consumer gate; Ares form answers Unsupported/Unknown). SDK wrappers
`own_super_eta()`, `chrono_source_cell()`, `decode_own_super_eta()`,
`Find::super_weapons().viewed_by_object(actor).own_chrono_eligible()`, and
availability helpers (`own_bunker_contact_by_available()`, `intelligence_
contact_available()`, `own_super_eta_available()`, `chrono_source_cell_
available()`, `own_chrono_eligible_available()`).
Further safe primary/observable facts: `OwnPrimaryFactory` (399, Object own
present structure: 1 when the production registry marks it primary for its holder,
else 0; own-only, foreign HIDDEN/unseen Gone; SDK `own_primary_factory()` and
`Find::objects().own_primary_factories()`), `OwnPrimarySelectable` (400,
Object own live structure: Host-verifiable native
`can_select_factory_primary` — structure, not already primary, type has a
factory and is not `InvisibleInGame`; health/alive check included; does NOT
read Guest `owned_by_hand`/peer manual hold; SDK `own_primary_selectable()` and
`Find::objects().own_primary_selectables()`), `OwnPrimarySameGroupBy` (401,
Object pair: own primary-factory peer subject, own candidate-building
viewpoint; 1 when peer own/live/non-limbo/healthy/primary and native
`same_primary_group` matches raw nonzero Factory RTTI and Naval; foreign/hidden
peers or viewpoint HIDDEN/Gone, no viewpoint Unsupported; no Guest manual
state; SDK `Find::objects().viewed_by_object(candidate).
own_primary_same_group()`), and `SuperActorObservable` (402, Object: own live →
1; visible foreign live/non-invisible/non-disguised object, not fully cloaked
unless own sensor covers its cell → 1/0; unseen Gone, disguised HIDDEN; public
visible fields only; SDK `super_actor_observable()` and
`Find::objects().super_area_actors()`). SDK availability helpers:
`own_primary_factory_available()`, `own_primary_selectable_available()`,
`own_primary_same_group_available()`, `super_actor_observable_available()`.
Safe current-cell facts for F4/W06/W10: `CellVisible` (403, Cell: 1 when
the seat's own house currently sees the cell in line of sight, by the
simulation's sight (`FogState::simulation_sight`, never `is_cell_visible`, which
adds what one machine draws), 0 when explored-but-not-currently-visible or
unseen; off-map NotFound; no allocated fog Unsupported; never `Revealed` memory,
another seat's fog or hidden unit state; SDK `Cell::cell_visible()` /
`standard_player::cell_visible()` / `cell_visible_available()`; cells Find
clause Eq1 returns currently visible cells; cells Find with an owner selector
stays Unsupported), and `GroundWalkable` (404, Cell: ground projection of a cell
in sight, mirroring native corridor ground observation — requires the
cell in sight (else HIDDEN), resolved terrain (absent
Unsupported), playfield membership and current canonical
`PathGrid::is_walkable` (native `Observation::is_ground_walkable`); 1/0 for a
visible in-playfield cell; off-map NotFound; missing ground grid Unsupported;
not a per-SpeedType `Passable.*` row; the visibility gate prevents leaking
remembered/hidden terrain or hidden structures; PathGrid includes static
terrain/overlay/structure blocking and keeps native water/bridge walkability,
so F4 `known_ground` should combine with its water witness as needed; SDK
`Cell::ground_walkable()` / `standard_player::ground_walkable()` /
`ground_walkable_available()`). `GroundReachBetween` (cell-to-cell static
ZoneGrid ground reach for F4 `ground_links`) remains HOOK: Query has one
viewpoint slot limited to house/object (`query_view` rejects cell refs) and
property reads do not receive clause values, so a cell→cell pair cannot be
expressed without changing Query semantics; existing `CanReachBy` covers own
actor→target cell, and `Zone.Normal` is only a zone ID property (same-zone
inference is not an independent reach witness).
F11/F17 safe facts: `BunkerEntryBy` (405, Object pair: own bunker site
subject, own actor viewpoint; 1 only when native `can_enter_own_bunker` holds —
both own/order-admitted, site type `Bunker=`, empty bunker occupant, site not
building up/down, and `can_load_query(site, actor) == Roger`; 0 else;
foreign site/actor HIDDEN, unseen target Gone, no viewpoint Unsupported; never
reads a hidden occupant; selects one exact site unlike existential
`BunkerEntryAvailable`(364); SDK `Find::objects().viewed_by_object(actor).
bunker_entry_by()` and `bunker_entry_by_available()`), `CurrentProducer` (406,
TechnoType subject: own seat house's selected online buildable factory handle
mirroring native `current_producer` via `find_factory(false,true,true)`; 0 when
none; invalid type NotFound; own-only, never foreign/hidden factories; SDK
`current_producer(product)`/`current_producer_available()`),
`PendingProductionCommands` (407, House own-only: 1 when queued input may
change this house's active production per native
`has_pending_production_commands`, else 0; foreign houses HIDDEN; SDK
`pending_production_commands(house)`/availability), and
`PendingPrimaryCommands` (408, House own-only: queued `TogglePrimaryFactory`
per native `has_pending_primary_commands`; foreign houses HIDDEN; SDK
`pending_primary_commands(house)`/availability). F17 delivery observation
uses existing `Factory.<line>.ProductEntity` / `.Type` / `.Queued` /
`RunningProduct` / `FactoryHandoff`(323) / own object/type/health facts plus
406..408 and 399..401; exact native `eligible_factories` per-type list is not
exposed as a Host query (candidate alternatives must stay conservative/
Unknown) and `OutputRouting`/route queues/cooldowns/delivery settlement remain
D3 runtime policy; Guest `owned_by_hand` stays a consumer authority gate.
Remaining safe spy/engineer/parasite facts: `SpyClassEffectMask` (409, House
own-only: permanent spy class gains bitmask, bit 1 veteran infantry, bit 2
veteran units, bit 3 allied tech, bit 4 soviet tech, bit 5 third tech — native
`spy_class_effect_observed` classes 1..=5; bits 0/6+ zero; foreign houses
HIDDEN; reads retained House gains only, never spy death/en-route; SDK
`spy_class_effect_mask(house)`, `spy_class_effect_observed(house,class)`
(unknown class false), availability), `EngineerTakesInOne` (410, Object pair:
target building subject, own engineer actor viewpoint; 1 only when native
`engineer_takes_in_one`/`engineer_building_action` returns `Capture` — own
actor, observed target, non-human module-seat control projection or human
player projection; foreign target visible non-disguised evaluates only plain
non-Ares non-passive public health/type capture; visible foreign capturable
targets in passive-occupied or Ares non-allied branches answer Unsupported
(Unknown) because native capture reads own-only Warping / unexposed Ares
initial_owner, disguised HIDDEN, unseen Gone, no viewpoint Unsupported; no
hidden occupant/upgrade read; note constructing full-health yields Damage not
Capture and MCV-type 1x1 undeploy hulks/uncapturable targets yield 0; SDK
`Find::objects().viewed_by_object(actor).engineer_takes_in_one()` and
`engineer_takes_in_one_available()`), and `ParasiteReachAgainst` (411, Object
pair: victim subject, attacker viewpoint; **boolean reach-compatibility** 1
when native `parasite_reach_against(rules,attacker,victim) > 0`, else 0 —
own victim and own attacker only (live; native `parasite_can_infect`,
`can_engage`, parasite warhead armor `can_fire` and positive multiplier,
projectile `ag`/`aa` by victim aircraft/jumpjet-deployed rule,
ceil(range_leptons/256) > 0; foreign visible victim or attacker answers
Unsupported/Unknown because HasParasite/TankBunker and native infection/
fire_error target state are own-only/HIDDEN); unseen Gone/disguised or
non-visible attacker HIDDEN, no viewpoint Unsupported; SDK
`Find::objects().viewed_by_object(attacker).parasite_reach_against()` and
`parasite_reach_against_available()`). Numeric parasite range cells (and
`ParasiteReachAgainst` numeric value) remain HOOK: the current get API has no
viewpoint argument and Find returns handles only, so a numeric pair property
is not readable through the SDK without changing Query shape; the boolean
compatibility result is exact native `> 0`.
F3 legal pair facts: `CanEngageBy` (412, Object pair: target subject, own
firer viewpoint; own target uses exact native `can_engage` multi-slot
fire-error query check_range=false; ordinary visible foreign non-disguised
target uses a **public-safe compatibility predicate** that never calls native
fire_error and never reads hidden infection/tank-bunker state: own firer
weapon slots + public target type/armor/air/ag-aa/visible/VisibleEnemyInvulnerable
facts, returning public-safe 0/1 for normal visible enemy vehicles/buildings;
Unknown (Unsupported) when a publicly compatible slot is parasitic,
psychedelic or spawner, a short-range <384-lepton slot targets a Unit, or a
foreign jumpjet (hidden Deployed) is targeted; disguised HIDDEN, unseen Gone,
foreign/missing firer HIDDEN, no viewpoint Unsupported; SDK
`Find::objects().viewed_by_object(firer).can_engage_by()` and
`can_engage_by_available()`), and `C4PlantableBy` (413, Object pair: target
building subject own or visible non-disguised, own C4 attacker viewpoint; 1
when Host PlantC4 admission holds — own alive non-deployed attacker with
`holds_c4(rank,type)`, target structure alive/healthy/non-dying `CanC4` and
not `InvisibleInGame`, not invulnerable, valid nav target coordinate; 0 else;
disguised target HIDDEN, unseen Gone, foreign/missing attacker HIDDEN, no
viewpoint Unsupported; read-only, no command issued, no hidden
occupant/upgrade/map state; SDK
`Find::objects().viewed_by_object(attacker).c4_plantable_by()` and
`c4_plantable_by_available()`). `VisibleBombAttachment`(253) now refuses a
seen foreign disguised carrier (HIDDEN) before reading its sample; own,
visible non-disguised, hidden/unseen, missing-id, Find filter, defusal and
Compatibility ACLs remain. F3 static unit/weapon/warhead rule metadata
(`Suicide`, `C4`, `Explodes`, `Ivan`, `IvanBomb`, `BombDisarm`, `NeverUse`,
`AreaFire`, `CellSpread`, `Verses`) is already readable through raw rules
(`Rules::get`/D3 rule helpers) and live own weapon via `ActiveWeapon`(318), so
no duplicate typed trait properties were added; F3 remaining work is D3
Runtime Order/target/safety/claim logic (see HOOKS §23).
F10/F5 target and movement facts plus safe pair predicates: existing `Mission`
(12), `Target` (13), `TargetInRange` (34), `CanFireAtTarget` (35),
`Destination` (181) and `Deployed` (183) are **own-object only** under
StandardPlayer: `standard_reads.rs` has no special branch and these names are
not in `SEEN_OBJECT`, so a visible foreign non-disguised object answers
HIDDEN, an unseen object Gone and a disguised object HIDDEN. An own `Target`/
`Destination` raw value may contain an object or cell reference, but a
foreign object never exposes its TarCom target ID, NavCom destination or
internal state. `Deployed` keeps the existing Host `is_fully_deployed`
meaning (not a transition-inclusive native `is_deployed` oracle). SDK adds
`Techno::destination()`, `target_in_range()`, `can_fire_at_target()` and
`deployed()` (raw `target`/`mission` already existed); `standard_player`
adds `mission`/`target`/`destination`/`target_in_range`/`can_fire_at_target`/
`is_deployed` wrappers (the event decoder `deployed` keeps its name) and
their `*_available()` checks. New safe Object-pair properties: `CanHurtBy`
(414, target subject own or currently visible non-disguised, own firer
viewpoint; boolean safe can-hurt compatibility over invulnerability, target
air rule (Aircraft/balloon_hover; own jumpjet uses own Deployed; **foreign
jumpjet target Unsupported/Unknown** because Deployed is own-only/HIDDEN),
gunner/current or all weapon slots, `!never_use`, projectile `ag`/`aa`,
warhead armor interaction multiplier and modeled missile-spawn warheads;
naval special targeting is conservatively 0; never returns target IDs;
disguised target HIDDEN, unseen Gone, foreign/missing firer HIDDEN, no
viewpoint Unsupported; SDK `.can_hurt_by()`/`can_hurt_by_available()`), and
`CanFireAtBy` (415, own target uses exact selected-weapon
fire-error-with-range; ordinary visible foreign non-disguised target uses the
same public-safe compatibility predicate plus a conservative public lepton
range check, public-safe 0/1 for normal vehicles/buildings; Unknown
(Unsupported) for the same risky parasitic/psychedelic/spawner/short-range
Unit (<384) or foreign jumpjet cases; disguised HIDDEN/unseen Gone; never
reveals a foreign TarCom object or cell; SDK `.can_fire_at_by()`/`.can_fire_at_by_available()`). Full
`deploy_site_admits`/`placement_admits`/`clear_for_deploy` admission stays
HOOK: it depends on full world occupancy (including hidden enemies, terrain,
overlays, tiberium, height and map authority) and cannot be safely
replicated from `CellVisible`(403) + `GroundWalkable`(404) + `Revealed` +
buildable rules + own occupancy; a safe subset could only return positive
when fully verified and Unknown otherwise, never an admission verdict.
AUTH hidden-side-channel fix: for a StandardPlayer seat, legacy `Placeable`(97)
and append-only `KnownPlaceable`(416) share the safe cell-reader predicate. Any
foundation cell out of the seat house's sight returns HIDDEN before any
occupancy read; missing terrain/path-grid/overlay/playfield authority or no
building placing type returns Unsupported (Unknown). On a footprint in sight,
GroundWalkable/in-playfield, own or visible non-disguised allied build-area
providers and whatever stands on the site produce 0/1. A cloaked or disguised
unit blocks like any other, as it does for a player placing the building: an
answer of its own would give it away. `Placeable`(97) is therefore no longer an
OWN_CELL full-occupancy oracle for fogged cells of a StandardPlayer seat; maps,
mods and Compatibility bots keep its whole-map answer, which does not depend on
sight. `KnownPlaceable`(416) is the explicit
append-only safe query (Cells `find` with a building TechnoType and
`seen_by(me)`; SDK prop constant `Prop::KnownPlaceable`,
`Find::cells().of_type(TypeRef(ty)).seen_by(me).known_placeable()` and
`standard_player::known_placeable_available()`; old Hosts lack the property).
This is a conservative visible-footprint preview subset, not full
`deploy_site_admits`/`placement_admits`/`clear_for_deploy` admission (those
remain HOOK; see the append-only safe previews 417..421 below).
GAP_ABI safe subset properties 417..421 (append-only, standard-only; old Hosts
without them answer Unsupported/Unknown; total properties now 438 = 0..437):
`BuildingPerimeterRows` (417, Cell, own structure viewpoint), `ClearForDeploy`
(418, Cell with query building type), `WallSiteAdmits` (419, Cell with query
placing type), `OccupiableBuildings` (420, Object, own structures) and
`PlacementAdmits` (421, Cell with query building type). All five use only legal
own/current facts and never name a hidden or disguised object or read foreign state.
`BuildingPerimeterRows`: own live, non-limbo, healthy structure viewpoint only
(no/foreign/non-structure viewpoint Unsupported or HIDDEN); the candidate cell
must be on-map, currently visible for the seat and in-playfield ground-walkable
PathGrid; 1 only on the native perimeter ring around the structure foundation
(dx/dy in -1..=w/h, skipping the footprint interior; dy-major/dx-minor order not
observable through find). Fogged/revealed-only cell HIDDEN, missing terrain/path-
grid/playfield authority or unknown type Unsupported, own dead/limbo structure
0, interior/outside ring 0; no occupancy or safety/path cache is read.
`ClearForDeploy`: derives the native deploy origin from the queried unit cell and
foundation (`w>2 || h>2` shifts NW one cell with wrapping) and applies the same
safe visible-footprint clear-to-build subset without a build-area requirement:
all foundation cells in sight (else HIDDEN), terrain/
path-grid/overlay/playfield authority required (missing Unsupported), blocked/
non-walkable cells 0, off-map
origin/NotFound mapped to safe 0. `WallSiteAdmits` and `PlacementAdmits` share
the same visible-footprint clear-to-build subset; `WallSiteAdmits` does not
require build area while `PlacementAdmits` additionally requires own/currently
visible non-disguised allied build-area providers (same safe subset as 416
KnownPlaceable). Both answer 0 for blocked/non-walkable/outside-area cells;
out of sight HIDDEN; missing authority
Unsupported. Type must be a Building category (`view.placing`); direct
get without query type is Unsupported; non-Building types answer 0 and full
wall-overlay placement stays HOOK. All four cell readers reject a foreign house
viewpoint HIDDEN. `OccupiableBuildings`: own live non-limbo healthy structure
with `CanBeOccupied=yes` and `MaxNumberOccupants - current occupants > 0` answers
1; own non-structure/dead/limbo/non-occupiable/zero-room answers 0; foreign
visible structures answer Unsupported (room/occupant state is own-only),
disguised HIDDEN and unseen Gone. These are conservative safe subsets, not full
native deploy/placement/wall admission: hidden/world occupancy, MCV self-deploy,
reserved lanes, Ares/gates and full superweapon/attempt shapes remain HOOK.
SDK: prop constants 417..421, availability `building_perimeter_rows_available`,
`clear_for_deploy_available`, `wall_site_admits_available`,
`occupiable_buildings_available`, `placement_admits_available`; Find helpers
`Find::cells().viewed_by_object(own_building).building_perimeter_rows()`,
`Find::cells().of_type(ty).seen_by(me).clear_for_deploy()` / `.wall_site_admits()`
/ `.placement_admits()`, `Find::objects().occupiable_buildings()`; direct reader
`standard_player::occupiable_buildings(object)`. Host tests source (NOT_RUN) in
`standard_reads_tests.rs` cover visible ring/room, fogged/revealed-only HIDDEN,
foreign viewpoint Unknown, hidden occupant 0, old Host Compatibility Unsupported,
missing authority, native 3x3 deploy-origin shift and wrapped off-map 0. Round24
adds safe cell projections for `deploy_admits_at`/`deploy_site_admits` as 433/434
(own live DeploysInto maker + matching yard type; visible-footprint safe subset,
full native hidden-world admission/blockers remain HOOK). Round28 adds public
superweapon facts `SuperTargetAdmits` (435), `SuperAffected` (436),
`SuperCaptureEligible` (437) with SuperWeapon TypeRef parameter queries.
Remaining 6 GAP_ABI items stay GAP_ABI/HOOK (no stub property IDs):
`deploy_clearable_blockers`, `known_direct_counter_fire`,
`visible_threat_candidates`, `conversion_result`, `initial_map_intel`,
`naval_site_exists`.
Incoming shot public observations (append-only StandardPlayer properties 422..429;
total properties now 438 = 0..437): `IncomingShotCount` (422),
`IncomingShotMinFrames` (423), `IncomingShotDamage` (424), `IncomingShotWarhead`
(425), `IncomingShotImpactCell` (426), `IncomingShotSource` (427),
`IncomingShotProjectile` (428), `IncomingShotHoming` (429). Own target only:
foreign visible objects answer Unsupported (never expose which public/hidden
projectiles target them), disguised HIDDEN, unseen Gone. Rows are stored
projectiles (native `scan_shots_in_flight` semantics) whose target object id is
this own target and which are publicly
visible to the seat: own-source projectiles anywhere; non-own (allied/foreign)
projectiles require current projectile cell in seat sight and aimed impact cell
in current sight (same rule as public `ImpactCell`). Hidden projectiles and
foreign shots aimed into fog are skipped, never counted or revealed; 0 means no
publicly visible incoming shot, not proof that no hidden shot exists. Primary
shot for single-shot fields is earliest arriving (minimum native
`shot_projection_frames` floor-sqrt/ceil-division, ties lowest projectile id).
`IncomingShotCount` counts rows; `IncomingShotMinFrames` -1 none else frames;
`IncomingShotDamage` is the projectile payload `area_damage` at fire time
((base*multiplier)>>8; -1 none; reads payload, never a hidden source unit's live
weapon/veterancy/upgrade state); `IncomingShotWarhead` is a NameKind::Warhead
type reference (0 none; unresolved/mod warhead Unsupported); `IncomingShotImpactCell`
is the aim cell ref (0 none; invalid own coordinate Gone); `IncomingShotSource` is
the own source handle (0 none or source entity gone; foreign/allied source
HIDDEN); `IncomingShotProjectile` is the visible projectile handle (0 none);
`IncomingShotHoming` is -1 none / 0 / 1. No shot list/order or all-target
`shots_in_flight` surface is added; hidden bullets are not counted and public
foreign targets remain HOOK. SDK: constants 422..429; readers
`incoming_shot_count`/`incoming_shot_min_frames`/`incoming_shot_damage`/
`incoming_shot_warhead`/`incoming_shot_impact_cell`/`incoming_shot_source`/
`incoming_shot_projectile`/`incoming_shot_homing`, availability
`incoming_shot_*_available`, and `Find::objects().incoming_shots()`
(`IncomingShotCount >= 1`). Old Hosts answer Unsupported/Unknown; Find page/area
scan budget is not proof of absence outside it. Host tests source (NOT_RUN) in
`standard_reads_tests.rs` cover own/foreign/empty values, earliest primary switch,
hidden projectile skip, fog-aim skip, missing source 0, unknown warhead
Unsupported, foreign visible/disguised/unseen ACL, Find `Count >= 1` and legacy.
Public superweapon warnings: existing `StrikeKind`/`StrikeRadius` (349/350)
already expose the native `ObservedStrike` public stock non-Ares projection at
currently visible warned centre cells (kind bitmask 1 Nuclear/2 Lightning/4
Dominator and maximum affected-cell radius; same `public_stock_strikes` /
`observed_superweapon_strike_at` logic). No duplicate append-only property or
event id is added. SDK adds convenience `Find::cells().seen_by(me).strike_warnings()`
over `StrikeKind != 0` and `strike_warning_available()`; `strike_at`/`StrikeInfo`
decode rows. Fogged cells never match/return HIDDEN; hidden/undeclared warnings
are never read; Ares/unknown mod warning handlers produce no warning (native
same).
Round23 safe Host facts (append-only StandardPlayer properties 430..432; total
properties now 433 = 0..432): `EligibleFactory` (430, Cell; for a Cells query the
`type_ref` is the product TechnoType), `WallUpperDamage` (431, Cell) and
`ForeignYard` (432, Object). Old Hosts lack all three and answer
Unsupported/Unknown; all three are standard-only and direct/get/find use the
existing seat gate.
`EligibleFactory`: 1 only at the anchor cell (`position.rx/ry`) of an own
factory building that native `eligible_factories` admits for the query product
type (same online, can-build, ownable and free-aircraft-dock scan as
`find_factory`, via `Simulation::eligible_factories` / `available_factories`,
with `skip_busy_airfield=false`, `require_online=true`, `require_can_build=true`).
Candidate cell must be on-map and currently visible; fogged/revealed-only cells
HIDDEN; foreign/other building anchor or non-eligible own building answers 0;
direct get has no product type and answers Unsupported; missing terrain NotFound;
results are in cell order, not native house building order, and a full eligible
object list/scope is not exposed. SDK `Find::cells().of_type(product).seen_by(me)
.eligible_factories()` (`Prop::EligibleFactory == 1`) and
`eligible_factory_available()`. StandardPlayer `find` normalizes a foreign/absent
viewpoint to the seat house, so a spoofed viewpoint returns seat results and
never switches ownership. Host test source (NOT_RUN) covers two visible own
plants plus revealed-only third own plant and visible foreign plant, product
PLANT building-product negative, later reveal, foreign viewpoint and legacy.
`WallUpperDamage`: on a currently visible cell with overlay grid, public rules
wall flag `WallAt` true answers `overlay_data >> 4` (0..15, the native wall upper
damage nibble used by joint_ops); visible no-overlay or non-wall overlay cells
answer 0 (a non-wall overlay high nibble such as ore is never returned as wall
damage); fogged/revealed-only HIDDEN; off-map NotFound; missing overlay grid
Unsupported; undamaged wall is 0 (check `WallAt`). Never reads hidden wall/owner
state. SDK `wall_upper_damage(cell)` / `wall_upper_damage_available()`; Host test
source (NOT_RUN) covers 0x20->2, 0xF0->15, no overlay, non-wall ORE 0x30->0,
fogged 0x70 HIDDEN, off-map, missing grid and legacy.
`ForeignYard`: native `foreign_yard(rules, obs, ty)` public predicate: for an own
or currently visible non-disguised structure whose type is `[AI] BuildConst=`
eligible and whose `Owner=` house mask is nonzero and disjoint from this seat
house's public `country_owner_mask(country)` answers 1/0. Missing house country
follows native false (0); non-structure/disabled build-const answers 0; foreign
visible objects answer from their displayed public type; disguised HIDDEN; unseen
Gone. It is purely a rules/type/seat-country predicate and reads no original
owner, captured history or foreign private state. SDK `foreign_yard(object)` /
`foreign_yard_available()` and `Find::objects().foreign_yards()`; Host test source
(NOT_RUN) covers own native yard 0, own foreign-type yard 1, mixed-owner plain 0,
visible enemy foreign yard 1, visible enemy native yard 0, hidden enemy Gone,
Find Eq1/Eq0 and legacy.
Round23 evaluations that remain HOOK (no fabricated ABI ID): `OriginalOwner` and
`Captured` are not persisted generic building facts in Host/native Observation;
only mind-control/trigger ControlNode/house_original_owner internal private link
exists (cleared by ChangeOwner) and the only public original-owner-derived fact
is already `LiberationTarget`(359). `ScheduledRelease` is a Runtime/HardReview
policy planned release set (DeployMcv/release scheduling), not a simulation Host
fact, so Host cannot derive it; consumers keep the conservative empty set until a
Runtime-owned plan source exists. `WallBreachInputs` (`WallBreachInput{target,
actor,wall,post}`) is an L0/Runtime planning output, not a Host fact; Host now
supplies the public inputs (`WallAt`/`WallOwnerAt`/`WallUpperDamage`, visible
neutral prize/capture facts, own engineer/contact facts) and consumers must
construct plans with their own completeness checks. No events added.
Round24 deploy safe cell facts (append-only StandardPlayer properties 433..434;
total properties now 438 = 0..437): `DeployAdmitsAt` (433, Cell) and
`DeploySiteAdmits` (434, Cell). For a Cells query `type_ref` is the yard
building type and `viewpoint` must be an own live unit maker; the two terms are
received as `View::placing` and `View::object`. StandardPlayer find normalizes a
foreign/absent/non-active viewpoint to the seat house, leaving no maker object
and answering Unsupported; no foreign maker is ever read.
Common validation (`deploy_terms`): own live, active, non-limbo, non-dying,
health>0 unit maker; yard type must be a Building TechnoType and exactly match
the maker's `DeploysInto=` type (`mcv_deploy::deploys_into`); missing maker/yard
or non-deployable/mismatched maker/yard answer Unsupported (invalid type
NotFound). Native low-level `deploy_site_admits_at` accepts an arbitrary yard
argument; this safe fact deliberately restricts to the actual `DeploysInto`
type. `DeployAdmitsAt`: queried cell is the prospective unit cell, must be
on-map and in sight (else HIDDEN; off-map NotFound); the
native deploy origin (`w>2 || h>2` shifts NW one cell with wrapping; 2x2 keeps
the unit cell) is used; `origin==(0,0)` (non-PlaceAnywhere) answers 0; terrain/
path-grid/overlay-grid/playfield/fog authority missing answers Unsupported;
every foundation cell must be in sight (off-map foundation answers 0)
and in-playfield (else 0); after visibility/authority the PlaceAnywhere early
native admission answers 1 without reading occupancy (hidden footprint still
HIDDEN; off-map footprint conservative 0); the maker is lifted and whatever
else stands in the foundation cells blocks, seen or not (a cloaked or disguised
unit must not answer differently); native `is_clear_to_build` runs per
foundation cell with
registry None, house None, canonical cells, yard type and
`LiftedUnit::of(maker)`, aggregating ToTile admitted / otherwise !refused
exactly like `can_place_building_at`. No build-area requirement. Result 1/0 for
own live matching maker; blocked/non-buildable cells 0; missing
authority/non-deployable/mismatched maker/yard Unsupported.
`DeploySiteAdmits`: cell-membership projection of native `deploy_site_admits`
(which has no cell argument): after the same terms/candidate visibility checks,
answers 1 only at the own maker's current cell when that site admits, and 0 for
other currently visible cells (fogged candidate HIDDEN); native site admission
is exactly the `DeployAdmitsAt` gate at the maker's current cell. It is not a
claim about queried cells elsewhere and never reads foreign/hidden state.
SDK: props 433/434; `deploy_admits_at_available()` /
`deploy_site_admits_available()`; `Find::cells().of_type(yard_type)
.viewed_by_object(own_maker).deploy_admits_at()` and `.deploy_site_admits()`
(`DeployAdmitsAt == 1` / `DeploySiteAdmits == 1`). Cell reads have no direct
get type/viewpoint parameters; use those Find queries. Host test source
(NOT_RUN) `standard_deploy_admits_cell_facts_are_own_visible_maker_only` covers
clean 3x3 YARD admission 1, DeploySiteAdmits membership 0 at another visible
cell, fogged candidate HIDDEN, non-deployable own TANK / non-building yard /
foreign viewpoint Unsupported, visible enemy blocker 0, path-grid missing
Unsupported, cloaked hidden occupant 0 and Compatibility missing
attributes. Residual HOOK: `deploy_clearable_blockers` list/multi-unit lift,
full world occupancy behind fog, hidden/disguised occupant resolution, arbitrary
yard-type native low-level query, and full MCV deploy/self-deploy command
admission remain out of scope; Find page/area budget is not proof of absence.
Round26 deploy safe-subset precision corrections (no ABI count change: 435 = 0..434,
433/434 unchanged):
(1) Walkability: native `Observation::deploy_admits_at`/`deploy_site_admits` ->
`Simulation::deploy_site_admits_at` -> `can_place_building_at` ->
`is_clear_to_build` never calls `PathGrid::is_walkable`; foundation admission
uses terrain/land buildability, overlays, occupancy and playfield (plus ToTile
aggregation). `path_grid` is required in 433/434 only as authority for
`LiftedUnit::of(maker)` ground-occupation lift; blocking a buildable foundation
cell in PathGrid (test blocks (11,11) in the 3x3 footprint) does not refuse
admission. Host test updated to prove this.
(2) Origin convention: native `deploy_site_admits_at` calls
`deploy_origin_from_unit_cell` (foundation `w>2 || h>2` shifts NW one with
wrapping; 2x2 keeps the unit cell), matching `world::deploy_origin` and actual
`UnitClass::Deploy`. `mcv_deploy::try_to_deploy` uses unconditional `(-1,-1)` for
its separate AI fallback site search; it is not the origin convention of
`Observation::deploy_admits_at`/`deploy_site_admits`, so 433/434 intentionally
match the Observation/actual-deploy formula (documented divergence). Tests cover
2x2 at unit cell (16,16) with correct origin, 4x4 at (24,10) shifting NW to
(23,9), 2x2 origin (0,0) -> 0, and 4x4 at (0,28) wrapping to off-map origin
(-1,27) -> 0.
(3) PlaceAnywhere ACL: native `can_place_building_at` returns true before
terrain/occupancy checks; the safe gate now still requires candidate+all
foundation cells on-map/currently visible and terrain/path-grid/overlay/playfield/
fog authority present, then returns 1 without occupancy reads. Fogged footprint
is HIDDEN (never 1); off-map footprint conservatively 0; visible occupant is
ignored as native PlaceAnywhere does. Test covers hidden PlaceAnywhere footprint
HIDDEN and fully visible footprint with a visible enemy blocker -> 1.
(4) Occupant helper unified: `cells::Reader::placement_occupant_known` is now
`pub(super)` and the deploy gate calls the same helper as placement previews;
both cloaked (Unseen) and disguised (Disguised) occupants answer Unsupported.
Tests cover cloaked and disguised occupants inside a visible footprint.
Status: ABI remains 435 (0..434); all tests NOT_RUN; no events/triggers changes.
Round28 superweapon public facts (append-only StandardPlayer properties 435..437;
total properties now 438 = 0..437): `SuperTargetAdmits` (435, Cell),
`SuperAffected` (436, Object), `SuperCaptureEligible` (437, Object).
Query shape: add `View.super_weapon` populated by `query_view` when
`type_ref` is a SuperWeapon TypeRef (`NAME_SUPER_WEAPON`). Cells and Objects
queries now accept that TypeRef as a typed superweapon parameter, with strict
clause allowlists to avoid polluting existing property semantics: a SuperWeapon
Cells query accepts only `SuperTargetAdmits` property clauses; a SuperWeapon
Objects query accepts only `SuperAffected`/`SuperCaptureEligible`/`Owner`
property clauses. Existing TechnoType type_ref behavior is unchanged; other
property clauses with a SuperWeapon type_ref are rejected Invalid; direct get
has no superweapon parameter -> Unsupported.
`SuperTargetAdmits`: resolves valid SuperWeapon TypeRef index/name/type and
interned type; requires resolved terrain/on-map cell and current seat sight
(fogged/revealed-only HIDDEN; off-map NotFound); native
`is_cell_in_playfield` semantics (bounds None true, else height-aware) else 0;
unknown/missing type or interned name Unsupported. Calls native
`super_weapon_target_check(rules, seat_house, sw_type, cell, false).is_ok()` for
stock/non-policy types (1/0; extension kind InvalidPayload -> 0 as native).
Ares target-policy types (ares_form && super_weapon_target_policy Some) answer
Unsupported conservatively because native prepare scans hidden designators/
inhibitors/occupancy without a seat-view gate; documented residual.
Safe validation applies before the native call only for visible cells/own seat
house; hidden/foreign state is never exposed.
`SuperAffected` (436): own or currently visible non-disguised observable objects;
own/foreign gates use native super_actor_observable_read (live, non-limbo,
health>0, visible, non-invisible/invisible_in_game, not fully cloaked without
sensor); unseen Gone, disguised HIDDEN. Stock non-Ares returns true for every
observable actor; Ares form requires metadata targeting.affects_house intersects
`ares_house_relation(seat_house, entity.owner)` and `techno_affected` for the
entity cell/land/kind; missing metadata -> 0 (native false); unknown SuperWeapon
type -> Unsupported.
`SuperCaptureEligible` (437): same observable object gate; cases: unknown type
Unsupported; not observable or `can_be_perma_mind_controlled` false -> 0; stock
non-Ares -> 1; Ares form requires native subset: dominator capture/permanent
flags, controlled/permanent capture flags, not driver_killed, promotion
abilities psionics_immune false, and super_affected true; missing metadata/type
-> 0; hidden/disguised never reach helper. Uses public rules/visibility only;
no hidden object reads.
SDK: props 435..437; availability `super_target_admits_available()`,
`super_affected_available()`, `super_capture_eligible_available()`; Find helpers
`Find::cells().of_type(TypeRef::super_weapon(name)).seen_by(me).super_target_admits()`,
`Find::objects().of_type(TypeRef::super_weapon(name)).seen_by(me).super_affected()`
and `.super_capture_eligible()`. Host test source (NOT_RUN)
`standard_super_target_affected_and_capture_facts_are_public_acl_safe` covers
visible target cell 1, fogged HIDDEN, unknown/non-SW type Unsupported, cell/object
pollution rejection, own/visible/hidden/disguised affected/capture rows, immune
vs normal capture eligibility, direct get Unsupported, unknown sw object query
Unsupported and Compatibility. Ares metadata paths are implemented source-only
(NOT_RUN; no Ares metadata test fixture in this round).
Remaining 6 GAP_ABI evaluation (no stub, remain GAP_ABI/HOOK):
`deploy_clearable_blockers` requires a list of own blocker identities and
multi-unit LiftedUnit admission, not a single scalar; scalar count would lose
identity and hidden-world occupancy remains out of scope. `known_direct_counter_fire`
returns a complex FireEstimate/selected-slot/naval result, not a safe scalar;
existing 412/414/415 per-pair facts remain. `visible_threat_candidates` is a
global visible weapon-reach radius/candidate list, not a single property;
existing per-pair facts remain. `conversion_result` needs command-feedback
attempt/journal/ConversionKind parameters absent from Query/property shape.
`initial_map_intel` is deliberately NOT exposed (frozen ore/enemy building prior
would leak unexplored map state; ACL public facts already MapWidth/MapHeight/
Playfield*/HasGroundGrid/Passable.*/Zone.*/InPlayfield). `naval_site_exists` needs
full Placement::probe_cell_for preflight sweep (safety/reserved lanes/crowd/
strike/placement admission), not safely reducible to a scalar/cell property.
F3 errand positive effect events (append-only StandardPlayer events 1070..1073;
not properties): `SuicideDetonated`(1070), `BombExploded`(1071), `C4Planted`(1072)
and `C4Exploded`(1073). Exact own-seat payload: `house` = actor/planter owner
array index, `subject` = actor/planter raw serial, `other` = target/carrier/
building raw serial (authenticated own or currently visible non-disguised at
effect time; hidden/foreign target IDs never published), `id` = actor
TechnoType low ID, `cell` = target cell reference, `value`/`value2` reserved 0,
`frame` = actual binary effect tick. Raised only at real native effect/completion
sites: suicide weapon self-damage commit (`world_fire.rs` suicide arm);
Ivan/bomb carrier blast commit (`bomb.rs::bomb_detonate` /
`bomb_detonate_in_run` after `take_bomb_blast`, actor = retained original
planter); actual C4/Saboteur charge plant writes (`c4_plant.rs` normal C4 arm and
`world_orders.rs` Saboteur caller); and C4 expiry forced C4Warhead damage commit
(or bridge-hut C4 collapse) in `tick_pending_building_detonation` with retained
C4 planter. Commands, predictions, disappearance, timeout, C4/bomb disarm/clear
and foreign/illegal payloads never raise these; non-standard/Compatibility seats
do not see these event kinds (`has_kind`/trigger_create Unsupported). SDK
`Event::SUICIDE_DETONATED`/`BOMB_EXPLODED`/`C4_PLANTED`/`C4_EXPLODED` constants
and `standard_player::errand_effect(event, own)` decoder -> `ErrandEffectFact`
(`kind`, actor/target/type/cell/at frame). Residual HOOK: if the planter entity
has already expired (BombBlast.planter None or C4 source forgotten), the event
is conservatively not raised (no forged actor/owner); PostMortem with no retained
source and Ares SpyEffect.Sabotage with no planter emit no C4Planted; BombDisarm/
C4 disarm/clear are cancellations and intentionally never emit positive events.
`initial_map_intel`: native frozen ore/building prior is deliberately NOT
exposed (unexplored enemy buildings would leak); only static public map facts
already covered by `MapWidth`/`MapHeight`/`Playfield*`/`HasGroundGrid`/
`Passable.*`/`Zone.*`/`InPlayfield` are available.
Properties 320..437 are `standard_only_property`: only a StandardPlayer seat sees them, a merely
visible foreign object answers the seat refusal tuple `(0, Status::Refused)`
(the Host `HIDDEN` constant), an unseen object `Gone`, and other modules
answer `Unsupported`. `ActiveWeapon`/`OccupiedReach` join the
seen-object allowlist. `ImpactCell`/`Homing` are readable only for a
projectile the seat already sees (own, allied or over a cell in current
sight); `Source`, `Target` and raw data stay own-only. `BuildingRepairing` is
read inside the same own-only block as `Controller`..`InvulnerabilityLeft`
and is intentionally not added to `READABLE`/`SEEN_OBJECT` (foreign switches
never cross the seat boundary).

StandardPlayer `find` over scope `Projectiles` (9) is now admitted and runs
through the same seat gate: only own/allied/in-sight bullets are listed and
their clauses read through the seat. The other simulation-only scopes stay
`Refused`. Compatibility modules keep `Refused` for scope 9. `Warping`,
`InvulnerabilityLeft`, `Controller`/`ControlledByOwn`/`ControlImmune`,
`FactoryHandoff`, `RepairBay`/`Repairing` follow the native observation
definitions (`own_warp_in_progress`, `own_invulnerability_left`,
`controlled_by_own_controller`, `own_control_immune`, `own_factory_handoff`,
`own_repair_contact`, `own_repair_service`).

### Round29 old ABI GAP_ABI resolution (no ABI count change: 438 = 0..437)

Round29 resolves the 13 legacy ABI properties found by the Round27 interface triage: `Side` (80), `IsCivilian` (89), `Kills` (90), `Losses` (91), `Inaccurate` (125), `Arcing` (126), `Shadow` (127), `MapId` (143), `Script` (144), `Cursor` (145), `Succeeded` (146), `MemberCount` (147), `RechargeTime` (150). All keep their existing IDs: no property is added, removed, renamed or stubbed; `PROPERTIES` and the SDK stay at **438 (0..437, last `SuperCaptureEligible`)**, and none of these old IDs is added to `standard_only_property` (they remain old ABI properties readable by Compatibility seats where the Host has a handler). Round28 append-only properties 435..437 and the remaining 6 NATIVE-OBS GAP_ABI items are unchanged (see below).

| ID | Property | Host result | Standard seat ACL / suggested interface status |
| --- | --- | --- | --- |
| 80 | `Side` | `house_property` returns `HouseState::side_index()` (i32) from the new `"Side"` branch. | `PUBLIC_HOUSE` (all seats): own/foreign Ok; missing house Gone; Compatibility Ok. Old Hosts Unsupported. Suggest PARTIAL (real read, tests NOT_RUN). |
| 89 | `IsCivilian` | `house_property` returns native `house_type_is_civilian(interner, houses, house_id, rules)` = house type country side equals the rules `Civilian` side (not `HouseState::side_index`; preserves native missing-Civilian-side None==None behavior). | `PUBLIC_HOUSE` (all seats): own/foreign Ok; missing house Gone; Compatibility Ok. Old Hosts Unsupported. Suggest PARTIAL. |
| 90, 91 | `Kills`, `Losses` | `house_property` returns `HouseState::kills()` / `losses()` (units + buildings killed/lost, u32 widened to i64). | Own house Ok; foreign house HIDDEN for StandardPlayer/ClientView; Compatibility Ok; missing house Gone. Old Hosts Unsupported. Suggest PARTIAL. |
| 125, 126, 127 | `Inaccurate`, `Arcing`, `Shadow` | `props.rs::type_property` gains a `NAME_PROJECTILE` branch using `rules.projectile_at(id)` and returns the parsed projectile bools (1/0; `Shadow` INI default true). Unknown projectile ID is Invalid; other property names Unsupported. | Public type/rules data for every seat (StandardPlayer/ClientView/Compatibility Ok). Old Hosts Unsupported. Suggest PARTIAL. |
| 150 | `RechargeTime` | `supers.rs::super_weapon_property` returns the current effective frames `instance.recharge_time(sw)` (Super+0x24 custom value when set, else type `RechargeTime=`), matching `SuperClass::GetRechargeTime`. | Own superweapon Ok; foreign super HIDDEN; missing/un-granted Gone. RFC 7.9 marks it W / action 132; this round implements read only (no Host action-132 writer; StandardPlayer set Refused; Compatibility bot set Refused; Mod write stays Unsupported). Old Hosts Unsupported. Suggest PARTIAL. |
| 143 | `MapId` | ACL_RESTRICTED, no public read. Tag handles do not exist yet (RFC References); map trigger IDs belong to simulation-private stock map trigger definitions, not module triggers, and `ModuleTrigger` has no map ID field. `trigger_property` now explicitly answers `Refused` for `MapId` on a module trigger handle instead of inventing an ID. | StandardPlayer and ClientView uniformly return HIDDEN ((0, Refused)) for MapId/Script/Cursor/Succeeded/MemberCount on every object reference (trigger and never-issued handles alike, so existence never leaks); StandardPlayer set is Refused; ClientView trigger handles HIDDEN; Teams/Triggers/Tags find scopes (4/5/6) are Refused with an empty page for StandardPlayer and ClientView. No new handle kind/scope/property ID. Suggested interface status ACL_RESTRICTED. |
| 144, 145 | `Script`, `Cursor` | ACL_RESTRICTED, no public read/write. RFC 7.9 marks both as W on Team; RFC References states teams and tags have no handles yet, Host has no Team ref kind, no Team property handler and no Team script/cursor writer. | StandardPlayer set is Refused; StandardPlayer/ClientView read on any object reference is HIDDEN ((0, Refused)); Team find scope (4) is Refused/empty; no fake team state. Suggested interface status ACL_RESTRICTED. |
| 146, 147 | `Succeeded`, `MemberCount` | ACL_RESTRICTED, no public read. Team state is simulation-private and teams have no handles yet; no Team property handler is added and no count/state is fabricated. On a module trigger handle these names still answer Unsupported (not a trigger field). | StandardPlayer/ClientView read on trigger and unknown object handles is HIDDEN ((0, Refused), uniform, no existence leak); StandardPlayer set Refused; Team find scope (4) Refused/empty. Suggested interface status ACL_RESTRICTED. |

**SDK**: old `Prop` constants unchanged (`props.rs` still 438 aligned); `standard_player.rs` gains documented read helpers `house_side`, `house_is_civilian`, `house_kills`, `house_losses`, `projectile_inaccurate`, `projectile_arcing`, `projectile_shadow`, `own_super_recharge_time` (old Hosts answer Unsupported; no misleading has_kind availability probe for old IDs) plus a unit test fixing the 13 IDs (80, 89, 90, 91, 125, 126, 127, 143..147, 150). ACL_RESTRICTED SDK docs state Team/Tag have no handles and those IDs must not be used for public reads.
**Tests (source only, all NOT_RUN)**: `standard_reads_tests.rs` adds `standard_old_house_and_projectile_facts_are_acl_safe` (own/public/foreign house Side/IsCivilian/Kills/Losses, missing house Gone, StandardPlayer vs Compatibility, projectile Shell/Arc flags, unknown projectile Invalid, wrong property Unsupported), `standard_old_super_recharge_time_is_own_only_and_read_only` (own 1000 -> custom 400, foreign HIDDEN, missing Gone, StandardPlayer set Refused, Compatibility own Ok/set Refused), and `standard_old_trigger_tag_team_properties_are_acl_restricted` (StandardPlayer seat gate returns HIDDEN (0, Refused) for MapId/Script/Cursor/Succeeded/MemberCount on trigger and never-issued object handles, set Refused, find scopes 4/5/6 Refused/empty; module trigger owner gets explicit MapId Refused while Enabled/Repeat still work and Team-only names remain Unsupported).
**Static checks**: modified Rust files parse-only `rustfmt --edition 2024 --emit stdout` exit=0 (Host `props.rs`, `mod.rs`, `supers.rs`, `triggers.rs`, `standard_reads_tests.rs`; SDK `standard_player.rs`); `python worklogs/host-sdk/static_check.py` exit=0 (no error/FAIL/Traceback); `git -C work/vera20k diff --check` and `git -C work/wasm-sdk diff --check` clean (only existing CRLF notices); ABI/SDK 438 items aligned 0 mismatch. All execution states **NOT_RUN**; no cargo/rustc/build/test/WASM/real-machine/Sim-bench/Dev120.

**Round28 record (unchanged)**: properties 435 `SuperTargetAdmits` (Cell), 436 `SuperAffected` (Object), 437 `SuperCaptureEligible` (Object) remain append-only StandardPlayer properties in `standard_only_property`; Ares target-policy `SuperTargetAdmits` stays conservatively Unsupported; Ares metadata/dominator paths are source-implemented but untested (NOT_RUN). **Remaining 6 GAP_ABI items unchanged, no stub IDs**: `deploy_clearable_blockers`, `known_direct_counter_fire`, `visible_threat_candidates`, `conversion_result`, `initial_map_intel`, `naval_site_exists` (all remain GAP_ABI/HOOK).

### Round31 append-only semantic state properties + truthfulness/ACL fixes (ABI 466 = 0..465, last `Psycho`)

Round31 adds 28 append-only StandardPlayer-only properties **438..465** (`RadiationLevel` 438, `RadiationExposed` 439, `VisibleGasCloud` 440, `GasDensity` 441, `BerserkActive` 442, `BerserkRemaining` 443, `TemporalTargeted` 444, `TemporalWarpRemaining` 445, `EmpActive` 446, `EmpRemaining` 447, `Operational` 448, `OperationalReason` 449, `EffectiveArmorMultiplier` 450, `EffectiveFirepowerMultiplier` 451, `EffectiveSpeedMultiplier` 452, `EffectiveROFMultiplier` 453, `EffectiveWeaponRangeMultiplier` 454, `AttachEffectActive` 455, `AttachEffectCount` 456, `AttachEffectRemaining` 457, `InvulnerabilityKind` 458, `ForceShieldActive` 459, `IronCurtainActive` 460, `Prone` 461, `Webbed` 462, `WebRemaining` 463, `FearLevel` 464, `Psycho` 465). All 28 are added to `abi::standard_only_property`; they are read-only, no action/write/path/type is added, and no Cheat tier/tier ID/attribute exists. Compatibility/Mod/Map modules answer `has_kind(TABLE_PROPERTY)=false` and `get=Unsupported`; unseen objects/cells answer `Gone` (missing/off-map) or `HIDDEN` where no ABI object exists (fogged cell); no hidden source/owner/anim/particle identity is returned.

`standard_only_property` range/count (computed against `PROPERTIES`, including the dynamic `NativeFactory.*` and named `Factory.*` families): the pre-Round31 set is **184 IDs = 252..317 + 320..437** (`ActiveWeapon` 318 and `OccupiedReach` 319 remain outside); adding 438..465 gives **212 IDs = 252..317 + 320..465** (the earlier paragraph describing 320..437 is the historical Round28 state and remains accurate for that span). Both counts still include the reserved 333 and 334, which have left the list.

**Semantics / ACL (all Host reads; tests ONLY source, NOT_RUN)**
- 438 `RadiationLevel` (Cell): current-sight cells only, `radiation().damaging_level(cell, rules.radiation.level_max).max(0)`; fogged/revealed-only HIDDEN; off-map NotFound; no site/source leak.
- 440/441 `VisibleGasCloud`/`GasDensity` (Cell): current-sight live GasCloudSys particles behaving as Gas, marked-for-deletion excluded, cell coords `>>8`; visibility gate first; count is truth, no particle id/source.
- 439 `RadiationExposed` (Object): own or currently-visible non-disguised object; active, not in limbo, cell damaging level > 0 and category Infantry/Unit/Aircraft (structures only in Phobos builds); unseen/missing Gone, hidden/disguised HIDDEN.
- 442/443 `BerserkActive`/`BerserkRemaining`: active bool is own/visible; remaining is own-only exact `BerserkState::timer()`; foreign Remaining HIDDEN; distinct from infantry `Psycho`.
- 444/445 `TemporalTargeted`/`TemporalWarpRemaining`: targeted bool is own/visible `is_warped()`; remaining own-only exact chain-head link `warp_remaining()`, otherwise own link value; 0 only when not targeted, and Unsupported (Unknown) when targeted but the head/link remainder does not resolve; foreign Remaining HIDDEN.
- 446/447 `EmpActive`/`EmpRemaining`: active bool own/visible; remaining own-only exact `emp_remaining()` (raw timer); foreign Remaining HIDDEN.
- 448/449 `Operational`/`OperationalReason`: boolean own/visible; reason own-only with precedence 2 (PoweredBy unpowered), 1 (status offline), 4 (structure derelict latch), 3 (structure offline), 5 (Ares toggled-off offline), else 0; legacy `Online` unchanged.
- 450..454 `Effective*Multiplier` (Object, own-only): Q16.16 fixed point (`(value*65536).round()`); Armor = effective attached/crate armor * module modifiers around Phobos armor stage; Firepower = effective firepower * module firepower effects; Speed = effective speed * speed effects; ROF = attached ROF * ROF effects * crate ROF factor; Range = crate range factor * module RangeMultiplier * active Phobos range multipliers (allow/disallow weapon lists non-empty -> Unsupported; **Round32**: non-zero module flat `Stat::RangeExtra` or active Phobos flat ExtraRange -> Unsupported, see Round32 section); non-finite -> Unsupported. These stages are not claimed to be a complete native effective-stat solver beyond the documented composition.
- 455..457 `AttachEffectActive`/`AttachEffectCount`/`AttachEffectRemaining`: all own-only (foreign/unseen/disguised HIDDEN/Gone; numeric/no-animation or delayed-pending entries are not legally observable to foreign). **Round32**: Count/Active/Remaining use Ares AttachEffects in-force entries + Phobos `active_effects` only (pending/delayed/offline excluded; see Round32 section); Remaining = shortest positive remaining, -1 when count>0 but no positive remaining (unknown sentinel, never 0), 0 only when none.
- 458..460 `InvulnerabilityKind`/`ForceShieldActive`/`IronCurtainActive`: own-only (foreign/unseen/disguised HIDDEN/Gone); active only while timer is live; Kind 0 none / 1 IronCurtain / 2 ForceShield; no raw timer. A visible foreign object uses the existing public `VisibleEnemyInvulnerable` bool; exact kind/timers are not exposed to foreign.
- 461..465 `Prone`/`Webbed`/`WebRemaining`/`FearLevel`/`Psycho`: Prone/Webbed own/visible; WebRemaining/FearLevel/Psycho own-only; non-infantry answers 0; Webbed uses frame remaining > 0; unseen Gone; foreign private fields HIDDEN.

**First-batch truthfulness fixes (no new IDs, no old-ID renumber)**
- `Parasite` (185) stays the object whose parasite holds this one, 0 for none, for maps, mods and compatibility bots. A StandardPlayer seat gets that reference for its own object only while it can see the parasite, HIDDEN otherwise; foreign objects stay HIDDEN and unseen Gone; `HasParasite` answers yes or no.
- `props.rs` string `Name` now supports `Ref::House(index)` reading the house public interned name (`house.name()`), missing house Gone; type `Name` unchanged; StandardPlayer `mod.rs` public-text gate admits `Ref::House(_) && name=="Name"` without exposing bot metadata/digest.
- `mod.rs` adds the 8 Round29 old reads (`Side`, `IsCivilian`, `Kills`, `Losses`, `RechargeTime`, `Inaccurate`, `Arcing`, `Shadow`) to `READABLE` so `has_kind` is truthful for current Hosts (old Hosts answer false; SDK availability helpers are meaningful). The seven Appendix 7.2 properties `TargetPriorityMultiplier` 44, `DamageReceivedExtra` 47, `ReflectDamagePercent` 48, `RevengeWeapon` 49, `PenetratesForceShield` 60, `LaserTrailType` 64, `PowerOutage` 65 remain unwired: not in READABLE, `has_kind(TABLE_PROPERTY)=false`, get/modify Unsupported. `sim/ext_state/modifiers.rs` module docs now state the module/Phobos stages are partial and list these seven.
- `world::building_power_entity` gains `building_derelict()`; `particles::ParticleSystemStore` gains `gas_cloud_density_at(rules,x,y)`; `Houses` public name helper remains unchanged.

**Third-batch superweapon / ACL corrections**
- Dominator `announced_pending_strike()` now requires `anim.is_some()` in addition to `ares_super.is_none()` and Started/Rising: a failed/missing warning animation cannot expose the target cell. Existing tests with announcements now pass `Some(1)`; a new test asserts status-only with `None` answers 0.
- Lightning `LightningStorm::announced_strikes()` iterates the primary storm and every `more` concurrent instance; `observed_superweapon_strike_at` and `public_stock_strikes` use that iterator (multi-instance warnings included); a cfg(test) `push_more_for_test` helper supports the source test.
- In `standard_reads.rs`, Ares/ares-form rules answer `(0, Status::Unsupported)` for `StrikeKind`/`StrikeRadius`, all `Strike*Damage` estimates before any warning/visibility read; reserved `StrikeSaleForecast` returns Unsupported on own reads (never a fabricated 0/-1).
- Nuclear PSIWARN over fog: `cell_read`/damage fog gates call new `psi_nuke_warning_at(x,y)`, which accepts only unfinished `PSIWARN` anims where `psi_warning_detected_by(seat_house, anim, rules)` is true and the anim cell matches. Dominator/Lightning still require current cell sight inside their observers; no anim/source identity leaves the Host.
- `ModuleOffer::SuperWeaponLaunched.cell` is now `Option<(u16,u16)>`; `raise_module_super_weapon_launched` receives `&DomainClaims` and keeps the target cell only when the listening trigger source is `Bot(seat)` with `claims.bot_house(seat)` equal to the launching house (both StandardPlayer and Compatibility); Map/Mod/mod-layer sources always false. Foreign launches therefore have `cell: None` inside the offer before conversion/filtering/callbacks. `fire.rs` clones claims before the raiser and passes it.

**ABI / SDK**
- `work/vera20k/crates/wasm-ext/abi/src/lib.rs`: PROPERTIES now **466 (0..465)**; 438..465 appended in order, last `Psycho`; all added to `standard_only_property`.
- `work/wasm-sdk/rust/vera20k-sdk/src/props.rs`: 466 aligned constants 438..465.
- `work/wasm-sdk/rust/vera20k-sdk/src/standard_player.rs`: 8 Round29 availability helpers (`house_side_available`, `house_is_civilian_available`, `house_kills_available`, `house_losses_available`, `projectile_inaccurate_available`, `projectile_arcing_available`, `projectile_shadow_available`, `own_super_recharge_time_available`) + 28 documented Round31 readers and 28 `*_available()` helpers (all `sys::has_kind(2, Prop::X.0) != 0`); unit test fixes IDs 438..465.
- `work/wasm-sdk/rust/vera20k-sdk/src/lib.rs`: `Find::radiation()` (`RadiationLevel > 0`), `Find::gas_clouds()` (`VisibleGasCloud == 1`); `strike_warnings` docs note Ares Unsupported, Dominator real anim requirement and all Lightning instances.

**Tests (source only, NOT_RUN; not compile-checked because cargo/rustc are forbidden)**
- `standard_reads_tests.rs` adds `round31_first_batch_contract_truthfulness_and_acl`, `round31_state_properties_are_acl_safe`, `round31_strike_warning_delayed_channels_are_acl_safe`; existing Dominator notification fixtures in `standard_strike...` use `Some(1)` anim option. Source covers Parasite bool/no raw eater, House Name own/foreign/missing, has_kind for Round29/unwired/new props, Compatibility gates, cell radiation/gas baseline visibility/HIDDEN/NotFound, Berserk/EMP/Temporal/Operational/Effective/AttachEffect/Invulnerability baseline states, Dominator None vs Some, Lightning multi-instance, Ares Unsupported paths.
- **Remaining / not done**: dedicated positive fixtures for real radiation sites and real gas particles; positive/negative infantry 5-property fixture (`Prone`/`Webbed`/`WebRemaining`/`FearLevel`/`Psycho`) beyond baseline zero checks; dedicated PSIWARN-in-fog detection and SuperWeaponLaunched foreign/own cell-offer tests; `TemporalWarped`/`TemporalErased` state names (intentionally not allocated this round), Cheat tier/instant channel (not approved/not added), M14-M18/M20 and other HOOK items (not in this batch); IDs 466..480 remain unallocated; no runtime validation of the new test fixtures (semantic compile may still need fixes when execution is permitted). All execution states **NOT_RUN**; no cargo/rustc/build/test/WASM/real-machine/Sim-bench/Dev120.

**Static checks (Round31 final)**: all 15 modified Rust files parse-only `rustfmt --edition 2024 --emit stdout` exit=0 (`props.rs`, `mod.rs`, `standard_reads.rs`, `standard_reads_tests.rs`, `building_power_entity.rs`, `particles/mod.rs`, `psychic_dominator.rs`, `lightning_storm.rs`, `event_types.rs`, `modifiers.rs`, `fire.rs`, ABI `lib.rs`, SDK `props.rs`/`standard_player.rs`/`lib.rs`); `python worklogs/host-sdk/static_check.py` exit=0; `git -C work/vera20k diff --check` / `git -C work/wasm-sdk diff --check` exit=0 (only existing LF/CRLF warnings); ABI/SDK 466 vs 466 normalized mismatch 0, last `Psycho`, new 438..465 all aligned. Root `MECHANISM-COVERAGE.csv` was not edited by host-sdk.

### Round32 semantic tightening (no ABI change: 466 = 0..465, last `Psycho`)

Round32 is a Host/SDK-only tightening of Round31 properties 454/455..457/448; no ID, name, table row or Cheat tier/attribute is added or renamed.

- **454 `EffectiveWeaponRangeMultiplier` flat `ExtraRange`**: native composition (`range_with_attach_effects`) multiplies by each active Phobos `WeaponRange.Multiplier`, then adds `cpp_i32(sum(WeaponRange.ExtraRange) * 256.0)` leptons after all multipliers; module `WeaponRangeExtra` is likewise a flat additive in leptons (`module_range_terms()`). Since 454 is a pure Q16.16 multiplier with no weapon base range, an active Phobos effect with nonzero `weapon_range_extra_range` or a non-zero module `Stat::RangeExtra` term can no longer return a value that silently omits the additive term: the Host now returns `(0, Status::Unsupported)` (Unknown). Active range effects with non-empty weapon allow/disallow lists remain `Unsupported`; non-finite results remain `Unsupported`; otherwise the same crate Range factor * module RangeMultiplier * generic active Phobos multiplier product is returned (own-only, foreign HIDDEN). This supersedes the Round31 line saying flat ExtraRange was merely excluded from the output.
- **455..457 `AttachEffectActive`/`AttachEffectCount`/`AttachEffectRemaining` active filtering**: Phobos now counts and measures only `AttachEffectList::active_effects(effects)` (the same `IsActive` predicate used by stat folds: `is_online`, delay/current_delay==0, initialized, not queued for refresh, and terminal effects with nonzero remaining), gated by `rules.phobos()`. Pending initial-delay, re-creation delay, refresh-delay, uninitialized and offline Phobos instances are excluded from Active/Count/Remaining. Ares `entries()` are the in-force list (entries are pushed only at admission and removed on expiry in the same frame); `AttachedEffect` has no per-entry delay/announce field, and the separate Ares `self_effect: SelfEffectState::Pending` is not in `entries()` and therefore not counted until admitted. **HOOK/limitation**: if Ares exposes a per-entry pending/announce state distinct from `entries()` in the future, revisit; currently no such API exists. All three remain own-only (foreign/unseen/disguised HIDDEN/Gone); Remaining is shortest positive active remaining, -1 when active count > 0 with no positive remaining, 0 only when no active instance.
- **448/449 `Operational`/`OperationalReason` consumer composition**: Host handler comment and SDK `operational` docs now state explicitly that `Operational` covers only status offline / PoweredBy / building online+derelict+Ares toggle, and does NOT include house LowPower, EMP or Temporal targeting. Consumers must combine `Operational` with `EmpActive` and `TemporalTargeted` (and their own house-power check) and must not treat `Operational=true` as can-fire or full capability. No semantic change to the ABI values themselves.
- **Tests (source only, all NOT_RUN, not compiled)**: `standard_reads_tests.rs` adds `round32_attach_effect_active_filtering_and_range_extra_unsupported`: custom Phobos rules with `AEMULT` (Duration=30, WeaponRange.Multiplier=1.5) and `AEEXTRA` (Duration=40, WeaponRange.ExtraRange=2); attaches both, initializes only AEMULT (AEEXTRA pending), recalculates Phobos stats, asserts AttachEffectActive=1, Count=1 (pending excluded), Remaining=30, EffectiveWeaponRangeMultiplier=98304, and composition reads Operational=1 with EmpActive=0/TemporalTargeted=0; then initializes AEEXTRA, asserts Count=2, Remaining=30 and EffectiveWeaponRangeMultiplier=(0, Unsupported). This is also a positive active-Phobos-effect path for the tightened behavior. A second new test, `round32_radiation_positive_exposure_and_fog_cell_are_current_sight`, uses a real `apply_radiation_detonation_for_test` site (rad_level=100, spread=10) and asserts a positive own-cell `RadiationLevel`, positive `RadiationExposed` for own and visible enemy, unseen enemy `(0, Gone)`, and HIDDEN for the fogged `(10,10)` cell even though the site covers it. No PSIWARN positive fixture was added (remaining).
- **SDK**: `standard_player.rs` doc comments updated for `operational`, `effective_weapon_range_multiplier`, `attach_effect_active/count/remaining` to match the above; no helper signatures, IDs or constants changed (`props.rs` remains 466; ABI/SDK normalized mismatch 0).
- **Static checks (Round32 final)**: modified Rust files parse-only `rustfmt --edition 2024 --emit stdout` exit=0 (`standard_reads.rs`, `standard_reads_tests.rs`, SDK `standard_player.rs`); `python worklogs/host-sdk/static_check.py` exit=0; `git -C work/vera20k diff --check` / `git -C work/wasm-sdk diff --check` exit=0 (only existing LF/CRLF warnings). Root `MECHANISM-COVERAGE.csv` not edited by host-sdk. All execution states **NOT_RUN**; no cargo/rustc/build/test/WASM/real-machine/Sim-bench/Dev120.


### Takeover 04 source proposal — engineering rule facts (ABI 469 = 0..468)

The previous strategy-filtered 367/390 IDs and names remain registered but
new StandardPlayer reads return Unsupported. No ID is reused. Proposed
append-only facts, subject to upstream ABI/version approval:

- 466 `EngineerTargetFlags` on a public TechnoType: bit 0 Building,
  bit 1 native effective engineer-repairable (including Ares override),
  bit 2 native considered-vehicle exclusion, bit 3 BridgeRepairHut,
  bit 4 CanBeOccupied, bit 5 Capturable. Non-building 0; invalid type
  NotFound. No object, owner, HP, candidate choice or hidden status is read.
- 467 `ConditionRedBits` on Global: resolved native f64 bits, transported
  unchanged in i64. No engineer repair recommendation is returned.
- 468 `EngineerCaptureLevelBits` on Global: resolved native stock f32 bits
  as unsigned 32-bit value in i64; Ares/ares-form Unsupported because the
  actual native actor-target action decides capture in that ruleset.

Rules support alternate guest thresholds and strategies. Ordering/selection
stays in Guest; exact actor pair and native order receiver remain in Host.
Rust SDK typed decoders and C#/AssemblyScript explicit numeric property
tables are synchronized to the candidate. No build/runtime tests executed.

### Takeover 05 source proposal — ordinary engineer repair entry and effect
Append-only candidate property **469 EngineerRepairsBuildingBy** uses the
ordinary stock native entry relationship (including passive occupiable cover),
not its cursor action and not the ConditionRed selection policy. Exact own
engineer viewpoint, own/current visible non-disguised building, live damaged
receiver, resolved repairable type, no bridge/1x1 undeploy; Ares unsupported.
Foreign passive 379 cursor ambiguity is Unsupported rather than a hidden
warp oracle. **1074 EngineerRepaired** is an own-seat house-wide receipt
emitted only after actual ordinary native health restoration, before engineer
consumption, with actor raw/type, legally observable receiver raw/type/owner
and cell; not a repair-switch event or order acknowledgement. Candidate ABI
IDs and payload pending upstream approval. No formal Rust or runtime checks.

## Occupancy, neutral garrison and Psychic Sensor observations (properties 489..494)

Append-only StandardPlayer-only properties 489..494 make the occupancy and neutral-entry gaps public-safe; total properties now 495 (0..494).

- `OccupantCount` (489, Object) and `OccupantCapacity` (490, Object): present members and total member capacity for a garrisonable structure (`CanBeOccupied=`, `MaxNumberOccupants=`) or an enterable Unit/Aircraft transport (`Passengers=`). Own objects and currently visible non-disguised passive neutral structures are readable; other foreign objects (including foreign transports) are HIDDEN so hidden cargo is never revealed; unsupported categories answer 0, unseen Gone and disguised HIDDEN. The existing generic `PassengerCount` / `TransportSpaceLeft` properties keep their previous own-only visibility semantics. SDK: `Prop::OccupantCount`, `Prop::OccupantCapacity`, `Techno::occupant_count()`, `Techno::occupant_capacity()` and availability helpers.
- `CanOccupyBy` (491, Object target building, viewpoint own infantry actor): 1 when an own building or a currently visible passive neutral (`MultiplayPassive=`) building with free room admits this own order-admitted infantry through native `building_can_be_occupied_by`; 0 for a valid refusal; hidden/disguised, non-passive foreign targets and foreign actor viewpoints HIDDEN. `CanGarrisonBy` remains own-only. SDK: `Find::objects().viewed_by_object(actor).can_occupy_by()`, `standard_player::can_occupy_by_available()`.
- `PsychicWarning` (492, Cell): 1 when a live unfinished detected `PsiWarning=` anim admitted by this seat's operational `PsychicDetectionRadius=` buildings is centered on the cell (the same public alert as `StrikeKind`'s nuclear PSIWARN path, even through fog for that cell); visible cells without one 0, unseen HIDDEN.
- `PsychicDetected` (493, Object foreign live Techno) and `PsychicIntentCell` (494, Object foreign live Techno): 1 / cell_ref of the Target or Foot destination sensed by this seat's operational PsychicDetection buildings under native `techno_intent_psychically_detected`; own/allied 0, unseen Gone, disguised HIDDEN; the hidden target object identity is not exposed. SDK: `standard_player::psychic_warning_available()`, `psychic_detected_available()`, `psychic_intent_cell_available()`, `Techno::psychic_detected()`, `Techno::psychic_intent_cell()`, `Cell::psychic_warning()`.

A module house that claimed `DOMAIN_ABILITIES` no longer receives the native passive-house building exception in `greatest_threat`: its computer infantry will not auto-acquire passive neutral buildings for capture/garrison conversion (which `computer_capture_building` already suppresses for a claimed module). This stops such units from falling back to ordinary fire on those buildings; the module must order the appropriate entry itself. Native computer houses without the claim keep the original capture/garrison auto-targeting.
