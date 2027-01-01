# RFC 0001: Wasm extension modules

[简体中文](../../zh-CN/rfcs/0001-wasm-extension-modules.md)

| | |
| --- | --- |
| RFC version | 0.6.14 |
| Status | Preview: implemented, not frozen |
| Created | 2026-11-16 |
| APIs | `vera:sim@1.0`, `vera:client@1.0` (preview) |

**Implementation status.** Version 0.1.0 describes the engine as implemented: phase 1 (`rules.wasm`, the control points included) and phase 2 (`ui.wasm` client modules) are in the engine, together with the Rust SDK and [TypeScript SDK](../wasm-modules/ts-sdk.md). Where the engine differs from earlier drafts, this text follows the engine. Design that is not implemented yet stays in the text and is marked "not implemented in 0.1.0" or carries tier `later` in the appendix. The API is a `0.x` preview (Process step 4): numbers, limits and layouts may still change before version 1 freezes.

## Summary

Mods and maps can ship a simulation module, `rules.wasm`, and a UI module, `ui.wasm`. The engine loads compiled modules in a sandbox. Simulation modules change gameplay through properties, variables, events and actions. Client modules build interfaces with nodes. Official SDKs target TypeScript and Rust: the Rust SDK ships with 0.1.0 and the TypeScript SDK is in progress. Other languages can target the [module ABI](#5a-languages-and-sdks). The [API appendix](0001-wasm-extension-modules-api.md) specifies function signatures, fixed layouts and numeric IDs. A module can register its own mechanics as INI names for modders who write no code (section 6h), and can play for a computer house or for the local player (section 6i). Players can also seat a bot module of their own choosing on a computer seat, so bots written by different people play each other in one match (section 6j).

## Goals

1. Let modders change gameplay and the interface without modifying the engine.
2. All players run the same simulation modules with identical results on every supported platform, including browsers, without desyncs.
3. Report module errors before a match and refuse to start. During a match, disable a faulty module, explain the reason to players and continue the match.
4. Modules have no file or network access. Simulation modules have no clock. Client rendering time is for display only. Meter work by operation count. Clients can read locally visible state and permitted variables. Simulation modules choose what their notifications disclose.
5. Preserve stock gameplay when neither the mod nor the map supplies modules or uses extension keys.
6. Modules used by only a few objects or types must not slow down battles with 20,000 units.
7. A Red Alert 2 modder can start from a template and see the result in game within minutes.

## Non-goals

- Native plugins (`.dll`, `.so`) or anything loaded outside the sandbox.
- Source code in the engine. The engine never parses, compiles or interprets a source language or embeds its runtime.
- Exposing engine internals such as memory layouts, native addresses, internal object indices, storage slots or the renderer's graphics API. Object handles are creation serials (section 5).
- Adding object types during a match.
- Replacing the stock trigger system. Modules extend it.
- Editing map terrain. Modules cannot place or remove overlays such as walls and bridges or change tiles. Stock actions that add or remove ore remain available.

## Terms

| Term | Meaning |
| --- | --- |
| Reference / handle | A reference identifies an object, type, cell, waypoint or global state. A simulation object handle is a creation serial that is never reused; trigger and modifier handles come from a band of their own (appendix, References). Client nodes use local serials. Zero is null. |
| Trigger / tag | A trigger contains events, filters and actions. Stock maps attach triggers to objects or cells through tags. Modules can also bind them directly. |
| Module trigger | A trigger created by a module, bound through `Wasm.Tags` or `trigger_bind`, or carrying a module action or decision handler. |
| Safe point | A point before a calculation, after its completion or after a batch commits, at which a trigger's immediate actions may run (section 5). |
| Frame / render frame | Game time is measured in simulation logic frames. A render frame is a local display cycle. Map distances use leptons, with 256 leptons per cell. |

## What a modder sees

### Files

```
Mods/MyMod/
  mod.ini        ; Needs= and other mod.ini keys. No module keys here.
  rulesmd.ini    ; [VeraWasm] API version, budgets and map policy. Binds tags to types.
  rules.wasm     ; Simulation module
  ui.wasm        ; UI module
```

A map declares its API and module sizes in `[VeraWasm]`. The `[VeraWasmRulesPack]` and `[VeraWasmUIPack]` sections hold compressed, base64-encoded data split across numbered lines. The `asset` tool embeds, extracts and validates the modules for loading. See the [appendix INI keys](0001-wasm-extension-modules-api.md#ini-keys) for keys, defaults and encoding.

Embedding sections do not depend on comments, empty sections, section order or key order, which map editors drop or rearrange on save. `asset` can re-embed and validate a map an editor has saved.

### Binding a trigger to a type

```ini
; The mod's rulesmd.ini
[E1]
Wasm.Tags=GIPanicTag     ; Every E1 receives this tag's trigger

[GIPanicTag]
Trigger=GIPanic

[GIPanic]
Event=TakeDamage
Where1=Subject.HealthPercent<30      ; All filter clauses must pass (section 6a)
Where2=Var(Subject,Panicked)=0
Action1=SetVar(Subject,Panicked,1)   ; Immediate atomic action: later damage to this E1 in the same frame fails Where2
Action2=Wasm:giPanic     ; Run giPanic in the mod's rules.wasm (section 2)
Repeat=Repeating         ; A TagRepeat value
```

Each E1 runs its own instance of `GIPanic` (section 7). Only an E1 below 30% health with `Panicked` equal to 0 delivers a record. The engine filters out damage to other E1s. The atomic `SetVar` action writes the variable when the trigger fires, so each E1 delivers just one record. Section 6a defines the syntax. Without a module, declare variables in `[VeraVars]` (not implemented in 0.1.0: variables are declared by a module's `vera.vars`). Map triggers edited in FinalAlert2 call module functions through action 1036 (not implemented in 0.1.0).

### Module code

Only the compiled module reaches the engine. Authors keep the source and compiler in their toolchain. Both official SDKs express the same behavior below: the Rust example uses the 0.1.0 SDK, the TypeScript sketches illustrate the design. For buildable examples, see the [TypeScript simulation tutorial](../wasm-modules/ts-tutorial.md) and [client tutorial](../wasm-modules/ts-ui-tutorial.md). Bind the type in either INI or code. With the INI above, register the named callback and omit trigger creation in code.

```ts
// TypeScript design sketch
import { Trigger, Event, Prop, Op, Techno, Mission, Var, VarTarget, ActionDef, Target, Rules,
         TakeDamageEvent, namedAction, onScenarioStart, onFrame, Every } from "@vera20k/sdk";

import { Panicked } from "./generated/vars";

function giPanic(e: TakeDamageEvent): void {
  Techno.setMission(e.victim, Mission.Hunt);   // One host call: set(subject, Mission, Hunt)
}
namedAction("giPanic", giPanic);       // String literal: the SDK extracts it at build time into vera.actions for INI lookup

onScenarioStart((): void => {
  Trigger.on(Event.TakeDamage)
    .bind(Rules.technoType("E1"))                  // One instance per E1 (section 7)
    .where(Prop.HealthPercent, Op.Lt, 30)
    .whereVar(VarTarget.Subject, Panicked, Op.Eq, 0)
    .immediate(ActionDef.setVar(Target.Subject, Panicked, 1))   // Atomic action runs when the trigger fires
    .enqueue(giPanic).done();                              // Calls trigger_create and trigger_bind
});

onFrame(new Every(15), (): void => {
  if (Var.local(3).get() != 0) {    // Red Alert 2 local variable 3
    // ...
  }
});
```

```rust
// Rust SDK (vera20k-sdk, no_std)
#![no_std]
use vera20k_sdk::prelude::*;

vera20k_sdk::vars! {
    static PANICKED: ObjectVar = ("Panicked", Private, 0);   // vera.vars
}
vera20k_sdk::named_actions! { GI_PANIC = "giPanic" => 1 }    // vera.actions: INI can call Wasm:giPanic

fn gi_panic(e: TakeDamageEvent) {
    let victim = e.victim();
    if PANICKED.get(victim) == Ok(0) {         // The SDK's where_var tests global variables only
        let _ = PANICKED.set(victim, 1);
        let _ = victim.set_mission(Mission::Hunt);
    }
}

fn start() {
    let Ok(e1) = TypeRef::techno_type("E1") else { return };
    let _ = Trigger::on(Event::TAKE_DAMAGE)
        .bind(e1)                                       // One instance per E1 (section 7)
        .where_prop(Prop::HealthPercent, Op::Lt, 30)    // where is a Rust keyword
        .enqueue(GI_PANIC)
        .done();                                        // Calls trigger_create and trigger_bind
}

fn check_waves() {
    if Var::local(3).get() != 0 {    // Red Alert 2 local variable 3
        // ...
    }
}

vera20k_sdk::on_scenario_start!(start);
vera20k_sdk::on_frame!(every = 15, check_waves);   // One on_frame! per module
vera20k_sdk::on_events!(GI_PANIC => gi_panic);     // Dispatches on_events records by key
```

Each SDK builds `rules.wasm` or `ui.wasm` with one command (the Rust SDK: `cargo build --release` for the wasm32 target with the allowlisted features). Functions such as `Techno.setMission` and `Trigger.on` are meant to be generated from the appendix tables. In 0.1.0 the Rust SDK is written by hand, and an engine test checks its property constants against the engine's property table (section 12). Each wrapper makes only the host calls listed in [appendix section 3](0001-wasm-extension-modules-api.md#3-sdk-mappings), usually exactly one (section 5a). The Rust SDK's crate is `vera20k-sdk`. The TypeScript package is `@vera20k/sdk`, in the [wasm-sdk](https://github.com/YuriPlanet/wasm-sdk) repository under `typescript`.

### Example: launch a nuke when the first unit fires

Bind a `Fire` trigger to the first unit on the map by creation serial. When it fires, the module action drops a nuke on its target cell.

```ts
// TypeScript design sketch
import { Trigger, Event, Find, Prop, Op, Category, Action, FireEvent,
         NO_HANDLE, onScenarioStart } from "@vera20k/sdk";

function nukeAtTarget(e: FireEvent): void {
  Action.nukeStrike(e.targetCell, e.house);   // Target cell captured at firing, one action call
}

onScenarioStart((): void => {
  const first = Find.objects()
    .where(Prop.Category, Op.Ne, Category.Building)
    .where(Prop.Category, Op.Ne, Category.Projectile)
    .first();                                    // One find: lowest creation serial, or NO_HANDLE
  if (first != NO_HANDLE) {
    Trigger.on(Event.Fire).bind(first).once().enqueue(nukeAtTarget).done();
  }
});
```

- A record is delivered only when this unit fires. Other units' firing sites check their own flag once and return (section 15).
- `.once()` fires the trigger only once. Omit it to launch a nuke on every shot.
- The object binding disappears with the object, so the trigger stops firing when the unit dies. The trigger itself stays in the trigger runtime until removed with `Trigger.remove` (section 7).
- INI cannot select an individual object. `Wasm.Tags` binds types. Select individual objects in code.

## Design

### 1. Two worlds

| | Simulation (`rules.wasm`) | Client (`ui.wasm`) |
| --- | --- | --- |
| Interface | `vera:sim@1` | `vera:client@1`, every function prefixed with `client_` |
| Runs on | Every machine in lockstep | Local machine only |
| Deterministic | Yes | No |
| Can change | Gameplay state through its engine owner | UI nodes, camera, cursor, local settings and sound |
| Affects gameplay through | Actions, property writes, variables, missions for any house's units, orders for computer houses and claiming a computer house's domains (section 6i) | Standard player orders and messages through the command stream, including playing for the local player (section 6i) |
| Engine side | `sim/` | `ui/`, `render/`, `audio/` |

The existing dependency rule applies. `sim/` never depends on `render/`, `ui/`, `audio/` or `net/`. The loader rejects a simulation module that imports `client_*` functions and a client module that imports simulation functions.

- Simulation to client requires no network traffic. The client reads visible state and variables its visibility permits. A simulation module uses `send_notify` to notify a target house's machine.
- Client to simulation uses only the command stream. Standard player orders undergo the usual input validation. Messages enter the command stream like player orders (section 10). Replays and network games observe both.

### 2. Module sources: mods and maps

Mods and maps use the same API and SDKs. The engine assigns their permissions.

| | Mod | Map |
| --- | --- | --- |
| Order | First | After the mod, following INI layering |
| `on_rules` | After `RULESMD.INI`, `LANGRULE.INI` and the mode layer | After the map layer, sees the mod's results |
| Operation budget | Declared in the mod's `[VeraWasm]`, capped by the engine | Smaller by default, can be raised by the mod's `[VeraWasm]` |
| Size | Subject to file size limits | Subject to an embedding limit |
| UI | Can replace or rearrange the match interface | Overlay only unless the mod grants more access |

A third source, the bot module, plays one computer seat the players chose it for. It comes from neither the mod nor the map and has its own permissions (section 6j).

The mod controls map modules in the `[VeraWasm]` section of its `rulesmd.ini`.

```ini
; The mod's rulesmd.ini
[VeraWasm]
Api=1.0              ; API major.minor required by the mod's modules
Budget=200000        ; Mod module budget per frame, capped by the engine
MapBudget=100000     ; Map module budget per frame under this mod
MapWasm=yes          ; no: maps with modules cannot start under this mod
MapUI=overlay        ; overlay, full or no
UIBudget=500000      ; Mod ui.wasm budget per render frame, capped by the engine
MapUIBudget=100000   ; Map ui.wasm budget per render frame under this mod
```

- These keys live in `rulesmd.ini`, which the mod digest covers. It excludes `mod.ini`. Every player in the room thus compares the same keys (section 11).
- Read each `[VeraWasm]` from its own file, without layering. Read the mod section from the mod's `rulesmd.ini` before other layers, and the map section from the map. The map cannot change the mod's keys. Its own `[VeraWasm]` holds only embedding keys, `Api=` and `StorageId=`.
- Without a selected mod, map modules are allowed with the engine's default budget and overlay-only UI.
- Values are preview defaults (section 15.4). See the [INI key table](0001-wasm-extension-modules-api.md#ini-keys).
- **Files distributed with a map have only map permissions.** Files a platform distributes with a map, such as map files installed as a hidden mod, have the map as their source. Their `rules.wasm`, `ui.wasm`, `[VeraWasm]` and type bindings cannot obtain a mod's budget, permissions or order. The distributor tells the engine this source, or refuses attached files that carry modules. Map modules ship only in the embedding sections.

**Rules layers.** Apply `RULESMD.INI`, `LANGRULE.INI`, mode rules, the mod's `on_rules`, map rules and the map's `on_rules`, in that order. Each callback sees the processed rules from preceding layers. After it writes, the engine processes the rules again as it would after INI text. Assigned type IDs remain stable. Later layers may append types with new IDs. An ID resolved by the mod's `on_rules` remains valid for the scenario, including after saving and loading.

**Conflict rules**

- **Type tag bindings.** Read INI `Wasm.Tags` only from the mod's `rulesmd.ini`. Ignore it in maps and tell the players (in 0.1.0 a notice when the match starts, since the lobby does not read map rules). Maps bind in code with `trigger_bind` (section 7), so they cannot erase mod bindings.
- **Names.** A module name in a mod's INI or trigger (`Action=Wasm:name` or a decision handler name) resolves to the mod module. A name in a map resolves to the map module. INI may address the other source with `Wasm:mod.name` or `Wasm:map.name`. Action 1036 in map triggers writes `mod.name` or `map.name` (section 6a; not implemented in 0.1.0). In 0.1.0 all `Wasm:` actions of one INI trigger must address one module. Code-created triggers and directly executed `Module` actions can use only their own module's dispatch keys. `lookup(ModuleAction, ...)` accepts no prefix. Variable names (`vera.vars`) also resolve within their source unless explicitly prefixed to reach the other source. Keys, registries and module event names registered with `ini_register` differ: each is unique per kind in the match, mods and maps share one namespace, and no prefix is used (section 6h).
- **Messages and notifications.** `client_send_message` reaches `on_message` in the simulation module of the same source (mod to mod, map to map). `send_notify` reaches every client module on a target machine as a `Notify` client event carrying the sending module's source (mod or map).
- **Triggers.** Both sources' triggers fire. The mod module runs first.
- **Decision events.** The mod produces a result, the map may revise it, and the engine applies the final value. Each handler receives the native value and the preceding result, initially the native value. A later handler may reverse an earlier veto. The decision record has an explicit handled flag. An unhandled request passes the preceding result through unchanged (section 6f).
- **Actions, property writes and modifiers.** All go through the same owner in execution order. Modifier exclusion groups are separate by source. A map modifier cannot displace a mod modifier (section 6c).
- **Peer calls (later phase).** A future minor version may let a mod expose functions callable by the map.

### 3. Loading and validation

At load time, the engine performs these steps in order.

1. Decode embedded modules and verify the declared sizes.
2. Parse the module. Accept only imports from `vera:*` interfaces whose major version is supported and whose minor version requirement the engine meets (section 12). Simulation modules can import only `vera:sim` functions, client modules only `client_`-prefixed `vera:client` functions. Reject cross-world imports. Verify the imports against `Api=` in the source's `[VeraWasm]` section, which the lobby has already read. The imported module name includes the version ([appendix section 1](0001-wasm-extension-modules-api.md#1-simulation-abi)). Before compiling, reject modules exceeding structural limits on module size, function count, individual function body size, locals, imports, exports, types, globals, table entries, segments and custom section entries (section 15.4), so map compilation cannot stall the lobby. Check each `vera.*` custom section against the [appendix layout](0001-wasm-extension-modules-api.md#custom-sections), including its leading format version, ASCII names and absence of truncated or trailing bytes. In 0.1.0 the only import modules are `vera:sim@1.0` and `vera:client@1.0`, matched exactly, and every import must be a function of that interface. A map's `Api=` must name major 1 and minor 0 or lower. The mod's `Api=` is read but not yet checked against its modules' imports. Of the structural limits, 0.1.0 checks module size, function count, function body size and the entry counts of `vera.vars` and `vera.notify`. The others are not implemented in 0.1.0.
3. Accept the Wasm MVP core plus mutable globals, sign extension, non-trapping float-to-integer conversions, multiple return values and, from bulk memory, only `memory.copy` and `memory.fill`. Reject everything else, including SIMD, reference types, garbage collection, multiple memories, threads, 64-bit memory, exceptions, tail calls, passive and declarative segments, `memory.init`, `data.drop`, `table.init`, `table.copy` and `elem.drop`. Segments then have no runtime state and the function table is immutable after instantiation, so the only instance state that changes is memory (including its size) and mutable globals. A module that defines memory must export it as `memory`. Before this subset is widened, specify how the added state is saved and hashed. The bulk-memory restriction is not implemented in 0.1.0: the validator accepts the whole bulk-memory proposal (passive segments, `memory.init`, `data.drop`, `table.init`, `table.copy`, `elem.drop`) and meters each by length as it does `memory.copy`, but saves and hashes neither segment nor table state. Modules should use only `memory.copy` and `memory.fill` until the check is narrowed. Reject modules with a `start` section so instantiation executes no module code. Rewrite the bytecode, independently of engine switches, to replace NaN with the positive canonical NaN after every floating-point arithmetic or precision conversion that can produce one. `neg`, `abs`, `copysign`, loads, stores and `reinterpret` are bitwise. Canonicalizing only at boundaries is insufficient: `copysign(1, NaN)` turns the nondeterministic sign of a NaN into an ordinary number.
4. Instrument operation and stack metering in the same pass, a pure function shared by all platforms. Charge each basic block in full before it runs, one operation per original instruction, and bulk memory operations additionally by length (one operation per 8 bytes). Limit weighted stack slots well below every supported engine's real stack limit, so deep recursion stops at the same call on every machine. In 0.1.0 each call weighs 4 slots plus its parameters and declared locals (the operand stack is not weighed) and a call stack holds at most 8,192 slots, which also bounds depth (at most 2,048 calls). Reaching the engine's stack limit first is a match error. Modules are never reentered (section 5), which bounds engine stack frames between module calls. The same rewrite exports the module's unexported mutable globals (such as a compiler-generated stack pointer), and the engine reads and writes them through those exports to save, load and hash (section 4). The rewrite lowers the memory's declared maximum to the module's memory limit (section 15.2), so `memory.grow` past the limit fails at the same size on every engine. A memory whose initial size exceeds the limit is rejected. Allocating the maximum at instantiation, so that a host unable to provide it fails the match at load time, is not implemented in 0.1.0.
5. Check that the required lifecycle exports exist with the correct signatures and that every module action or handler name referenced by INI (`Action=Wasm:name`) exists in the resolved module's `vera.actions` table.
6. Validate `vera.vars` declarations. Names must be unique within a module, scope and visibility must be table values, and visibility restricted to objects in view applies only to single-object scope. Assign variable IDs in load order (mod, then map), then resolve INI trigger events, filter clauses and atomic actions. Report unresolved names in the lobby.
7. Check the notification names declared in both simulation modules' `vera.notify` sections for hash collisions (section 10). A collision within a module rejects that module. A collision between mod and map names rejects the map module. Report both names. A name hashing to −1 (`0xFFFFFFFF`) rejects its declaring module. If both sources declare the same name, give them the same ID. The source on the `Notify` client event distinguishes them.

**Initialization.** Run the SDK-generated initialization function once before the first callback. Skip it when loading a save. Initialization may resolve names known up to the current rules layer, probe table entries, log messages and register INI names with `ini_register` (section 6h). Other calls return `Unsupported` (in 0.1.0 `random` there writes 0 and returns `Ok`). Initialization, `on_rules` and `on_scenario_start` each receive a one-time budget larger than the frame budget. A module that exports `on_rules` runs its initialization at its rules layer. A module without `on_rules` runs it when the scenario's modules are installed, after every module's variables are declared.

**Failures**

| When | Result |
| --- | --- |
| Before a match | Show the cause in the lobby. A match with this module cannot start. |
| In `on_rules` | Refuse to start and identify the module whose rules writes are incomplete. |
| During a match, including `on_scenario_start` (trap, budget or depth exceeded, invalid arguments, write call in `on_decide`) | Disable the module on every machine in the same frame. Tell players which module stopped and why. |
| Host failure (insufficient memory for the maximum allocation, internal Wasm engine error) | Treat as a match error. The engine cannot establish that all machines fail in the same frame. Stop the match and show a message as for a desync. |
| In a client module (per-render-frame budget exceeded, trap) | Stop the call, disable the module on the local machine and tell its player. |

Clients use the same operation-based meter, which also works on a browser's main thread.

**Disabled simulation module.** The match continues.

- Disable triggers it created. Other triggers (map triggers or triggers bound through `Wasm.Tags`) skip just its module actions. Discard its queued module actions and orders (section 6g).
- Skip its decision-chain link, including the call that failed. Pass the preceding result to the next link, using the native value for the first link.
- Projectiles on its module-controlled trajectories switch to a straight line toward their targets.
- Preserve completed effects, including modifiers (which expire normally), variables and properties written, rules, triggers it created (disabled), and work already completed by the failing call.
- Keep the INI names it registered. INI references to them do not become errors. No module raises its module events any more, though other sources still can (section 6h).
- Release every house domain it claimed. Native AI resumes at once (section 6i), on a bot's house too (section 6j).
- Keep its memory frozen at the point it stopped, in snapshots and the state hash, so saves and reconnects reproduce it.

**Error model.** Normal gameplay failures return a status and leave the module running.

| Status | Cause |
| --- | --- |
| `Gone` | The reference is 0 or its object no longer exists. |
| `NotFound` | A name or ID has no match, including a waypoint absent from the map. |
| `Refused` | Engine rules reject an action or write, e.g. construction on an occupied cell or writing a property that is currently unwritable. An atomic action's target can also be inapplicable when its trigger executes (section 6b). |
| `Unsupported` | The feature is disabled in this match (e.g. an Ares action without Ares), the engine does not recognize the table entry, or the host call is unavailable in this context. |

- Calls return their results immediately. Writes return a status. Fallible reads return a status and write the value through a pointer into module memory, in the same call. Reading money returns (0, Ok) for a zero balance or (0, Refused) for an unauthorized read. Reading a vanished object gives an empty value and Gone, and the module continues. Batch reads still take one call. See the appendix for signatures.
- An atomic action executed by a trigger has no module code to receive its status. Log `Refused`, `Gone` or `NotFound` in the game, skip the action and do nothing else.
- Disable a faulty module for invalid arguments (including invalid action arguments or filter clauses detected by `trigger_create`, section 6b), a write in `on_decide` (section 6f), a trap or exceeding the operation or call-depth limit.

### 4. Determinism

Every machine runs identical module bytes. Results therefore depend only on how the engine executes them.

- Enforce the Wasm feature allowlist. One bytecode rewrite (section 3) determines NaNs, operation counts and stack limits, independently of engine fuel, NaN switches or stack size.
- Backend and thread are not simulation semantics. The same module, state and input yield the same memory, globals, operation count, stopping point and host call sequence on native engines, browsers, the main thread and the simulation worker.
- Provide no clock, host entropy or WASI. `random(lo, hi)` draws from a stream dedicated to the module, derived from the scenario seed and module slot (mod, map or bot seat). Module draws never shift the native stream. A module that makes no draws leaves native random results unchanged. Actions that run native code draw from the native stream as that code normally would. Each table entry states whether it draws from this stream (`native`). The native code determines how many draws it makes.
- In `on_decide`, `random` draws from a substream derived from (scenario seed, module slot, frame, event kind, subject creation serial). An absent subject uses serial 0. Adding the event's house and `id` to the key for an absent subject, so production permissions for different houses and types have separate substreams, is not implemented in 0.1.0: such requests of one kind in one frame share a substream. Further requests with the same key in the same frame continue that substream. Each `on_decide` call carries one record (section 6f), so the host always knows which request a draw belongs to. The number of decision calls never changes the position of the module's main stream.
- **Seed derivation.** The module main stream, decision substreams and native streams use distinct domain tags. Mix the tag and each component separately and completely before truncating to the stream's seed width. Truncation must not lose the tag, and streams must not coincide through XOR of their components.
- Compare names (type IDs, section names, variable names) case-insensitively by folding ASCII `A` through `Z`, matching gamemd INI handling. Strings cross the boundary in UTF-8.
- Load-time instrumentation meters operations independently of engine-provided fuel. Native and browser engines count the same work and stop at the same point. Host functions charge the same budget for work done (per property read, object scanned or returned, cell checked). The interface definition specifies each function's cost. Calls over variable amounts of data charge in segments before the work, never afterwards. Costs are proportional to the engine's actual work, including clause evaluation and items skipped by pagination. A search examines no more items than the caller's remaining budget pays for. If that ends the scan before the per-call limit (section 15.4) does, the call has exceeded its budget.
- Metering units, host function costs, default budgets and limits are fixed per API major version. A module within those limits keeps working in later versions.
- Positions, speeds and other gameplay values cross the boundary as integers (leptons or raw fixed-point values) in `i64`. Fractions and multipliers use raw simulation fixed point, `I16F16` (`SimFixed`). Modules may use floating point internally.
- Module memory and its size, mutable globals, module random streams, whether `on_scenario_start` has run and whether the module is disabled are simulation state. Snapshot and hash them (section 15). Random streams, disabled state and the full payload of queued records also enter the multiplayer sync check. The function table and segments are immutable (section 3), are rebuilt from the module bytes and are not saved. On load, instantiate, then overwrite memory and globals from the snapshot. Engine-owned variables, modifiers and bindings are also saved and hashed. Save only at a frame boundary, before any module call or decision in that frame, when instrumentation counters, frame usage, decision substreams and chain counters hold their initial values and need no saving. A future mid-frame save must save and hash them too.
- Never call simulation modules from parallel or speculative work. Order delivered records across objects by creation serial independently of engine loop order. Issue decision requests only where the engine commits results, in deterministic engine order (section 5).

### 5. Execution model

Simulation modules export [lifecycle functions](0001-wasm-extension-modules-api.md#12-exports) as needed. The SDK invokes module actions by the record's dispatch key. Periodic callbacks run in registration order when `frame % N == 0`.

Simulation modules run only during simulation. UI, rendering and audio read committed results.

**Module phase.** Once per simulation frame, at the end of the Triggers step: after map trigger polling and before shroud, teams, object turns, factories and house updates. It reads all completed results of the previous frame and this frame's map trigger results. Its writes are visible to later steps and the sync check in the same frame. In order it runs modifier expiry, per-frame batched decisions, timed state reversions, deferred chain triggers (below), polls and timers. It then visits modules in load order, mod first, then map, calling `on_message`, the `on_events` batches and `on_frame`. `on_scenario_start` runs in the first module phase and so does not see events raised by that frame's map trigger polling.

Records queued before the first module runs are delivered this frame, including those raised by the earlier steps of this phase. Records raised while any module runs, whichever module they belong to, are delivered next frame, as are events raised in object turns, factories and house updates.

**Delivery.** An ordinary (non-decision) event reaches a module through a firing trigger. Each module action writes a fixed-size record to its module's queue with the payload of the event that fired the trigger. Check filter clauses before enqueueing. A failed filter writes nothing. Deliver queued records in order, only in the module phase, through one or more `on_events` calls. There is no separate event subscription.

- Drop queued module actions if the game has ended or their trigger was disabled or deleted before this module's delivery starts in the frame. That moment fixes the records to deliver this frame. Disabling or deleting a trigger during delivery affects only records held for later frames, so the outcome does not depend on which records share a batch.
- An object that died before delivery reads as gone. Its handle can never identify another object. Events whose subject may disappear before delivery (death, fatal damage, damage, crushing, detonation) carry the location at the time of the event, so the module need not read a vanished subject to recover it.
- If a bound trigger's subject is already gone when the event is raised (e.g. a weapon-bound `Detonated` after its firer dies), keep the subject handle in the record. It reads as gone. The trigger house is the subject's last house (the launching house for projectile events), and the instance belongs to that vanished subject.

**Order.** Across objects, sort records in a batch and triggers firing after a batch commit by subject creation serial. Reordering or parallelizing engine loops does not affect this order. Decision requests are synchronous and arrive in deterministic commit order. That order agrees on every machine but may change across engine versions (section 6f). Within one object, process calls in the order the engine raises them, which may also vary by engine version. Records with subject 0 (house and logic triggers, and cell triggers whose event has no subject) come first, in trigger runtime firing order.

**Commit points, batches and parallel work.** Never call a module from parallel or speculative code. Parallel or precomputed work (speculative target selection, pathfinding batches, pursuit scoring) produces candidates that the object's turn may apply or discard. Such work raises no events and issues no decision requests.

- Raise events at result commits. Damage, firing and projectile advancement commit individually on each object's turn. Raise their events after each commit.
- When the engine commits a batch together, such as production permissions for all houses in a frame, treat the batch as one calculation. Fire its VERA event triggers immediately after commit in the same frame before the next phase. Decide its decision events before commit, one request and one link at a time in a defined order (section 6f).
- Process modifier expiration serially by expiry frame, outside parallel work (section 15).

**No reentry.** While a module call remains on the stack, the engine never calls that module again. Calculations reached by the call skip its link in a decision chain and use the previous or native value. Damage from a module's own actions therefore bypasses its own `TakeDamage` and `DamageIncoming` handlers (its shield does not absorb damage it deals itself). Events from its actions fire triggers and enqueue module actions as usual. Other modules can run. For example, an action executed directly by the mod module can reach a map module decision handler.

**Action timing**

- Stock and atomic actions (section 6b) run when the trigger fires, as stock actions do in the original game, even when the trigger includes a module action. Queue only module actions. For [stock A, module B, atomic C], run A and C first and B later that frame. For strict sequencing, implement all actions in module code and use `action` for each stock action.
- Module code executes `action`, property writes, `modify` and `var_set` immediately.
- `order` only queues. The order executes in the next frame's command step (section 6g).
- A trigger firing while module code runs executes its stock and atomic actions immediately. Queue its module actions, including another module's, for the next frame's module phase to prevent same-frame module loops.

**Safe points.** Raise each new VERA delivery event after a calculation (`TakeDamage` after damage commits), before a calculation (`HouseTransfer` before transfer), or immediately after a batch commits. Run stock and atomic trigger actions immediately at that point. After an event raised before a calculation, recheck the calculation.

- After `HouseTransfer`, cancel the transfer and do not raise `HouseTransferred` if an action already removed the object or changed its house.
- Raise `FatalDamage` after fatal damage commits and before death processing. Proceed with death only if the object still exists and the damage remains lethal. An action may have healed it or added an `Unkillable` modifier.

Delivery events report what has already happened. A module action cannot cancel a native outcome such as death. To intervene, use a decision event (section 6f), a modifier (`Unkillable`) or a stock or atomic action on an event raised before the calculation (`FatalDamage`, `HouseTransfer`).

**Chains.** Immediate actions can chain within one frame. Damage raises `TakeDamage`, whose trigger can deal damage through an atomic action and raise `TakeDamage` again.

- If a chain involves a module trigger, a new VERA event or an atomic action, cap its depth, counted over the whole call stack across modules, and the number of such firings per frame, counted separately per source (mod, map). A trigger firing two more could otherwise produce 2^depth firings. The first firing from an engine event or from an action module code runs directly, and a firing deferred from the previous frame, start chains and do not count. A firing of a trigger whose actions are all `Module` deliveries never counts or waits: it runs nothing at once, so it cannot extend a chain, and a module that only watches leaves the other modules' chains as they are. Section 15.4 gives the preview limits. One source exhausting its count does not affect the other. Not implemented in 0.1.0: one per-frame count covers both sources (the cap on pending deferred firings is per source).
- Defer a trigger that would exceed either limit. Each source has a cap on pending deferred firings: past it, disable and report that module, or, if the source has no running module, drop the excess and report once. Fire a deferred trigger with its complete original payload, including the event's own house, at the start of the next frame's module phase, before queued actions. Run stock and atomic actions then and include module actions in that frame's batch. Drop it if disabled or deleted in the meantime. Recheck filters and take the subject's current house. Actions on a vanished subject return `Gone`. Save and hash pending deferred triggers.
- Chains made entirely of stock events and stock actions run as in the original game, without deferral (goal 5).

**High-frequency events require bindings.** Damage, firing, hits, projectile detonation, crushing and order execution, along with object- or type-bound decision events, fire only for the corresponding bindings (section 6a). There is no subscription to all objects. This is an engine hard limit (section 15).

**Saves.** Restore module memory from the snapshot. Neither initialization nor `on_scenario_start` runs again. There is no `on_load`. References in module memory still identify the same objects because handles are creation serials independent of storage positions.

**Budgets.** Each module gets a per-frame operation budget B, independent of the frame's record count and set for the slowest supported platform (section 15). In larger battles more records arrive under the same budget. Defer excess work to later frames. B is both the threshold for starting a call and the limit of one call.

- Charge host calls for work done (section 4). Derived properties evaluated by filter clauses and the per-frame `ProductionAllowed` batch also draw from B. Other decisions have their own budgets (below).
- In the module phase, the first `on_message` or `on_events` call of the frame (a fixed maximum number of records, within the delivery area capacity) always starts, so `ProductionAllowed` using up B cannot hold delivery back. Start another only while this frame's usage is below B. Otherwise they stay queued and go first next frame under the backlog rules below. Call `on_frame` every frame as usual, even with B used up. Each call may use up to B by itself, **never reduced by earlier usage in the frame**, so the worst frame stays below 3B plus one decision call's limit plus the decision budgets.
- Decision calls have their own per-frame budget, which module-phase work does not consume. A backlog would otherwise disable every combat veto, such as a shield, for the whole frame. Call only while usage is below it, with a fixed per-call limit. Once it is used up, skip the module's link in decision chains for the rest of the frame, pass the previous value through and report the number skipped in the cost overlay. There are two exceptions. A `ProductionAllowed` request not asked for lack of budget keeps its last cached result, so a veto does not lapse with the budget. `Defeat` has a separate budget. Once that is used up, defeat no house this frame and ask again next frame.
- Never defer a call midway. Stop a call and disable the module (section 3) only when that call by itself uses a whole B (for decisions, the per-call limit). Earlier usage in the frame never turns a normal call into a fault.
- Cap records delivered per module per frame. Keep records held back by the cap or budget in order, save and hash them, and deliver them first next frame. A short burst delays a module. If the backlog exceeds a fixed number of frames' worth of records, disable the module and tell the player it cannot keep up.
- Section 15.4 gives the values.
- A frame with no `on_frame`, pending records, messages or decision requests makes no in-match module callback.

### 5a. Languages and SDKs

The module contract is the Wasm interface of functions and tables in the appendix. Any compiler producing a module that passes load validation can target it. The engine treats every module alike.

- **Official SDKs: TypeScript and Rust.** Generate both from the same interface definition and machine-readable tables (section 12), with identical capabilities and language-appropriate names. Version them alongside the API. Each includes templates, a build command, watch mode and examples. In 0.1.0 the Rust SDK is written by hand (tests check its constants against the engine's tables) and comes with example modules and mods. Rust templates and watch mode remain unimplemented. The TypeScript SDK generates its numbered tables and event views from the Rust SDK. Its `vera20k` command provides `init`, `build`, `watch` and `generate`.
- The SDK generates named fields per event kind and reads delivery records in place. Triggers use `.immediate()` for immediate actions, `.enqueue()` for queued callbacks and `.decideSync()` for synchronous decisions (`decide_sync` in Rust). See the [SDK mapping](0001-wasm-extension-modules-api.md#3-sdk-mappings) for the host calls made by each wrapper.

- **TypeScript SDK.** Compile TypeScript to Wasm ahead of time and keep the module small enough to embed in a map. The SDK pins AssemblyScript 0.28.20. Its use for version 1 remains subject to the acceptance criteria in open question 2. It is not full TypeScript: `tsc` serves editors and type checking, AssemblyScript defines numeric semantics, and synchronous decision handlers must not allocate. The API uses the intersection of TypeScript and AssemblyScript.
  - No `any`, unions other than `T | null`, callbacks that capture outside variables, or `try`/`catch`.
  - Pass grouped arguments as constructed classes or builders, without structural object types or object literals.
  - References are plain `i64` values with no methods or per-reference object allocation. In AssemblyScript an accessor such as `t.health` would require an object per reference. Namespace functions take the reference first, e.g. `Techno.health(t)` or `Techno.setMission(t, Mission.Hunt)`.
  - Every reference is less than 2^53, so a JavaScript-engine-based SDK can store it as a number.
  - The SDK supplies type aliases for `i64`, `i32`, `f32` and references (`Techno`, `House`, `Node`, etc.). Its `tsconfig` excludes `lib.dom`, avoiding a collision with DOM `Node`.
  - Top-level code becomes the initialization function (section 3).

  The same source can be type-checked with `tsc` and compiled with AssemblyScript. Buildable examples live under `wasm-sdk/examples/typescript`.
- **Rust SDK.** Intended for authors seeking full control and higher performance. The engine's own compatibility tests also use it. References are newtypes and can have methods such as `techno.health()`.
- **Build output.** Both SDKs' build commands produce modules that pass the load checks. When the TypeScript SDK compiles with AssemblyScript, it exports top-level code as the initialization function instead of emitting a `start` section, emits no default `env.abort`, `env.trace` or `env.seed` import, and writes the `vera.*` custom sections after compiling. When a Rust module uses the standard library, the Rust SDK runs wasm-opt after the build to rewrite the reference-types encoding brought in by the precompiled standard library into an allowlisted encoding. `no_std` modules skip this step. The 0.1.0 Rust SDK and its examples are `no_std` and the wasm-opt step is not implemented. Even in a `no_std` module, `core::fmt` brings in an encoding the load checks refuse.
- **Other mod languages.** C, C++, Python, .NET (including C#), Go, Ruby, Elixir, Perl and Zig can all target the same ABI. Each toolchain must emit a Wasm core module meeting section 3's restrictions, with imports and exports matching the appendix signatures. Community SDKs can generate wrappers from the tables in section 12. Toolchains requiring an interpreter or runtime must include it in the module and meet the import and size limits below.
- **Imports.** Modules may import only `vera:*` interfaces. The engine provides no WASI and the project ships no WASI shims. A language whose runtime requires WASI clocks, randomness or files is usable only if its own toolchain removes those imports.
- **Size and features.** A compiler targeting Wasm GC or another rejected feature (section 3) produces a module that fails validation. This applies to some Kotlin, Dart and Java toolchains. A toolchain that bundles a large runtime or garbage collector into every module may exceed map embedding limits. Authors choose the toolchain.

**Host tools.** Standalone tools can embed Wasmtime with the following bindings. [Wasmtime embedding documentation](https://docs.wasmtime.dev/lang.html)

| Host language | Wasmtime entry point |
| --- | --- |
| Rust | `wasmtime` crate |
| C | `wasm.h`, `wasi.h`, `wasmtime.h` headers, buildable with CMake |
| C++ | `wasmtime.hh` header |
| Python | `wasmtime` PyPI package |
| .NET | `Wasmtime` NuGet package |
| Go | `wasmtime-go` |
| Ruby | `wasmtime` gem |
| Elixir | `wasmex` Hex package |
| Perl | `Wasm::Wasmtime` in the `Wasm` CPAN distribution |

### 6. Five concepts

| Concept | Functions | Appendix table |
| --- | --- | --- |
| Objects and properties | `get`, `get_many`, `set`, `modify`, `unmodify`, `find`, `rules_get`, `rules_set` | [Properties](0001-wasm-extension-modules-api.md#7-properties) |
| Variables | `var_get`, `var_set`; declarations in `vera.vars` | [Custom sections](0001-wasm-extension-modules-api.md#custom-sections) |
| Events, including decidable events | `trigger_create`, `trigger_remove`, `trigger_bind`, `trigger_unbind`; exports `on_events` and `on_decide` | [Event kinds](0001-wasm-extension-modules-api.md#4-event-kinds) |
| Actions | `action`, `send_notify`, `order` | [Action kinds](0001-wasm-extension-modules-api.md#5-action-kinds) |
| UI nodes (client) | `client_node_create`, `client_node_remove`, `client_node_find`, `client_set`, `client_set_bytes` | [Client nodes](0001-wasm-extension-modules-api.md#710-client-nodes) |

The infrastructure functions are `frame`, `random`, `log`, `has_kind`, `lookup`, `name_of` and `ini_register` (section 6h).

- The functions form a frozen, fixed-size interface. Event kinds, action kinds, properties, name kinds, node kinds and other enumerations are tables. Minor versions may append entries but may never change or delete existing entries. Modules use `has_kind(table, id)` to check availability and fall back on older engines.
- Every stock or atomic action calls the engine's existing implementation of that operation. Every property write goes through its existing owner.
- Decidable events use game concepts as names (`TakeDamage`, `TargetChanged`), so their names survive refactoring of native functions.
- Use data for very frequent decisions. Adjust target priority with a modifier on `TargetPriorityMultiplier` and combine it with `TargetChanged`. Reserve per-occurrence decision calls for less frequent decisions.

Each action asks one existing owner to perform one game operation. Modules compose actions for more complex behavior.

**Positions.** Actions accept target cells, spawn points and destinations. Object position properties are read-only. Teleports, motion actions and move missions change position. Tier 4 in section 9 allows a projectile position to be set, subject to engine clamps and normal collision checks.

### 6a. Triggers, events, filter clauses and actions

A trigger has at least one event. All events must hold for it to fire. Each event may have filters. Repeat modes follow the original game. A trigger needs an action or a decision handler. A trigger with only a decision handler may have zero actions and must have exactly one decidable event (section 6f). In 0.1.0 a trigger with a decision handler cannot also have immediate actions: `trigger_create` returns `Unsupported` (section 6f).

**Subscriptions.** Modules receive events exclusively through triggers from three sources:

- Code uses `trigger_create` to specify events, filters and actions, and `trigger_bind` to bind the trigger to an object, a type, a weapon, warhead or projectile type, or a cell.
- Mod INI uses `Wasm.Tags` to bind triggers in a tag to a type (section 2).
- Map triggers use action kind 1036 (`Module`) in `[Actions]`, with parameter type 4 and the module action name as parameter 2, e.g. `1036,4,giPanic,0,0,0,0,A`. The name resolves to the map module. `mod.name` and `map.name` select the source. With its prefix it is at most 31 bytes of ASCII without commas, semicolons or whitespace. `Wasm:name` is only for named sections, since the kind field in `[Actions]` must be numeric. Not implemented in 0.1.0: map triggers cannot call module actions yet.

Triggers may be created, removed, bound or unbound at any time. The `Enabled` property enables or disables them.

**Bindings.** Object events are raised only for bound objects:

- The object itself has a binding, its type has one (through `Wasm.Tags` or a type binding), or its own tag contains the trigger.
- Weapon events (`Fire`, `HitTarget` and `Detonated`) also apply to objects using a bound weapon, warhead or projectile type. A weapon binding applies to every shooter using that weapon, regardless of the shooter's type. The shooter is the subject.

  ```ini
  [RedEye2]                   ; a weapon
  Wasm.Tags=MissileFiredTag   ; each shooter using RedEye2 raises its Fire trigger
  ```

- High-frequency events (damage, firing, hits, projectile detonation, crushing and command execution) have no all-objects subscription. When all objects are needed, the SDK's `bindAllTypes` binds the trigger to each type individually, making the cost explicit. The cost overlay flags these bindings (section 13).
- Code may bind a trigger to a cell reference only for events marked for cell binding in [appendix 4.1](0001-wasm-extension-modules-api.md#41-stock-events-061). A cell binding for other events is an invalid argument. Map CellTags retain their stock behavior.
- Global events independent of an object (house events, logic events, `Timer`, `SuperWeaponLaunched`) require no binding.
- A type-bound trigger runs a separate instance on each bound object (section 7).

**Event kinds.**

- **Delivered events** occur at a particular instant, such as taking damage, firing or destruction. The trigger fires at that instant. Its stock and atomic actions execute immediately, and its module actions enter the queue with the event payload (section 5). New VERA delivered events are raised at safe points (section 5).
- **Polled events** describe a condition, such as health below a threshold, money above a threshold or a variable equal to a value. The engine checks the condition natively at the trigger's interval, with a lower bound for object scope (section 15.4). It fires on the transition to true and cannot fire again until a check finds the condition false. Objects are checked on frames where `frame % interval == serial % interval`, using the object's creation serial. House polls use the house array index instead. The delivered `Timer` event is unstaggered and fires once per period measured from the trigger's creation frame.
- Ordinary properties use `PropertyPoll`. To test `HealthPercent < 30` every 15 frames, the SDK provides `Trigger.onProperty(Prop.HealthPercent, Op.Lt, 30, 15).bind(E1).enqueue(onLowHealth).done()`. The engine reads the property directly and tracks condition transitions. Appendix 4.4 lists events requiring extra parameters, composite calculations or timer resets on writes.
- **Decidable events** are marked in the event table. A trigger with a decision handler asks the module synchronously at the decision point (section 6f).
- Each event identifies the object to which it is attached (the subject), and any other object involved, such as an attacker, target, transport or producer.
- Record values are integers or references. Damage is an integer as in the original game. The simulation API has no floating-point values.

**Filter clauses.** An event accepts up to N clauses (section 15.4) and all must hold (AND).

- A clause takes the form `Subject|Other|House .property operator value` or `Var(scope,name) operator value`. The operators are `=`, `!=`, `<`, `<=`, `>` and `>=`; the value is constant. `House` is the trigger's house: use the house in its definition if nonzero, otherwise the subject's current owner. Without a subject (global event), use the map's neutral house (`Neutral`).
- The engine checks clauses natively before queueing a record. Failing events are never delivered. Ordinary property clauses are free against the module's budget. Evaluating derived properties such as `NearbyEnemyCount` and `TargetInRange` charges their cost to the owning module (section 5).
- `find` uses the same clause layout (section 6c).
- INI examples are `Where1=Subject.HealthPercent<30` and `Where2=Var(Subject,Panicked)=0`. See "INI format" below.
- Common computed conditions become derived properties, such as `NearbyEnemyCount` and `TargetInRange`. Write other conditions as `if` statements in code. Implement disjunction, cross-object comparisons and counting in code.
- Red Alert 2 variable events (27, 28, 36, 37) remain available.

**INI format.** Mod type bindings use named sections and map triggers use the stock comma-separated encoding. Neither replaces the other. `Wasm.Tags` in a map is ignored with a warning, and map `[Events]` and `[Actions]` take no filter clauses.

- Sections begin with `Vera`. Module policy, embedding, calls by name and the type binding key use `Wasm`: `[VeraWasm]`, the two pack sections, `Wasm:name` and `Wasm.Tags`. Drafts 0.0.16 to 0.0.25 named the binding key `Vera.Tags`; the engine reads `Wasm.Tags`.
- Trigger sections accept only the keys in the appendix. An unknown key, a repeated key, both numbered and unnumbered forms of one key, a gap in `Event<n>` or `Action<n>` numbering or an unresolvable name refuses the match, naming section and key. Numbering starts at 1, which an unnumbered key means.
- A text argument must be last and takes the remainder, which may contain commas but no semicolons.
- A physical line including its key is at most 511 bytes. An overlong VERA key is an error and is never truncated.
- `Event=Wasm:name` listens for a registered module event. `Action=Wasm:name(target,text)` is a module action with a target and argument text. The first argument is an `ActionTarget` name (may be empty, default `Subject`). Everything after it up to the last closing parenthesis passes to the module verbatim and may contain commas (section 6h). `Decide=Wasm:name` takes no arguments.
- Without a module, a mod may declare variables in `[VeraVars]` in `rulesmd.ini`, e.g. `Panicked=Object,Private,0` (scope, visibility, default, as in `vera.vars`). They share a table with the mod module's variables, INI first in file order, then the module. A duplicate name refuses the match. Maps cannot declare variables with this section. `[VeraVars]` is not implemented in 0.1.0.

Stock, atomic and AI actions execute when the trigger fires. Module actions queue for delivery. See the [binding example](#binding-a-trigger-to-a-type) and the [event tables](0001-wasm-extension-modules-api.md#4-event-kinds) for fields, binding scope and version tiers. Modules keep historical values in variables or module memory. INI supplies no recorders, operators or expressions for historical values.

### 6b. Actions

The [action kind tables](0001-wasm-extension-modules-api.md#5-action-kinds) list stock actions 0..145 (plus 146..149 with Ares enabled), atomic, AI and module actions by number. A kind has two uses:

- Module code executes `action(kind, target, params, len)` directly against an explicit object, house, cell or projectile reference. Trigger, tag and team references go in `other` in the parameters. Actions that create objects return the new object's handle. Other actions return a value of 0. Both return status in the same call.
- A trigger's action list contains the same kind with a target selector and parameters ([trigger definition](0001-wasm-extension-modules-api.md#fixed-layouts)).

Setting health, rank or ammo directly has one write contract. Code uses `set` on the property, and a trigger encodes the same write with `SetProperty`. Both go through the same state owner. The SDK may generate named property setters. Increments, damage attribution and arguments resolved at trigger time have distinct gameplay semantics and retain their actions.

**Atomic actions** are instantaneous game operations, each with one owner: fire a weapon, launch a superweapon, cause damage, kill, remove, create an object, teleport, detonate a warhead, write a variable, modify a property or end the game for a house, among others ([appendix 5.3](0001-wasm-extension-modules-api.md#53-atomic-actions)). Damage follows warhead and armor rules and takes a source for kill credit and veterancy. Setting health directly grants no credit. Teleporting to an occupied cell follows the specified rule for choosing a nearby cell or failing.

Trigger actions select their target with `ActionTarget`:

- `Subject` (default): the event subject.
- `Other`: the other object in the event.
- `TagHolder`: the object holding the trigger's tag, the cell for a CellTag, or the object raising the event for a bound trigger.
- `Projectile`: the projectile in the event.
- `House`: the house in the parameters, falling back to the trigger house for 0.
- `Cell`: the cell in the parameters.

Parameters have a fixed layout with an ID, two small integers, two integer values, a cell, a house, a reference and text ([action parameters](0001-wasm-extension-modules-api.md#fixed-layouts)). Actions available only in code, such as creating a projectile, may carry additional variable-length data. Actions without a target, such as `SetTechLevel` and `Log`, ignore it.

Supply a waypoint as a [waypoint reference](0001-wasm-extension-modules-api.md#references). At `trigger_create`, the engine resolves it to its cell because waypoints never move. A missing waypoint is a map data error: `trigger_create` returns `(0, NotFound)`, creates no trigger, logs the failure and leaves the module enabled. For an INI trigger the lobby reports the error at load time.

Fixed rules resolve the remaining arguments:

- Explicit houses (a `House` target, new owner for `SetOwner`, or owner of a created object) come from the house parameter. A zero value selects the trigger house in a trigger (section 6a) and is invalid in a direct call (section 3). Stock actions implicitly using the trigger house, such as `LightningStormStrike`, use that same house.
- In a trigger, the optional source of damage, a kill or a detonation (`Kill`, `Damage`, `DetonateWeapon`, `DetonateWarhead`) is the event's other object. If absent, the action runs without a source and grants no kill credit. Direct calls use the reference parameter.
- A second object acted on (a passenger) comes from the event's other object in a trigger and from the reference parameter in a direct call. If absent, or if `FireWeapon` has no cell, other object or current target to aim at, the action returns `Gone` and is skipped.
- An object's cell is the cell it occupies. A `Projectile` target uses the cell beneath it. Coordinates are the cell center, except that `Projectile` uses the projectile center. When `CreateObject` targets a building the new object leaves through the factory's native exit ([appendix 5.3](0001-wasm-extension-modules-api.md#53-atomic-actions)).
- [Appendix 5.1](0001-wasm-extension-modules-api.md#51-using-actions) specifies target and field use per action and rules such as how `FireWeapon` aims.

Validation:

- `trigger_create` checks every action's parameters. An always-invalid target kind (e.g. `Kill` targeting `Cell`) or missing required field (the cell for `LaunchSuperWeapon`) disables the module (section 3). Direct `action` calls perform the same checks.
- INI atomic actions are validated at load time and reported in the lobby. Section 6a defines their spelling.
- A target found unsuitable only at execution (e.g. `Kill` on a `TagHolder` that resolves to a cell) is a data error. The action returns `Refused`, logs the status and is skipped. The module stays enabled.
- Atomic actions execute immediately and may raise new events, allowing same-frame chains subject to the limits in section 5.

### 6c. Objects, properties and modifiers

**References.** Every reference is an `i64`: an object handle (unit, building, projectile, house, team, trigger, tag, modifier, superweapon or client node), type reference, cell reference, waypoint reference or global rules reference. The SDK encodes all values below 2^53. Zero means “none” ([appendix conventions](0001-wasm-extension-modules-api.md#references)).

**Properties.** `get(ref, prop)` reads a property, `get_many(refs, n, props, m, out)` reads m properties of n references in one call, and `set(ref, prop, value)` writes a property. The tables group properties by reference kind (object, house, cell, types and rules, globals, triggers and tags, modifiers, client nodes). Each specifies:

- Value type: integer, boolean, fixed point, enum, reference, ID or string.
- Write access and timing: anytime or only in `on_rules`. Writes go through the property's existing owner. Writing `Owner` transfers ownership, and writing `Mission` queues a mission like a player order.
- Client visibility (section 10).
- Whether modifiers apply.

`get` reads the effective value after applying all modifiers to the base value. String properties return a string ID for `name_of`. The SDK returns the string directly.

**Derived and viewpoint properties.** The engine computes properties such as `HealthPercent`, `NearbyEnemyCount` and `TargetInRange`. A few depend on the viewing house (`Relation`, `Revealed`, `Buildable`, `Placeable`). Filters use the trigger house, `find` uses the query's `viewpoint`, and the client uses the local player. Direct simulation `get` has no viewpoint and returns `Unsupported`. `Placeable` also requires a type and is evaluated only in `find` (including `client_find`) with the query's `type`. Other uses return `Unsupported`.

**Modifiers.** `modify(ref, prop, op, value, frames, source, group)` adds a modifier to a modifiable property of an object or house and returns its handle. `unmodify(modifier)` removes it early. SDK methods are `Modifier.add`, `Modifier.multiply` and `Modifier.override`, for example `Modifier.multiply(unit, Prop.SpeedMultiplier, fixed(0.5), 150)`. Each calls `modify` once. Optional source and group encode directly as integers and both default to 0. A house takes the house properties among them, from 0.3.0 `BuildTimeMultiplier` (the house's build times); an object takes the rest. A house property on an object, or an object property on a house, returns `Refused`, and a modifiable property the engine does not wire yet returns `Unsupported`.

- Operations are addition (`add`), fixed-point multiplication (`multiply`) and replacement (`override`). `frames` is the duration in frames, negative for indefinite. `source` is the source object for kill credit and source rules, or 0. `group` is the exclusion group, with 0 for ungrouped.
- The engine owns, saves and hashes stacking, exclusion groups and expiration.
- **Composition.** Let P be the native and Phobos value at that read stage, A the sum of additions, M the multipliers in handle order and O the latest override. A multiplier property is P × (1 + A) × all M, a quantity property is (P + A) × all M, and with an O the result is O. Booleans, IDs, enums, masks and colors accept only override. An operation the property does not accept, or a negative multiplier on a multiplier property, returns `Refused`. Range is first computed in Phobos order, then multiplied by (1 + A) and each M, truncating toward zero after each multiplication, with additions last. O replaces both the Phobos and module terms there. Phobos terms that are warhead-filtered or chance-based stay in their own stage and are not replaced by O. Clamp only module terms, never P. Except for per-weapon properties such as range, compute and cache results on change (section 15).
- **Precision.** Modifier fractions are Q16.16. Phobos effects keep their double values and are not converted to modifiers. Stages and operation order agree, but a fraction without an exact representation may round to a result differing by 1.
- **Stacking.** Group 0 stacks. A nonzero group is keyed by (origin, object or house, property, group) and adding replaces its member. Each (origin, object or house, property) has a layer cap (section 15.4), to which a replacement adds nothing. Exceeding it returns `Refused` and evicts nothing. In 0.1.0 the layer cap is not implemented; the cap on modifiers per origin is (section 15.4). 0.1.0 clamps composed multipliers to 0..32,768 (`ArmorMultiplier` to at least 2^−16) and lepton values to ±2^24.
- **Refresh.** `modify` has no in-place refresh. A same-group replacement gets a new handle and takes the new value, source and duration, even if shorter, moves last and raises `ModifierExpire` then `ModifierStart`. Refresh by source, stack counts and cooldowns belong to INI behaviors or Phobos effects and are not `modify` arguments.
- **Duration.** Added in frame F with `frames = N`, a modifier expires at the start of the module phase of frame F + N. Zero counts as 1 and negative is indefinite. Leaving the map, riding a transport or being frozen does not pause it. It survives owner changes and in-place conversion and is not transferred when the object is replaced or removed.
- **Origin.** Group replacement and `RemoveModifiers` act only within their origin. `unmodify` removes exactly the given handle, whatever its origin.
- Modifiers are objects with properties (frames remaining, target, source, group). `ModifierStart`, `ModifierStacks` and `ModifierExpire` report them. A house modifier raises these as global events with that house in `house` ([appendix 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events)).
- Earlier persistent effects become modifiable properties, including multipliers, range, cloaking, firing prohibition and death prevention ([appendix 7.2](0001-wasm-extension-modules-api.md#72-modifiable-properties)). Special cases use the `ImmunityFlags` attack immunity bitmask, overrides of `PrimaryWeapon` and `SecondaryWeapon`, `LaserTrailType`, the `AttachAnim` action, timed `Convert`, future motion actions for throws and pushes, and `Teleport`. Transformation, chrono movement and motion are mutually exclusive. Their owner ensures only one is active.
- Text, numbers or buttons above an object belong to client nodes and are not in version 1 (section 10).
- Enabling the module feature (section 14) enables the modifier owner independently of Phobos. Only the Phobos switch enables reading its AttachEffect INI keys (`AttachEffect.*` on types, weapons and warheads, and `[AttachEffectTypes]`), preserving stock behavior. The Phobos AttachEffect owner holds and times them per effect instance and composes them before modifiers at the same read stage. They are not modifiers: they do not appear in `find(Modifiers)` and raise no modifier events. Shared Phobos and module modifier code ships in every build. Runtime switches enable the respective inputs (section 14).

**Search.** `find(query, len, out, cap)` searches objects, houses, cells, types, teams, triggers, tags, modifiers or superweapons. It writes to a caller-supplied buffer, writes the count written and continuation position to a small result struct and returns the status.

- Search the whole map, a cell plus radius, or a rectangle. Filter by type or house and optional clauses in trigger layout, with the candidate as `Subject`.
- Results follow creation serial independently of engine storage order. Cells use cell index, houses use house array order, modifiers use insertion order and types use type ID.
- SDK `.first()` takes the first match. `.page(buffer, after)` fills an existing buffer with one host call per page. Continue from the previous page's last sort position even if that object was deleted. Each page reads the world at call time, so newly added matches after the cursor may appear in later pages.
- Map and cell queries use cell reference properties: terrain type, height, overlay, ore, passability by movement type, revealed state, placement, CellTag and waypoint. An area's centre may be a cell or a waypoint reference.
- Earlier probes for firing on the current target, primary weapon range and placement become derived or viewpoint properties: `TargetInRange`, `CanFireAtTarget`, `Placeable`. Probes for arbitrary weapons and targets are deferred. Use `find` with `Placeable=1` and module code to locate the nearest legal cell.

See the [property tables](0001-wasm-extension-modules-api.md#7-properties) and [search scopes](0001-wasm-extension-modules-api.md#82-search-scopes-find). Client reads expose only what the local player's own interface can show (section 10).

### 6d. AI

Computer houses keep their AI. The existing concepts cover AI:

- **Definitions** are INI: task forces, team scripts, team types and AI triggers (`[TaskForces]`, `[ScriptTypes]`, `[TeamTypes]`, `[AITriggerTypes]`), with the sections they list, form the AI document (`AIMD.INI` plus map, with unchanged layering). `rules_get` reads them from the merged AI document.
- **Operations** are action kinds: start a team (stock action 4 or `CreateTeamUnlimited` to bypass the count cap), disband a team, add or remove members, and stock AI actions 74 through 79.
- **State** is exposed as properties: team type, script, script cursor and success flag, AI trigger enabled flag and the house-wide AI trigger switch. Writing `Script` or `Cursor` changes a running team's script or jumps to a line.
- **Team script actions** remain a numbered table ([appendix 6.2](0001-wasm-extension-modules-api.md#62-team-script-actions)) used as data in `[ScriptTypes]`.

In version 1, `on_rules` cannot write the AI document: `rules_set` on those four list sections or the sections they list returns `Refused` instead of having no effect silently. Define AI in `AIMD.INI` or the map. Module writes are left to a later minor version.

All AI operations use the existing AI owner. A module can also command a computer house as a player would with `order` (section 6g). Orders go through the command owner. For a house where a module has claimed domains, native AI runs only in the unclaimed domains (section 6i). Without a claim, native AI keeps running as usual.

### 6e. Variables

Variables replace earlier marks with scoped `i64` integers and explicit visibility.

- **Scope:** global, house or individual object. In `var_get(scope, var)` and `var_set(scope, var, value)`, 0 selects global scope. Otherwise supply a house or object reference. A mismatch with the declaration is an invalid argument.
- **Visibility:** private (no clients for a global, only the owning player for a house or object), allies (also allied players), in sight (individual objects only, also players currently seeing the object), or public (everyone).
- **Declarations.** The `vera.vars` Wasm custom section declares name, scope, visibility and default. The SDK emits it at build time from the project configuration. One declaration generates simulation read/write and client read-only accessors. Global variables use `Wave.get()`; house and object accessors take the matching reference. Accessors resolve and cache match-local IDs at initialization. Filters and atomic actions accept generated variable names. Client reads still check visibility. Dynamic cross-origin references resolve by name. `lookup` returns a variable ID for a name. Names are visible in the module bytes.
- **Red Alert 2 local and global variables** are fixed exceptions: global scope, private, default 0, values 0 or 1 (any nonzero write becomes 1) and fixed IDs ([variable IDs](0001-wasm-extension-modules-api.md#ids)).
- As with map actions, setting a variable resets the timers of triggers waiting on it (events 27, 28, 36, 37 and `VariablePoll`).
- Object-scoped variables disappear with their object. The engine owns all variables, indexes them by reference in side tables, saves and hashes them (section 15).
- Filters can test variables (`Var(Subject,Panicked) = 0`), trigger actions can write them with `SetVar`, and `find` can search with variable clauses.

**Campaigns.** Every mission is a fresh load. Module memory, globals and tables, random streams, declared variables of every scope, triggers, modifiers and queued records start from their initial state. Only the engine's campaign carry-over record persists. Modules use it through variable IDs 100..149 (Red Alert 2's 50 globals, 0 or 1). An authored series must set `Globals=Yes` in `[CarryOver]`. Carried values are written back before `on_scenario_start`, and `on_rules` does not see them. Restarting or retrying uses the record from entering the mission. Loading restores all module state from the save.

### 6f. Decidable events

Decidable events replace the former override points. The event table identifies which events are decidable and defines their result slots. For `TakeDamage` the result is final damage after armor and immunity are settled, for `TargetChanged` the selected target, for `FatalDamage` a death plan, and for `Fire` a firing plan. Decision-only events such as `ProductionAllowed` and `CommandAllowed` have no delivered form.

- A trigger with a decision handler (SDK `.decideSync(fn)`) raises a decision request at the decision point in place of safe-point delivery. Requests follow the event table's binding scopes and filters. Global events such as `Defeat` need no object binding.
- The engine calls `on_decide(ptr, count)` synchronously. Each fixed-size decision record contains the event record, native value, previous result, result slot and handled flag ([fixed layouts](0001-wasm-extension-modules-api.md#fixed-layouts)). Larger results (firing plans, paths, per-frame projectile steps, mission step outcomes) go in the request's accompanying result area.
- A decision point is where the engine commits a result, such as setting a target during an object's turn, applying damage or firing a shot. Calls follow deterministic engine commit order. The engine never asks for decisions during speculative or parallel precomputation (target acquisition previews, pathfinding batches, pursuit scoring), whose answers may be discarded.
- In version 1 `count` is always 1. Each request and each chain link is its own `on_decide` call. The next link's `previous`, its budget check and its `random` substream follow from the state left by the preceding call. Where the engine commits a batch at one point (e.g. `ProductionAllowed`), order requests by subject creation serial, then house array index, then `id`, and commit after every request is decided. Several decision triggers of one module form links in creation order. The delivery area must hold one record and its result area, whose size is fixed per event kind (section 15.4). If batched decisions are needed later, add them as a new export without changing `on_decide`.
- Handlers may use only [imports](0001-wasm-extension-modules-api.md#11-imports) marked `decide`. Calling a write function disables the module.
- A handler can keep state in module memory. Calls occur only at commit points in deterministic order, giving identical state on every machine. Handler `random` draws from a derived substream (section 4), so decision call counts do not advance the main module RNG.
- Section 2 defines mod/map chaining. Section 5 defines non-reentrancy and budgets.
- Local or frequent readers, including the sidebar and AI, read cached results. For example, `ProductionAllowed` is decided once per frame for each house and bound type, and the sidebar displays that result.
- A trigger with a decision handler has no immediate actions in 0.1.0 (`trigger_create` returns `Unsupported`): running stock or atomic actions at a decision point would change the world inside the calculation being decided. Use a delivered trigger on the same event, or note the request in module memory for `on_frame`.
- In 0.1.0 `ProductionAllowed` is asked at the start of the module phase for every undefeated house, the Neutral and Special houses included, and every type a decider is bound to. An answer of 1 cannot lift the engine's own refusal (prerequisites, tech level, build limit). From 0.3.0 an answer of 2 grants the type: it skips the tech level, country and prerequisite gates, while room bans, `AllowType` forbids and the build limit still hold. `native` is the engine's answer without the previous step's answers. A decider bound to every type multiplies the work by houses and types each frame; to lift the gates for a whole house, use its `IgnorePrerequisites` property instead (section 15). `CommandAllowed` is not asked for commands without a `Command` number or an actor, nor for missions the native AI gives.

Version 1 freezes three decidable events: `TakeDamage` (settled final damage), `ProductionQueued` (whether to enqueue) and `Defeat` (veto engine defeat). When `ProductionQueued` is refused for a computer house, the engine clears its choice in that production category so it chooses again.

- **Preview, not frozen in version 1:** `ProductionAllowed` (expressible with `AllowType`) and `CommandAllowed` (must first cover computer AI missions).
- **Unit control points (preview, 0.0.22):** `FireAllowed`, `Retaliate`, `DestinationSet`, `CrushAllowed`, `HarvestCell` and `DeployAllowed`, each asked once at the engine's commit point for that unit, never in parallel or speculative computation (appendix 4.5). Each is asked after the native computation it decides on has run, its random draws included, so an answer never skips a native draw of that computation; an action the answer refuses does not make the draws it would have made afterwards.
- **Shields:** preview adds `DamageIncoming` (damage at the receive entry, with shield damage computed by the engine against the armor the trigger declares) and the modifiable property `TargetArmor` (armor for targeting and fire permission; not implemented in 0.1.0, so the shield acceptance cases below cannot pass yet). `TakeDamage` asks only when settled damage is above 0, so it cannot implement a shield with its own armor. Both freeze in version 1 only after passing the cases below. Phobos-compatible shields remain in the engine, and modules need not reproduce them point by point.
- **Preview:** the decision forms of `Fire` (shot plan, section 9) and `FatalDamage` (death plan, appendix 4.3), `Launch` and `ProjectileFrame` (section 9), and the unit-level `IdleMission`, `MissionStep` and `HarvestCell` (appendix 4.5).
- **0.6.14, preview:** the decision form of `TargetChanged`. `has_kind` answers for the event alone, and an engine without the decision form takes such a trigger as an invalid argument, so probe with a property of the same version, such as `TurretIdleFacing`.

**Shield acceptance.** Write a minimal shield and an overcharging shield with the public SDK (distance 0, multiplier 1):

| Case | Expected |
| --- | --- |
| Hull 0%, shield armor 100%, shield 200, incoming 50 and 100 | Shield loses 50 and 100, health unchanged (no minimum of 1) |
| Shield 30, hull 50%, shield armor 100%, incoming 100 | Shield 0, health loses 35 |
| Shield 20, hull 100%, shield armor 50%, incoming 100 | Shield 0, health loses 60 |
| Negative incoming, shield not full | Shield recovers, health unchanged |
| Ignore-defenses, Iron Curtain, immunity | Not asked, native settlement |
| Falloff, cap or armor multiplier | `value2` equals the engine damage kernel's value |
| Direct-fire weapon, hull 0%, shield armor 100% | Targets and fires while shielded, stops after the break (one frame late is allowed) |
| Several hits in a frame, self-damage, decision budget used up | As in section 5, identical on every machine |
| Saved while overcharging or one hit before the break | Continuing gives the full hash of a continuous run (section 15.1) |
| No module | State hash identical to stock in every frame |

### 6g. House orders

`order(house, ptr, len)` lets a simulation module command a computer house the way a player commands their own. It takes the `Order` layout and [command table](0001-wasm-extension-modules-api.md#83-enums) that client modules pass to `client_send_order` (section 10), covering unit orders, production, building placement, rally points, repair, selling and superweapons.

An action performs an operation directly. An order asks the house to do what its player could, at a player's cost and under a player's checks. `CreateObject` makes a unit for free, while a `QueueProduction` order pays for it and waits for a factory.

- **Houses.** `house` must be a house no player controls (`IsHuman` is 0 and no campaign player controls it) that is not defeated. Otherwise `order` returns `Refused`. A player's house takes orders only from that player, including the player's client module. This limits `order` only: a `Mission` write or the `SetMission` action gives any object, a player's included, a mission through its own house, as its player's click would. A null or non-house reference is an invalid argument (section 3).
- **Timing.** The engine queues the order. An order issued in frame F executes in frame F + 1, in the step that executes received player commands, wherever the module phase falls. The command step follows object turns, so units act on it from the object turns of frame F + 2. That step executes the frame's player commands first, then the mod module's orders, then the map module's, each in issue order. Orders have no network command delay. Every machine issues them in lockstep, and the native AI that runs beside them has no delay either.
- **Admission.** Natively the command step accepts commands only for houses a player controls. It also accepts module orders for computer houses, and while modules run, the dispatches a computer house's planned paths generate (Planning Mode, below). Stock play never sends a command for a computer house, so stock play is unchanged.
- **Validation.** At execution an order passes the same checks as the identical command from the house's player, against the state at that moment, such as unit ownership, prerequisites and building placement. Units that ignore player orders (`IgnoreOrders`) also ignore module orders. Units that are gone or no longer belong to the house drop out of the order. An order that fails does nothing, as for a player. Production spends credits and build time as it does for a player. At issue time `order` checks only the house, the command table (target and value kinds, every unit entry an object handle, a unit list only where the table lists one) and the per-frame limit, and for Planning Mode orders the checks listed below. A violation returns `Refused` and queues nothing. An unknown command returns `Unsupported`, as does `EjectBunker` in 0.1.0. From 0.6.14 such a unit's part of the order is refused with `IgnoresOrders`. No refusal reports `CannotAfford` yet.
- **Results.** An executed order raises the same events and decisions as the identical player command, including `Commanded`, `CommandAllowed`, `ProductionQueued` and `ProductionCancelled`. `order` executes nothing during the call and raises no events. The module sees the outcome through properties, searches and events in later frames.
- **Planning Mode.** `PlanWaypoint`, `PlanConnect` and `PlanCommit` give a computer house the player's Planning Mode (the waypoint mode). The house's paths are the player's: the engine's planner keeps, syncs and hashes them, and a unit follows its path as it does the player's.
  - A path holds at most 16 waypoints. Each waypoint gives one command: move, attack move, attack, guard, enter, capture, plant C4, force fire or harvest. The unit moves on to the next waypoint once it has carried out the command.
  - `PlanConnect` on an earlier waypoint of a unit's own path closes a loop there, and the unit goes round until it gets another order. If a unit on the path can attack-move, the loop's moves become attack moves, as a player's patrol does. A unit with no path joins the path of the waypoint it connects to. As the player's click on a waypoint, it applies to every unit that shares a listed unit's last waypoint. It is refused at execution (`OrderRefused` with `Other`) where the click would do nothing: the house has no waypoint at the target, a listed unit's path already loops or lacks that waypoint, or the waypoint is that path's last or second-to-last, so a loop has at least three waypoints.
  - `PlanCommit` starts every path of the house that is waiting, as leaving Planning Mode does. An idle unit starts at once, and a busy one when it next goes idle. Any other order to a unit ends its path.
  - At issue time `order` also checks what Planning Mode checks when a waypoint is placed, over the house's own units the order lists: no building, and no aircraft unless Phobos `ExtendedAircraftMissions` allows it (otherwise `Refused`). A `PlanWaypoint`'s units must all be on no path, or all end on one shared waypoint, within the planner's capacity (otherwise `Refused`). These checks read the paths as they are when the order is issued: orders still waiting have not changed them yet. At execution the planner refuses a waypoint after the path's loop, a seventeenth waypoint and a waypoint after one that ends the path (enter, capture, or attack or guard a cell): `OrderRefused` with `Other`.
  - Waypoints a house plans in one frame at the same place are one waypoint, as one click's are: their units then share the rest of their paths. To give two groups paths through the same place, plan them in different frames.
  - `Commanded` and `CommandAllowed` give `value` 28 or 29 for each unit and the waypoint as the target, for the player's own Planning Mode clicks too. A path's own legs raise no `Commanded`, but each leg is asked `CommandAllowed` as its own command, and a veto skips it, as for the player's paths.
  - As for the player, a stock session's save does not keep paths: after loading one, no unit has a path, and a module that wants one plans it again.
  - A module's paths stay with their units after the module stops, until a unit gets another order.
  - Under custom control grants, and where players share houses and none controls this house alone, the three commands return `Unsupported`, as the house has no command source of its own. `client_send_order` returns `Unsupported` for them: the player plans in Planning Mode.
- **Costs and limits.** Charge each call per order and per unit entry. Cap orders and unit entries per module per frame (section 15.4).
- **Saves, replays and reconnects.** Orders never enter the network command stream. Save and hash orders waiting for the next frame. Replays and reconnecting players resimulate the modules, which issue the same orders again, so replays need not record them.
- **Native AI.** The house's native AI keeps running in domains no module has claimed (section 6d). It may retask the same units or queue other production. A module claims domains with `ControlDomains`, and native AI yields the corresponding decisions (section 6i). Without a claim, modules can narrow it with `AiTriggersActive`, `AutoBaseBuilding` and refusing `ProductionQueued`.
- **Disabled module.** Discard its queued orders (section 3).

The SDK builds orders with the builders `Client.order` uses ([appendix section 3](0001-wasm-extension-modules-api.md#3-sdk-mappings)).

### 6h. INI registration

A module can offer its mechanics to modders who write no code: the modder writes only INI, and the module implements the mechanic. In its initialization function the module registers INI names with `ini_register`. The engine records which module owns each name and which handler is responsible, and at scenario start passes the registered names that appear in the final rules to the handlers. The module defines and checks value formats, defaults and ranges. The engine does not parse them and the lobby does not validate them.

```ini
; INI written by the modder (the mod's rulesmd.ini)
[HTNK]
Kratos.Shield=HeavyShield           ; key on a type
Wasm.Tags=ShieldMedicTag

[Kratos.ShieldTypes]                ; registry
1=HeavyShield

[HeavyShield]                       ; entry section, read by the module with rules_get
Strength=300

[ShieldMedicTag]
Trigger=ShieldMedic

[ShieldMedic]
Event=Wasm:Kratos.ShieldBroken      ; module event
Action1=Wasm:restoreShield(Subject,50)   ; module action with arguments, name from vera.actions
```

```rust
static SHIELD_BROKEN: ini::EventSlot = ini::EventSlot::new();

fn init() {                         // initialization function: the only place that can register
    let _ = ini::registry("Kratos.ShieldTypes", ENTRY_KEY);
    let _ = ini::key("Kratos.Shield", IniSection::TechnoType, KEY_KEY);
    if let Ok(event) = ini::event("Kratos.ShieldBroken", EventScope::Object) {
        SHIELD_BROKEN.set(event);
    }
}
vera20k_sdk::init!(init);           // exports vera_init
```

**Three kinds of registration**

| Kind (`IniKind`) | INI form | What the engine does |
| --- | --- | --- |
| `Key`: key on a type | `name=value` in the section class given at registration (`IniSection`) | At scenario start, deliver one `IniKey` record to the handler for each section with a nonempty value |
| `Registry`: registry | List section `[name]` whose values are entry section names | At scenario start, deliver one `IniEntry` record to the handler for each entry in the list |
| `Event`: module event | `Event=Wasm:name` in a trigger section | Assign an event ID. `RaiseEvent` raises it. |

- Only the initialization function can call `ini_register`. A call anywhere else is an invalid argument.
- Names are 1 to 63 bytes of ASCII letters, digits, `.` and `_`, compared case-insensitively by ASCII rules. Within a kind a name is unique in the match, shared by mod and map: a name already registered (by any source, the caller included) returns `Refused`, as does a name beginning with `Vera.`. Different kinds may share a name. Each module may make at most 4,096 registrations. By convention (not checked by the engine), names begin with the author or package name, e.g. `Kratos.`.
- Module action names are still declared in `vera.actions` (section 12), not through `ini_register`, and the prefix rules are unchanged (section 2).
- The engine owns the registry (name, kind, source, dispatch key) and the string table, and saves and hashes them. Loading a save does not run the initialization function and restores registrations from the save.

**Timing.** The initialization function runs at its module's rules layer (section 3), so every name is registered before it is used.

| Order | Step | Registration and use |
| --- | --- | --- |
| 1 | `RULESMD.INI`, `LANGRULE.INI`, mode layer | |
| 2 | Mod module's initialization function | Registers |
| 3 | Mod module's `on_rules` | May write any key, registered ones included. It should not cache their values, since later layers can still change them. |
| 4 | Map layer | Map INI may write keys the mod registered |
| 5 | Map module's initialization function | Registers. A duplicate name gets `Refused`. |
| 6 | Map module's `on_rules` | As in 3 |
| 7 | Engine parses INI triggers | `Event=Wasm:name` must be a registered event, as must the event name in `RaiseEvent`. Otherwise the match is refused. |
| 8 | First module phase, before each module's `on_scenario_start` | Deliver that module's `IniEntry` and `IniKey` records |
| 9 | `on_scenario_start` and every later frame | Triggers call module actions and `RaiseEvent` raises module events |

**Scenario-start delivery.** Each module first receives all its `IniEntry` records, then all its `IniKey` records, each in registration order. Within one registration, `IniEntry` records follow the entry order in the merged list (a repeated entry name is delivered only the first time), and `IniKey` records follow the section class's ID order. Values come from the merged text after every rules layer has been processed. Delivery uses `on_events`, and the record's `key` is the dispatch key given at registration. It is exempt from the per-frame count limit, never enters the backlog and is charged entirely to the one-time budget of `on_scenario_start`. Exhausting that budget disables the module. A handler that finds an invalid value should stop the module, naming section and key. Loading a save does not deliver again.

**Module events.** `RaiseEvent` (an atomic action) raises a registered event as event kind `ModuleEvent`, with the event ID in `EventDef.id`. For an event registered as an object event, the target must be an existing object, and the event is raised only for objects bound to a matching trigger. A global event needs no binding. In 0.1.0 INI triggers are reached only through `Wasm.Tags` on types, so only code triggers hear a global module event. `other`, `value`, `value2` and `house` come from the action parameters, with meanings documented by the registering module. Any source can raise any registered event. The raise is a safe point (section 5): stock and atomic actions of listening triggers execute immediately, module actions queue and chains count as usual. Decision handlers cannot execute `RaiseEvent` (open question 20).

**Argument text.** INI `Action=Wasm:name(target,text)` (section 6a), or `ActionDef.target` and `ActionParams.text` of a `Module` action in code, become the record's `target` and `args` when the trigger fires. Argument texts are interned to a string ID, which the module reads with `name_of(String, args)`. The string table only grows and is saved and hashed. Action 1036 in map triggers takes no arguments (open question 19).

**Conditions are not registered.** Filter clauses are evaluated natively by the engine at the event point, without calling the module. The module writes its conclusions to variables, and INI tests them with `Where=Var(...)`.

### 6i. Driving a house

A module can operate a house as a player would: a simulation module takes over a computer house, and a client module plays for the local player. The same decision code can be built as `rules.wasm` or as `ui.wasm`.

| | Simulation module driving a computer house | Client module driving the local player |
| --- | --- | --- |
| Runs on | Every machine in lockstep | Local machine only |
| Order outlet | `order` (section 6g) | `client_send_order` (section 10) |
| Reads | Full simulation state. `Visible` clauses can limit it to the house's sight. | State the local player can see (section 10) |
| Events | Triggers (section 6a) | Client event `SimEvent` (section 10) |
| Native AI | Yields by claimed domain | Not involved |
| Results | `Commanded`, `OrderRefused` | Same, arriving through `SimEvent` |

**Claims.** The house property `ControlDomains` is a mask with one bit per value of the `Domain` enum, readable and writable only in the simulation.

| Bit | `Domain` | Decisions native AI yields once claimed |
| --- | --- | --- |
| 0 | `Production` | Choosing products, build queues, automatic base building (`AutoBaseBuilding`), building placement, and a computer harvester's return from guard to harvesting |
| 1 | `Forces` | AI triggers, creating teams, team scripts, and attack, defense and rally dispatch of existing forces in the house update and the response to an attack on its base, plus the computer arms of missions that place units for the house: idle infantry's stance pick, a campaign hunter's march on the player, area guard moving its post off an own building, damaged vehicles seeking a repair depot, the fate of a mind-controlled unit, a capturer or demolitions unit with no target going hunting, and the Hunt given to a unit that calms down from berserk, to the survivors, crew and passengers leaving a destroyed building or vehicle, and to a vehicle its driver takes (Ares) |
| 2 | `Abilities` | Ability missions the house AI gives individual units: deploying and undeploying (other than the MCV), garrisoning and leaving buildings, engineer capture, spy infiltration, a guarding demolitions unit going to plant C4 |
| 3 | `SuperWeapons` | Choosing and firing superweapons |

- Writes are accepted only for an undefeated house no player controls (the same condition as `order`). For a human house they are `Refused`. A value of 0 leaves stock behavior unchanged (goal 5).
- Units' own reactions belong to no domain and run as usual: target acquisition, retaliation, the harvest cycle, automatic deployment under the unit's rules and idle behavior. MCV deployment belongs to `Production`, and so does packing a Construction Yard back up: a module's order to pack up a yard of a house whose `Production` a module claims counts as that house's player's, so the yard packs up where the player's would (in a multiplayer game with MCV redeploy on). The VERA AI commander's own orders and a module's orders for a house no module claims `Production` of keep the computer's refusal. A computer arm a claim yields still makes its random draws and discards the result (such as the mind-controlled unit's fate roll), so the random stream does not shift. Unit-level decisions (`IdleMission`, `MissionStep`, `HarvestCell`, appendix 4.5) belong to no domain and are asked by binding.
- A claim belongs to the module that wrote it. At any time one domain of a house can be claimed by only one module. Another module writing a claimed bit gets `Refused`. When a module is disabled, every bit it claimed is cleared and native AI resumes at once (section 3): the module phase runs before the house and object AI of its frame.
- Claim state is saved and included in the state hash and the multiplayer sync check.

**Lobby seats.** When a mod writes `Controller=yes` in `[VeraWasm]`, the lobby offers a "mod AI" option for every computer seat. A house given that option starts the scenario with all four `ControlDomains` bits, owned by the mod module, so native AI never runs. Map modules cannot be controllers. In 0.1.0 the engine seats "mod AI" houses from the launch settings, but the lobby does not offer the option yet. To seat a module that the players choose per seat, rather than the mod's, use a bot seat (section 6j).

**Budget and memory.** Each house in which a module claims any domain counts as one seat for that module: budget B = `Budget` + seat count × `SeatBudget`, with the seat count computed from the claim state at the start of each frame (section 15.4). There is no per-house export: the module staggers its seats' work itself in `on_frame`. The mod module's memory limit grows with the number of "mod AI" seats in the room (section 15.4) and is allocated accordingly at instantiation. Claiming an ordinary computer house during a match does not change the memory limit.

**Order results.** An executed order raises `Commanded` as usual, with `id` naming the issuer (`CommandIssuer`: 0 `Player`, 2 `SimModule` for a simulation module's `order` or the VERA AI commander; on local `SimEvent` delivery, orders matched to this client's in-flight `client_send_order` calls are best-effort tagged 1 `ClientModule`, with spread-cell matching bounded to nearby formation cells). Client `DeployMcv` (6), `UnloadPassengers` (16) and `ToggleInfantryDeploy` (20) currently encode as native `Unload` and raise no `Commanded` event. An order refused in the execution step raises `OrderRefused`: once for each of its units, or once for a house-level order (production, placement, superweapon, selling walls), with the reason (`RefuseReason`). Orders and results correspond by (unit, command, target). `Order` carries no tag.

**Reads**

- Object viewpoint property `Visible`: the viewpoint house can see the object at this moment, accounting for fog, cloaking and detection, consistent with that player's client. Setting `viewpoint` to the house in `find` and adding the clause `Visible=1` shows the module only the objects that seat should see. The engine does not enforce this. The module decides whether to use only visible information.
- **Seat sight.** The engine keeps a sight map for every house in which a module claims a domain, as it keeps one for each player: the same sight sources (`Sight=` and its height bonus, `RevealToAll=`, `AllyReveal=`, Spy Satellites, Psychic Reveal and being fired upon), the same hostile Gap Generators and the same detection of cloaked and disguised objects. `Visible` and the cell property `Revealed` for that house's viewpoint answer from it what that player's screen would show. A house claimed during a match takes its map at once, from what its objects and allies see then, and so does a claimed house loaded from a save made before 0.4.1. The map is simulation state, saved and in the state hash like a player's map, and so is what a hostile Gap Generator keeps for it (the building's record of the maps it shrouds). Its changes raise no discovery and no other event, and its walks write no state the match reads: they never change the match, only what the module can read. A seat stays one to the end of the match: once its claims are released its map still follows its sight. A computer house no module has claimed is no viewer: no map follows its sight, so its `Revealed` and `Visible` do not tell what it sees. In 0.4.1, map trigger actions and team script actions that reveal, shroud or grow the shroud for the player (stock trigger actions 16, 17, 31, 51, 101 and the waypoint-zone reveal, script actions 35 and 36), the timed shroud regrowth and the talk-bubble reveal still reach only the players' maps.
- Object property `Engage` (derived, high cost, `EngageResult`): whether a shooter can strike a candidate object, and if not, why. Set `viewpoint` in `find` to the shooter object (`Query.viewpoint` may be an object reference). It reuses the engine's existing fire permission and damage checks.
- Production, destination, weapon cooldown, deployment, connected zones and other read properties are in appendix section 7. `find` over objects lists objects off the map too (in a factory, a transport or a garrison); the object property `OnMap` tells them apart. The engine offers no query for what native AI would choose. For building placement use `find` with a `Placeable=1` clause.
- **Bridges.** The cell property `BridgeDeck` tells whether a bridge stands on the cell (1 a high bridge's deck, 2 a low bridge), and the object property `OnBridge` whether an object stands on a high bridge's deck. A trigger bound to a cell gets stock event 31 (`BridgeDestroyed`) when a collapse walks the span that holds the cell, whether or not the cell itself falls, wherever the map's own CellTag fires: one collapse can raise it more than once, and a bridge hut's death over a span that already has a gap raises it again. A repair raises no event; read `BridgeDeck` for what stands. The two properties are reads: they change nothing in the match. Event 31 latches the trigger like any other stock event.

**Client driving the local player.** It uses `client_send_order`: orders are validated like player input, enter the command stream and are recorded by replays. If a command accepted by `client_send_order` fails to enter the local command stream (for example under queue backpressure, locked input, replay playback or a missing command owner), the client queues a local `OrderRefused` `SimEvent` to the sending module (`RateLimited` when local command slots are full, `Other` otherwise) instead of dropping it silently. The room switch "Allow automation" (`[VERA] AutomationAllowed=` in `VERA.INI` for offline Skirmish and `HostRules::automation_allowed` in multiplayer; players change the former in Options → Extensions) sets the global property `AutomationAllowed` (0 by default). While it is 0, automated client module orders return `Refused`. Rate limits are in section 15.4. Client modules have no per-frame export: the SDK compares `client_frame()` in the render function and runs decisions only when the simulation frame changes.

**Player-installed co-pilot modules (0.6.7).** A player may place a standalone `vera:client@1.0` `.wasm` module in `<settings_dir>/Copilots/` or install one via Get Mods. Options → Extensions saves the selection in `[VERA] Copilot=` in `VERA.INI`, and its Allow Automation box changes the permission independently. Skirmish repeats both in a Co-pilot menu while an installed co-pilot is picked and automation is allowed. An offline match loads the module only then, so one that merely displays needs the permission too, and a campaign, which plays with automation off, never loads it. It runs locally as a third client source (`Source::Player = 2`) after the mod and map client modules with its own 500,000-operation render-frame budget (`CLIENT_FRAME_BUDGET`), 32 MiB memory limit (`Limits::PLAYER`), and isolated storage under `wasm-storage/copilots/<stem>/`, unaffected by `[VeraWasm] MapUI=no`. It may read visible game state and rules under the same anti-maphack rules as other client modules, build overlay-only HUD nodes (own nodes only; cannot modify engine, mod or map nodes, cannot restyle objects via `Decoration` `Tint`/`HideAnchor`, cannot hide native status bars, and cannot call `client_send_message`), and send orders within the standard client rate limits. Because it is strictly client-local, it never changes the rules digest, saves, replays, or network protocol.

**Engine-side micro routines** (0.6.5, actions `AttachRoutine` 1043 and `DetachRoutine` 1044, code only). A simulation module or bot may attach one deterministic per-unit micro routine (`RoutineKind`: 0 `Retreat`, 1 `Kite`, 2 `SpyApproach`, 3 `AirSplit`) to an alive, on-map mobile unit belonging to an undefeated computer house (the same house eligibility and bot-seat isolation rules as `order`; human and campaign player-controlled houses are refused; `Kite` is refused on aircraft; `AirSplit` requires aircraft; `SpyApproach` requires a live non-allied building that the infantry unit can legally capture or infiltrate, including neutral `Capturable=` tech buildings). A module origin may only replace or detach a routine it attached itself; attaching over another origin's routine returns `Refused`. Each origin (`Mod`, `Map`, or each individual `Bot(seat)`) may hold at most 512 routines so no seat or module can starve another. Routines are stored in `ActionHeld`, saved in player snapshots, and included in both the simulation state hash and multiplayer frame checksum (skipping empty routine maps so hashes and checksums remain unchanged when no routines are attached, even if other held state is present). Routine stepping runs once per frame during the module phase (before unit updates, outside the Wasm operation budget and `order`'s per-frame command queue cap), with initial steps deterministically staggered across up to 4 frames (`object_id % min(hold_frames, 4)`) and exact `hold_frames` cadence thereafter. Due routines query nearby hostiles through reusable spatial threat-grid scratch buffers with exact squared-lepton distances, native weapon-selection and AA/AG/warhead/MinimumRange/`Range=-2` checks, terrain passability for escape steps, and seat sight/cloak/disguise filtering (`DetectDisguise=` respected; no RNG drawn). Identical active orders are deduplicated, commands enter through the house-order command receiver (raising `Commanded` with `id` 2 `SimModule`), and routines detach automatically on completion or fallback, death/limbo, house defeat, switch to human/player control, ownership change, unreachable-goal/avoid stalls (8 cycles), 4 consecutive command refusals, or retirement of the attaching module.

### 6j. Bot seats

A bot module is a simulation module (`vera:sim@1.0`, the same ABI and SDKs as `rules.wasm`) that a player chooses for one computer seat. Each bot plays only its own seat, so two people's bots can play each other in one match while others watch. A bot comes from neither the mod nor the map and works under any mod or map. The mod's and the map's modules run as usual beside it.

**Choosing a bot.** A bot is a `.wasm` file in the `Bots` folder of the player's settings folder. Skirmish lists each file as a computer seat choice beside Easy, Normal and Hard. A launcher seats a bot with `spawn.ini` (`[HouseBots]`, [External launches](../spawn.md#bot-seats)). The launch records each bot seat with the file's name and the SHA-256 of its bytes. A seat can hold one bot, and two seats can hold the same file: each seat gets its own instance.

**Its own slot.** Each bot seat is its own module slot, after the mod's and the map's, in seat order.

- Its random stream comes from the scenario seed and its seat (section 4), so bots on different seats draw different numbers and draw nothing from the native stream or each other's.
- Its budget is 500,000 operations per frame (section 15.4), whatever the mod's `[VeraWasm]` or the player's `WasmBudget` says. Every bot gets the same budget, so a match measures the bots and not their budgets. Its memory limit is 32 MiB.
- `vera_init` runs when the match's modules are installed, and `on_scenario_start` on its first frame, after its seat's house exists. A bot never runs at the rules stage. A bot that exports `on_rules` or declares `vera.vars` variables cannot be seated, and the match does not start.

**The seat.** When the houses exist, the bot's house gets all four `ControlDomains` bits, owned by the bot, so native AI does not run for it while the bot plays. Its units and buildings may attack its own and its allies' objects, as a player's may, while it holds `Forces` (section 6i). The global property `SeatHouse` gives a bot its house reference. Mod and map modules read 0. A bot may write `ControlDomains` on its own house only, for example to leave `Production` to native AI. No other module may claim a domain on a bot's house or send it orders.

**What a bot may do.** A bot plays as a player does: its orders pass the checks its house's player's would, and like a player it may pack its Construction Yard back up into an MCV (`UndeployBuilding`) when the match allows MCV redeploy. Past that it may only help its own house, with money and the two production controls a developer trainer gives (`IgnorePrerequisites`, `InstantProduction`):

| Allowed | Refused (`Refused`) |
| --- | --- |
| Every read: `get`, `find`, `var_get`, `rules_get`, names, `has_kind` | `modify`, `unmodify`, `var_set`, `rules_set`, `ini_register`, `send_notify` |
| `action` `AddMoney` on its own house; `AttachRoutine` and `DetachRoutine` on its own units (up to 512 active routines per bot seat; stepped in the engine outside the Wasm call budget) | Every other `action`, `AddMoney` on any other house, and `AttachRoutine`/`DetachRoutine` on any other house's units |
| `order` for its own house | `order` for any other house |
| `set` of `ControlDomains`, `IgnorePrerequisites` and `InstantProduction` on its own house, `Mission` on its own objects and `Enabled` on its own triggers | Every other `set` |
| Triggers whose actions are all `Module` deliveries and that decide nothing (`decide_key` −1), with their bindings | Any other trigger: one with another action, or a decision handler |
| `random`, `log` | |

**The seat's economy.** A bot's house plays by the player's economy and combat rules, whatever difficulty the launch gives its seat. It takes none of the computer's bonuses: no opening grant (`MultiplayerAICM=`), no virtual purifiers on its ore and gems (`AIVirtualPurifiers=`), a sale refunds `RefundPercent=` as a player's does, and a second human in the match does not raise its difficulty (`CompEasyBonus=`). Its units fire and its buildings repair with the player's `[Normal]` row. Anything more for its house the bot takes with the calls above (`AddMoney`, `InstantProduction`, `IgnorePrerequisites`), by its own choice. The seat's difficulty still picks the tables native AI reads in a domain the bot gives back. A save or replay of an earlier version keeps the computer's economy it was recorded with.

**Reading the seats (0.6.10).** Every simulation module, a bot included, reads which bot plays a house through house properties ([appendix 7.5](0001-wasm-extension-modules-api.md#75-houses)): `BotStatus` (0 no bot, 1 seated and waiting for its first frame, 2 playing, 3 stopped), `BotSeat` (the seat's `raw_slot_index`, which players see as seat + 1; −1 for no bot), the strings `BotFile` and `BotDigest` (the launch's file name and the SHA-256 of the bot's bytes as 64 lowercase hex digits, read with `name_of(String, id)`) and `BotFrameOps` (the operations its last completed `on_frame` used). The house property `Difficulty` is the difficulty the house plays with, 0 easy, 1 normal, 2 hard: a computer seat's level, one step harder under `CompEasyBonus=` when more than one human (observers included) is in the match, which a bot seat never takes; in a campaign the player's houses read the chosen difficulty, as the global `Difficulty` does. `get_many` reads them for several houses in one call, and `find` over houses filters on them; a clause on `BotFile` or `BotDigest` matches only once some `get` has made the text a string, as for every string property. A known bot seat still supplies `BotSeat` without its runtime. Reads that require the missing slot return `Unsupported`, as does `BotFile` in a save without file names. They read only what every machine holds alike: the stop reason is left out, as the state hash covers only whether a bot stopped and the fault's words may differ between runtimes, while the state hash covers the file name, code and last completed frame cost. They are `sim` properties for client modules; `Difficulty` is public.

Native AI normally takes over when a bot stops. Saves from before RFC 0.5.3 may retain the stopped bot’s claims, so check `ControlDomains` to see which domains are still claimed.

A bot reads the whole simulation, as section 6i describes. The engine does not hide what the bot's seat cannot see. A fair bot limits itself with `Visible` and `Revealed` for its own viewpoint, which the seat's sight map answers (section 6i, "Seat sight"). Two bots playing for a prize should agree on that in their rules.

**A bot that stops.** A trap, exceeded budget or other fault (section 3) stops that bot alone on every machine in the same frame. Players are told the seat, the bot's file and the reason. The bot releases its claims (section 3). Native AI takes over in the same frame with the base, units and money the bot left, and the house keeps the player's economy. Any `InstantProduction` and `IgnorePrerequisites` settings stay in effect after the handoff. When a bot order reaches the front of a house queue, the game cancels the queue and applies the usual refund. The commander's active orders stay in place. The seat remains reserved for that bot, so no other module may claim its domains or send it orders. A tournament that counts a stop as a loss reads it from the stop notice, which every machine gives in the same frame. The other bots and modules play on.

**Agreeing on the bytes.** Every machine must run the same bot bytes.

- The launch carries each bot seat's file name and SHA-256. In a network match the launch, and so every seat's digest, is what every player's game admits together, so machines holding different bytes do not start.
- Each game reads the bot from its own `Bots` folder ([External launches](../spawn.md#bot-seats)) and checks the bytes against the digest before loading. A missing file or a different digest refuses the match. The player is told which seat and file.
- The state hash also covers each bot's code (the SHA-256 of its bytes) and, from 0.6.10, its file name, which `BotFile` reads, so games whose launches name different digests or file names for a seat differ at the start check and do not start together.
- In 0.5.0 a game downloads no bot. Every player of a network match needs the files beforehand, as with the official online rulesets.

**Saves, the state hash and replays.**

- A save carries each bot's bytes, memory, globals, random stream, status and seat, like any module (section 15.1, item 7). Loading it needs no `Bots` folder.
- The state hash and the multiplayer sync check cover each bot's memory digests and random stream, and its seat's claims; the state hash also covers its code, file name and last completed frame cost. A seat claimed by a bot folds into the claim state as the mod's and the map's do. A match without bots hashes as before.
- A replay records each bot seat's file name and digest. Playing it back reads the files from `Bots` and refuses a missing or different file, as a launch does.

**Network rooms.** A launcher's network match seats bots from `spawn.ini`; with `[Relay] Room`, the room's own launch seats them and `spawn.ini` may only repeat them. VERA's own LAN and online rooms do not offer bot seats in 0.5.0.

**Residuals in 0.5.0.**

- Bot `log` lines share the per-frame quota of lines shown to players (section 15.4) with every module, so a busy bot can hide another's lines for that frame. The log file keeps all of them. Each shown line names its bot's file and seat.
- Each bot costs what a module costs: up to 500,000 operations, 32 MiB with its page digests, and its trigger polls each frame. Seven bots is seven times that, which the 20,000-unit performance baseline (section 15) has not measured.
- Visibility is the bot's own business, as above.

### 7. Runtime triggers and tags

Modules create triggers using the same model as maps:

```ts
// TypeScript design sketch. convoy is the transport handle to watch.
const americans = Rules.country("Americans");
if (americans != NO_HANDLE) {
  const house = Find.houses().country(americans).first();
  if (house != NO_HANDLE) {
    const t = Trigger.on(Event.Killed).house(house).bind(convoy).enqueue(onConvoyLost).done();
    if (t != NO_HANDLE) Trigger.setEnabled(t, false);   // Pause; write true to resume.
  }
}

Trigger.on(Event.CrossesHorizontalLine) // Cell event marked for cell binding in appendix 4.1.
  .bind(Cell.at(40, 52))                // Cell binding.
  .enqueue(onLineCrossed).done();

Trigger.on(Event.TakeDamage).bind(Rules.technoType("E1")).enqueue(giPanic).done();   // Like Wasm.Tags=: each E1 runs its own instance.
```

- Newly created triggers join map triggers in the existing trigger runtime list. They have deterministic IDs disjoint from map IDs, and the trigger runtime saves and hashes them.
- Bindings (`Wasm.Tags` in INI, `trigger_bind` in code) are separate subscriptions and leave the object tag slot available. Preplaced map objects keep their tags and also receive bound triggers. A type binding made in code applies immediately to every object of that type and is available to both mod and map modules.
- An object has one tag, and a tag may link multiple triggers. Tags support Red Alert 2 compatibility. Map triggers attach through tags. An object's `Tag` property is readable and may be set to another existing tag, replacing the old tag as in the original. Modules use object bindings and cannot create tags. Multiple tags on one object would require a separate VERA RFC.
- An object with a binding, or with a tag containing a module trigger or a trigger on a new VERA event, gets its own flag. Event sites then raise those events for the object even when its type has no bindings (section 15).
- Each bound object runs its own instance of a bound trigger. Repeat state is per object, so a one-shot trigger fires once per object. Type bindings share one trigger definition. Per-object state is allocated only when it differs from the default, such as after a one-shot trigger fires (section 15). Disabling or removing a trigger affects every instance. If the definition's house is 0, the trigger house is the subject's owner at firing time. The tag holder is the object raising the event.
- Removing an object drops its bindings. The trigger remains and may be removed with `trigger_remove`. `trigger_unbind` removes bindings early. Object, tag and trigger removal use existing trigger-runtime cleanup to detach links.
- Numbers: event and action tables are independent, and both keep stock and Ares numbers (events 0..88, actions 0..149). Below 1000 there are only meanings that stock or other extensions already have. New VERA kinds are numbered from 1000 upward in each table, and an allocated number never changes or is reused. Drafts up to 0.0.25 wrote them from 100000; the engine numbers them from 1000, so draft number 100000 + n is 1000 + n. In version 1, stock map triggers accept only action 1036 (`Module`) from 1000 upward. Another such action in `[Actions]`, or any event from 1000 upward in `[Events]`, refuses the match and names the trigger, because stock treats an unknown event as true. Not implemented in 0.1.0: map triggers neither run action 1036 nor refuse the other VERA numbers. Maps with module actions set `VeraMinVersion` (0.1.0 refuses a map whose `VeraMinVersion` is newer than the game, but not a module map without the key).

### 8. Changing rules

| When | What may change | Mechanism |
| --- | --- | --- |
| `on_rules` | Any rules key, new types (not AI definitions, section 6d) | `rules_set(section, key, value)` takes INI text and uses native INI readers, clamps and postprocessing. Included in the lobby hash. |
| During a match, by type | From 0.3.0 the allowlisted keys: `[General] BuildSpeed=` and a TechnoType's `BuildTimeMultiplier=` | `rules_set` with INI text, read by the native readers. Other keys, and `set` on type or global rules references, return `Refused`; a type section naming no TechnoType returns `NotFound`. Use properties, actions and modifiers for per-object changes. |
| During a match, by object | Health, owner, mission, rank, ammo, variables and modifiable properties such as multipliers | Existing per-object owners through `set`, `modify` or actions (section 6c). |

- `rules_get(section, key, out, cap)` reads the raw string except during module initialization. Common keys also have typed properties on type and global rules references ([appendix 7.7](0001-wasm-extension-modules-api.md#77-types-and-rules)), giving the parsed value the engine actually uses. Keys the engine never reads are accessible only through `rules_get` on merged text. During `on_rules`, `get` sees values processed before the current layer. Writes in this call become visible to `get` after layer processing. A `set` on a type reference is equivalent to calling `rules_set` with the value's INI text (not implemented in 0.1.0: such a `set` returns `Unsupported`).
- Minor versions open in-match changes key by key. Each key must first list all its readers and state what happens to existing objects, projectiles in flight, production in progress and timers, and which caches to invalidate. Values go into an overlay the simulation owns, saves, hashes and replays.
- The 0.3.0 keys are the production keys `Time_To_Build` reads at each build start and rate pass. A write takes effect at once in the module phase: every house's running builds take their new rate, as after a power change, and the running step keeps its timer. The sidebar's clock before a build starts reads the same value. Writing the value the rules loaded removes the key from the overlay. Combat keys such as weapon `Damage` have over a hundred readers, so they stay read-only.
- New types cannot be added during a match.
- When Ares or Phobos is enabled, modules see its rules keys and can change them in `on_rules`. They are likewise read-only during a match.

### 9. Example: projectile trajectories

All four tiers run in `rules.wasm` because they determine what gets hit. `ui.wasm` can add visual effects such as trails and lighting.

| Tier | Mechanism | Cost |
| --- | --- | --- |
| 1 | Set existing keys in `on_rules` (`Arcing`, `ROT`, `Vertical`; Phobos `Trajectory=` is not ported yet and would belong here) | No in-match cost |
| 2 | Weapon firing or projectile detonation triggers for additional projectiles, splits at the detonation point or chains | Per event, only for bound types |
| 3 | Decidable `Launch` returns a path (appendix `PathSpec`: Bézier, parabolic, spiral or waypoints). The engine advances the projectile along it using fixed point. | One decision per projectile |
| 4 | Per-frame decidable `ProjectileFrame` runs in the engine's own projectile advancement order, before each bound projectile moves. The handler reads velocity (`VX`, `VY`, `VZ`) and position, then supplies new velocity, position or module data, or requests detonation in the result area (appendix `ProjectileStep`). | One call per bound projectile per frame |

- Tiers 3 and 4 are preview. They add only event kinds and require no new exports.
- The module path (a `ProjectileFrame` step or a `Launch` path) replaces the "compute candidate position" step of native advancement: the homing arm, the Vertical arm or the ordinary trajectory. Before it, waiting animations and lost targets run as usual, and a projectile ended by them is not asked that frame; the engine's frame fuse currently has no writer. The detonation tests inside the homing and Vertical arms (arrival snap, safety altitude, closing rate, bridge decks, `DetonationAltitude`) belong to the replaced step and no longer run: a module requests detonation itself when it wants one. After it run, as usual and in order, the ordinary trajectory checks (ground, bridge, wall, building, leaving the map), range, firestorm walls, shared collision probing, proximity fuses (still measured to the target coordinate frozen at launch) and detonation. A normally homing projectile on a module path gets these ordinary checks too. Collision, damage and warheads stay with their owners.
- Velocities are fixed point (16 fractional bits) and convert exactly to and from the engine's binary64 velocity; a step that sets no velocity keeps every bit of the old one. The engine clamps module output: velocity, path speed and per-frame displacement to 2,048 leptons per axis (section 15.4). A supplied position is the candidate, otherwise current position plus the integer part of the velocity. Requesting detonation is a hit at the candidate, but leaving the map takes priority: the projectile is removed without detonating, as natively. Collision checks the candidate point only, not the segment to it. When `ProjectileFrame` answers in a frame, the path does not advance that frame.
- Paths: each frame the engine adds the speed to the progress and places the projectile at that fraction of the path length L, all in integers. `Bezier` uses the launch position and the points as control points, L being the control polygon's length; `Parabola` follows the line to its one point raised by `4h·u(1−u)`; `Spiral` follows the same line offset sideways and up by radius `4r·u(1−u)` at an angle turning once every `param[1]` frames; `Waypoints` goes straight through each point in turn. The path's end is a hit. Each frame the velocity is set to the step taken, so the projectile faces along the path.
- Each projectile has 16 bytes of saved and hashed module data (`Data0` at bytes 0..7 and `Data1` at 8..15, each a little-endian `i64`), kept in a side table indexed by projectile (section 15.1, item 9) and writable with `set`. Decision handlers cannot call `set`. `ProjectileFrame` writes back module data through `ProjectileStep`, retaining the read-only handler contract. `ProjectileFrame`'s elapsed frames count from launch when the type had a bound decider then, or the projectile has a path or plan data; otherwise from the first request.
- To split at the detonation point, use the coordinates in the `Detonated` record ([appendix 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events)). The module action uses `CreateProjectile` with absolute starting coordinates in `ProjectileSpec` to spawn new projectiles there. The original projectile in the record is already gone.

**Salvos.** Attach a module action to the weapon's `Fire` event and use `CreateProjectile` for each additional projectile, with its own type, module data and starting offset. Distinct custom paths use `Launch`; otherwise each follows its native trajectory toward its own target. The action reads the shooter, target and native projectile from the event (SDK fields `shooter`, `target`, `projectile`). The native shot launches during the unit update, while module shots launch in the module phase. They lag by exactly one advancement and start from the shooter's position at that time.

**Decidable `Fire`** avoids this delay. Its result is a firing plan: a list of projectiles to spawn in the result area, each with type, weapon, target, module data and start offset (appendix `ProjectileSpec`). The result slot holds the entry count.

- The engine asks at the instant the native shot would launch, once the native launch has a solution and the bullet payload (damage with its multipliers, a Prism support bonus, Ares range) is built. The shot's random draws have all happened, so a plan moves no random stream. The engine spawns the planned projectiles at once and omits the native projectile. A handled empty plan fires nothing but still counts as fired. An unhandled decision retains the previous result. The first link receives the native shot as one entry: the native projectile type, weapon −1 (the shot's own weapon and payload), target 0, module data 0, offset 0.
- Not asked: a shot whose launch has no solution (it fails natively, leaving rate of fire and ammo alone), the arms that make no bullet (`Suicide=`, Sonic, Spawner, Drain, DiskLaser) and `LimboLaunch=` weapons, whose bullet carries the firer (Parasite).
- An entry equal to the native one (same type, target 0, offset 0) flies at the native bullet's velocity. Other entries take firing's scalar launch math (without radial fans, lead, launch scatter, the Lobber high arc or building pitch) from their origin to their target; entries without a solution are skipped. The first entry that makes a bullet takes the native bullet's id, the others new ones, also when firing refuses that first bullet (an Ares firestorm burns it).
- All other native firing effects occur normally: rate-of-fire timer, ammo use and reload, burst counter, sound, muzzle animation, recoil, particle systems and firing-related uncloaking or reveal. Railgun line damage and laser, bolt, beam and wave effects still draw toward and act on the native target. What reads the bullet after the shot (a unit's Scalable, an aircraft's bomb velocity) reads the plan's first launched projectile.
- Each planned projectile raises `AttackedBy` and, from 0.6.14, `ProjectileIncoming` on its target object. The delivered `Fire` event still occurs with `projectile` equal to 0.
- If mod and map both decide the shot, the map receives the mod's plan and may keep, edit or replace it.

### 10. Client modules

After building the UI tree and reading the INI layout, the engine calls the client's start function. Each render frame delivers events before calling the render function. See [client exports](0001-wasm-extension-modules-api.md#22-exports).

**UI tree.** The engine owns the nodes, lays them out and draws them. Modules find nodes by part name in the active layout (the section name without the layout prefix, i.e. the name in `Parts=`), create or remove nodes and update properties. The engine batches changes per render frame.

**Node ownership.** Every node records its source: engine and mod INI layout, mod module, map INI layout or map module.

- The mod client module may read, write and remove any node to replace or rearrange the match UI.
- With `MapUI=overlay`, the map client module may find and read any node but may write and remove only the map's nodes. Other writes and removals return `Refused`. Its new top-level nodes are drawn above the match UI in the overlay.
- `MapUI=full` gives the map module the same permissions as the mod module. `MapUI=no` skips loading the map's `ui.wasm` and displays a lobby notice.

Authors supply two parts:

- **Static layouts** use INI, without precompilation, and an entirely static UI requires no module. Mods use [`veraui.ini`](../interface-layout.md) with its existing location, side selection, player overlay and comparison rules. Modules must not assume that a part exists. A map writes `[VeraUI]` (`Parts=` lists top-level parts) and `[VeraUI.<part>]` (keys as for added `veraui.ini` parts) in its own file. It is the same for all sides, only adds parts owned by the map and puts top-level parts in the overlay. `MapUI=no` ignores these sections. `MapUI=full` widens only map module permissions and does not let map INI replace the mod layout. Player layouts do not alter map parts.
  - Both add the `Image`, `Bar` and `List` types. A `Button` may have just `Label` or `Art` without `Command` (producing only `Click`). `Text` may use `Label` instead of `Value`. Rows and columns do not nest in version 1.
  - Lookup by name searches the module's own source first, then engine, mod and map, taking the first created within a group.
- **Dynamic behavior** uses module code to find and update nodes by name or create new nodes.

See [client nodes](0001-wasm-extension-modules-api.md#710-client-nodes) for INI node kinds, layout keys and writable properties. TypeScript modules may use React- or JSX-style libraries internally.

**Other client capabilities.**

- Version 1 has no per-object display (`Decoration`) or map markers (`MapMarker`), which are left to later minor versions. Gameplay properties such as cloaking belong to simulation modules.
- Local actions (`client_action`) play sounds and EVA voices, move the camera, select locally, flash an object, display a message or register a hotkey. Camera, cursor and local settings are also client-owned references. `Camera.cell()` reads the camera cell and `Camera.jumpTo(cell)` jumps to a cell. Lepton-precision camera writes are left for later. Version 1 local settings are the read-only `Viewer` and `IsSpectator`. Modules cannot read or write other player settings.
- Clicks on clickable nodes do not reach the map. Map clicks reach the module as `MapClick` client events and normally also reach the game. Setting the cursor's `CaptureMapClick` to 1 sends map clicks exclusively to the module. Game hotkeys take precedence over conflicting module hotkeys. The client may read the cursor's screen position and the cell beneath it (appendix 7.10).
- Unit selection and button clicks are client events. To change the game, send a message for the simulation module's `on_message`, keeping multiplayer and replays consistent.
- Client modules can issue standard player orders (move, attack, deploy, build, etc.) through `client_send_order`. The engine validates these like all player input. Simulation modules use the same command table for computer houses (section 6g) and give any house's units missions (`SetMission`). Messages carry custom logic.
- Images, animations and models are referenced by name, independent of file format, allowing future asset formats (a separate RFC) without API changes.
- `client_log` writes to the in-game console.
- Player-installed UI modules are deferred. The mod or room may prohibit them.
- Nodes a module creates have no name; a module may write `Name` once with `client_set_bytes` on a node it created, unique within its source (the map module and the map's `[VeraUI]` parts form one group), otherwise `Refused`. INI and engine nodes keep their names, read-only.
- `client_init` and `client_on_start` each have a one-time budget, outside the render frame's budget.
- Client modules run only on this machine: one that fails to load or faults is disabled alone and its nodes are removed; the match goes on. After loading a save, client modules start again from `client_init` (they are never saved) and keep their local storage.
- A match with `ui.wasm` but no simulation module still forwards `SimEvent`.

**Map text.** Version 1 adds no translation format for maps and uses CSF in the files distributed with the map: one language per map, under existing CSF rules (`ra2md.csf` replaces the whole table, additive tables require Ares). A standalone map file cannot carry a string table and uses existing CSF entries or literal text. The simulation only passes labels and never looks up CSF or translations, so players' language files do not affect simulation results.

**Storage.** Each mod and each map has its own quota-limited local key/value store for settings, achievements and progress shown only locally (it is not campaign carry-over, does not roll back with results, restarts or loads, and section 6e covers cross-mission state), (`client_storage_read`, `client_storage_write`).

- A mod's store is keyed by its `[Mod] Name`. A map's store is keyed by its storage ID (`[VeraWasm] StorageId=`, defaulting to the map filename). Edited maps retain the store if the ID stays the same.
- A map client module uses the map's store even under a mod. A downloaded map cannot read or change mod data.
- Only client modules access storage. Data affecting a match enters the simulation by message and becomes part of the command stream.
- Keys are 1 to 64 ASCII bytes. A single value is at most 16 KiB. Each mod or map gets at most 256 keys and 256 KiB total, including keys and values. An over-limit write returns `Refused` and leaves storage unchanged. Writing a zero-length value deletes the key. Limits are fixed per API major version (section 12).

**Notifications** travel from the simulation module to clients.

- Resolve a name once to an ID. For notification names `lookup` returns the 32-bit FNV-1a hash of the UTF-8 name after ASCII lowercasing (fold only `A` through `Z`). This is identical on every machine and on both sides. A name hashing to −1 is rejected at load time (section 3, step 7).
- Simulation modules declare the notification names they send. At build time the SDK writes the module project's configured list into the `vera.notify` Wasm custom section (the configuration is SDK documentation, outside the engine API). Client modules declare no names. A declared name may have no client receiver.
- `lookup` returns `(−1, NotFound)` for a name the simulation module did not declare, or, on the client, one no simulation module in this match declared. The engine keeps the declared-name table, so a client cannot match an undeclared name by hash. Load-time collision checks (section 3, step 7) ensure every declared name has an ID.
- `send_notify(to, id, ptr, len)` addresses the client of house `to`'s player. Zero targets every observer client. Each client module there receives a `Notify` event with ID, data and sending module origin. Replay viewers receive the notifications for their chosen player's or observer's perspective. Notification size and per-frame count are bounded (section 15.4). An excess returns `Refused` from `send_notify`.
- Messages from observer clients are rejected.

**Simulation events.** The client event `SimEvent` forwards some of the player's own simulation events to client modules: `data` and `data_len` in `ClientEventRecord` point to one `EventRecord` in the delivery area (as for `Notify` data). The forwarded kinds are fixed as `Commanded`, `OrderRefused`, `TakeDamage`, `Killed`, `Birth` and `AttackedBy`, with later additions as table entries. Only events whose subject is the player's own object and house events addressed to the player's house are forwarded. `other` is 0 when it is an object the local player cannot currently see. Nothing is delivered while catching up frames.

**Client reads** (`client_get`, `client_get_many`, `client_find`, `client_var_get`, `client_rules_get`) expose only what the local player's UI can show. Notifications carry any other information. The property tables specify access in their client column.

- The player's house and objects (including superweapons) expose entries marked all, own and seen. Properties marked sim and team and modifier objects are simulation-only.
- Other houses, including allies, expose only public information (name, country, side, alliances, defeated and human flags). Money, power, buildings, production, tech level, superweapons and statistics are hidden.
- Currently visible objects owned by other houses expose type, position, owner, health and visible tint and laser trails. Passengers, target, mission, rank, ammo, modifiers and true disguised identity are hidden. A disguised enemy reads as its apparent type and owner.
- Objects under shroud and unseen foreign objects under fog are absent. The engine keeps no last-seen copy. Cloaked enemies are absent unless detected. Cell terrain type and height are public because the map file itself is public. Waypoint numbers are public. Other cell properties follow sight, viewpoint or simulation-only restrictions in appendix 7.6.
- Variables follow their visibility (section 6e). Triggers and tags are simulation-only. Viewpoint properties use only the local player's house.
- `client_rules_get` (0.6.6) reads raw INI values from the match's merged rules (available even without simulation modules and after loading a save), refusing map-placed entity/geometry/pack sections (`Units`, `Infantry`, `Structures`, `Aircraft`, `Terrain`, `Smudge`, `VeraDerelicts`, `IsoMapPack5`, `OverlayPack`, `OverlayDataPack`, `Preview`, `PreviewPack`, `Tubes`), sim-only script/trigger/team/AI/house/waypoint sections (`Triggers`, `Events`, `Actions`, `Tags`, `CellTags`, `TeamTypes`, `TaskForces`, `ScriptTypes`, `AITriggerTypes`, `AITriggerTypesEnable`, `VariableNames`, `Houses`, `Waypoints`, plus dynamic team/taskforce/script/pure-house sections), embedded map packs (`Digest`, `VeraWasmRulesPack`, `VeraWasmUIPack`), and scenario-house keys on shared Country/House sections.
- Observer modules see the observer's permitted view, potentially the whole map when the room allows it. Observers have no house. Own-house queries have an answer only where the room shows the observer that house's information.
- Client writes are limited to client-owned nodes, camera, cursor and local settings. Clients cannot write simulation state, the simulation never reads client state, and clients have no direct channel to each other.

**Communication.** Simulation-to-client delivery is local. Clients read visible state and variables and the simulation sends notifications with `send_notify`. Client-to-simulation traffic uses the command stream exclusively:

- `client_send_message(ptr, len)` inserts a message into the command stream. After the command delay it reaches the same-origin simulation module's `on_message` on the same frame on every machine.
- `client_send_order(ptr, len)` sends a standard player order. From 0.3.0, while a module handles a batch of client events, it may send one order for each player input in the batch as the player's own, as a click on the native sidebar sends one: a `Click` on one of its own nodes, a `MapClick` while it captures map clicks (`CaptureMapClick`), and one per distinct key among its `Hotkey` events. These orders need no `AutomationAllowed` and stay outside the automation rate limits. Any other order is playing for the local player (section 6i), which needs the global property `AutomationAllowed` (room switch "Allow automation") to be 1 and otherwise returns `Refused`. Rate limits are in section 15.4.
- The local action `BeginPlacement` (0.3.0) enters the game's own building placement for the local player's ready building of a type, as clicking its cameo does: the cursor, foundation preview, placement checks and the `PlaceReadyBuilding` command are the game's. The client event `PlacementEnded` reports when that placement ends, placed or cancelled. Together with `client_find` over types (`Buildable`, `ProductionQueued`), the house's `Factory.<Kind>.*` properties and the input orders above, a module can build its own sidebar.
- Both inputs are untrusted. The simulation validates contents. The engine supplies the sender and modules cannot forge it. Size and rate are bounded (section 15.4). Replays record both.

A complete round trip: the player clicks a button, the UI sends a message, the simulation validates it and writes a house variable, and the UI reads the variable to update the button.

```ts
// ui.wasm — TypeScript design sketch
import { ReinforcementsBought } from "./generated/vars";
const BUY_MESSAGE = new Uint8Array(1);           // Message type 1: purchase.
BUY_MESSAGE[0] = 1;
let buy: Node = 0;

onStart((): void => {
  buy = Ui.find("BuyReinforcements");            // A button from veraui.ini.
  Node.setClickable(buy, true);
});
onClientEvent(ClientEvent.Click, (e: ClickEvent): void => {
  if (e.node == buy) Client.sendMessage(BUY_MESSAGE);   // client_send_message
});
onRender((dt: f32, alpha: f32): void => {
  const me = Client.viewer();                                   // NO_HANDLE for observers.
  if (me == NO_HANDLE) { Node.setVisible(buy, false); return; } // Observers have no house. Scope 0 (global) is invalid for a house variable.
  Node.setVisible(buy, ReinforcementsBought.get(me) == 0);      // client_var_get permits private variables of the player's own house.
});
```

```ts
// rules.wasm — TypeScript design sketch
import { ReinforcementsBought } from "./generated/vars";
const HTNK = Rules.technoType("HTNK");

onMessage((sender: House, data: Uint8Array): void => {
  if (data.length != 1 || data[0] != 1) return;                         // Validate all untrusted message contents.
  if (HTNK == NO_HANDLE) return;
  if (ReinforcementsBought.get(sender) != 0 || House.money(sender) < 2000) return;
  const tank = Action.createObject(Waypoint.cell(3), HTNK, sender);     // Occupied cell: NO_HANDLE (Refused).
  if (tank == NO_HANDLE) return;                                        // Charge only on successful creation.
  Action.addMoney(sender, -2000);
  ReinforcementsBought.set(sender, 1);                                  // Visible on the client's next read.
});
```

### 11. Multiplayer

- Embedded modules travel with the map. Mod modules are included in the existing mod-file check.
- The lobby compares module hashes and required API versions, reading each `[VeraWasm] Api=` before loading modules. A map or mod needing an API unavailable in the room's game cannot be selected. Offline, an incompatible save or replay is rejected. Each refusal identifies the required version. In 0.1.0 the lobby does not compare `Api=` yet: a map whose `Api=` this game does not serve fails when the match loads, naming the version, and the mod's `Api=` is not checked.
- Mod `[VeraWasm]` keys reside in `rulesmd.ini`, included in the mod digest compared by every player. No module keys go in `mod.ini`, which the digest excludes.
- The engine supplies the unforgeable sender of each message. Message size and per-frame count are bounded.
- Only the target player or observers receive a notification. The author is responsible for its bytes, which the engine cannot filter.
- Multiplayer exchanges commands only. Reconnecting players resimulate the entire match from the start, including modules. Module messages are commands and need no extra transfer. Module work per frame also slows catch-up. Notifications are suspended and client modules do not run during catch-up. They receive one `client_on_start` afterward.
- Saves and replays record game version, module hashes and API version. A mismatch against the installed mod or map rejects the save or replay and identifies the modules. Older versions reject saves and replays from newer versions with a message.
- Rooms require the same game version for all players. Mixed-version rooms cannot start.
- Offline, older pre-module releases can run a module map without its modules. They ignore `[VeraWasm*]` sections and module trigger actions do nothing. Already released builds cannot be changed, so this is a documented legacy limitation. For subsequent builds the release immediately preceding module support adds a map key `[Basic] VeraMinVersion=` (name tentative) that rejects maps requiring a newer version with a message naming it. Module maps set this key.
- Bot seats (section 6j) travel in the launch as each seat's file name and SHA-256, never as bytes. A game whose bot file is missing or different refuses the match. A build without bot seats does not read `spawn.ini`'s `[HouseBots]` and seats its own AI instead; its start state differs from a newer game's, so a network match between them is refused at the start check.
- Update [Networking](../Networking.md) to cover released games, mixed-version rooms and rollbacks.

### 12. Versions and ABI

- A WIT-syntax interface definition and machine-readable tables (event kinds, action kinds, properties, name kinds, node kinds and other enums) are the sole API source. Project generators produce Rust and TypeScript SDK wrappers, reference docs and compatibility checks. Other bindings use the same tables. WIT describes the interface. Modules do not use the Component Model canonical ABI. Not implemented in 0.1.0: there is no WIT file or WIT-based generator yet. The tables live in the engine's sandbox crate (import list, property, event and action name tables), the appendix documents them, and the hand-written Rust SDK is checked against them by tests.
- The binary interface is a core module ABI: core Wasm imports and exports, `i64` references and values, `i32` IDs, pointer plus length for strings, bytes and buffers, and batch results written by the host into module buffers. Host imports return at most one value: a call that yields a value returns its status and the host writes the value through out pointers into module memory, because stable Rust and AssemblyScript cannot import multi-value functions. Modules may still use multiple return values internally (section 3). Appendix signatures specify values, statuses and pagination positions.
- Freeze imports and exports for both interfaces ([appendix 1](0001-wasm-extension-modules-api.md#1-simulation-abi) and [appendix 2](0001-wasm-extension-modules-api.md#2-client-abi)). Event kinds, action kinds, properties, name kinds, search scopes, node kinds, client event and action kinds, and all other enums are append-only tables extended in minor versions. `has_kind` permits fallback on older engines missing an entry.
- A future major version may layer a Component Model adapter over the core ABI. Existing modules continue using the core ABI unchanged.
- Versioned packages are `vera:sim@1` and `vera:client@1`. Version numbers have major and minor components. New majors are incompatible, and each released major remains available permanently through an adapter. Minor releases are additive. Imports declare the required major and minimum minor through the module name `vera:sim@<major>.<minor>` or `vera:client@<major>.<minor>`. 0.1.0 implements `1.0` only and accepts exactly `vera:sim@1.0` and `vera:client@1.0`. The map or mod declares the same version in `[VeraWasm] Api=`. Both interfaces share a version and release together, so one `Api=` covers both. The lobby checks every player's game against it. Load-time validation checks imports against it (section 3).
- Unstable interfaces live under `vera:unstable/*`, require explicit opt-in and may change without notice. These and `0.x` previews are outside the released-version guarantee. They have no permanent adapter and modules using them run only on the version for which they were built.
- Every released version remains available. A thin adapter wraps the current implementation for older modules. It never passes an undefined value to them. It suppresses events absent from their table, hides newer properties and maps newer status or enum values to values defined in their version, according to mappings in the interface definition.
- CI builds and runs compatibility cases for each released version from Rust SDK sources in the repository. No Wasm binaries are committed. Each release adds cases. In 0.1.0 engine tests run the Rust example modules when given their built `.wasm` files. No version has been released yet.
- Metering units, host function costs, default budgets and limits are fixed per major version (section 4).
- Functions and entries may be deprecated with author warnings. They are never removed from a released version.
- Released functions, properties and table entries retain their units and meaning. Changes require a new entry or version.
- `vera.actions`, `vera.notify`, `vera.vars` and `vera.delivery` (delivery area declaration) use [fixed custom section layouts](0001-wasm-extension-modules-api.md#custom-sections) beginning with a format version. Names are UTF-8 restricted to ASCII, with ASCII-only case folding.
- Module actions and decision handlers use module-chosen 32-bit dispatch keys in trigger definitions. Event records carry the key, and SDK-generated `on_events` and `on_decide` dispatch on it. Handlers need no individual Wasm exports. `vera.actions` maps names to keys. Only handlers referenced from INI or maps need names. Keys are local to the module. Cross-origin names resolve only in INI (section 2).
- INI registration (section 6h) uses no custom section: the initialization function registers keys, registries and module event names by calling `ini_register`, and development tools read them by running only the initialization function in a sandbox.

### 13. Tooling

| Need | Provision |
| --- | --- |
| Getting started | TypeScript and Rust templates for `rules.wasm` and `ui.wasm`; one example mod per language |
| Size | Small release builds in the SDK, size guidance per language, map embedding limits |
| Maps | `asset` commands to embed, extract and validate modules |
| Iteration | SDK watch mode rebuilds on save. In offline developer mode the game watches and reloads `.wasm` files, resetting module state. |
| Errors | Show the failing export and error in-game. The SDK passes error details and source location to the engine. When a module carries debug info, a trap's stack trace shows source file and line. |
| Debugging | In developer mode (offline only, desktop): Wasm core dumps on trap; breakpoints, single-stepping, inspecting locals and the call stack, and watching writes to module memory; sampling profiles per function, written as files Firefox Profiler opens. Debug instrumentation does not change the operation count. |
| Cost | Overlay per module per frame: operations and engine work on its behalf (polls, hashing), trigger deliveries, decision requests and skips, queued backlog and used memory (`memory.size`). Warn on `bindAllTypes` triggers. |
| Documentation | Reference generated from the interface and tables, task-based tutorials |
| Map editor | FinalAlert2 data-file entries for new events and actions |
| Testing | Run module maps headlessly and assert results using the existing headless scenario runner |

Implemented in 0.1.0: the `asset` commands `wasm-check`, `wasm-embed` and `wasm-extract` (for simulation modules only: they neither write `[VeraWasmUIPack]` nor check or extract `ui.wasm`), the in-game notice naming a stopped module and its fault, module `log` lines in the chat list (8 per frame) and the log file, the Rust SDK's example modules and mods, a modder guide and tutorials, and headless tests through the scenario runner. The other rows are not implemented in 0.1.0.

### 14. Project contract

- Extension module support ships in every build. It is distinct from the browser build features `wasm`, `wasm-net` and `wasm-threads`. Enable it at runtime when a mod or map supplies a module or uses any extension key (`Wasm.Tags`, filters, INI atomic actions, `[VeraWasm]`). Never gate gameplay behind a build feature. Enabling modules enables the modifier owner (section 6c).
- Choose the Wasm runtime per platform, behind platform build features as permitted by the project contract. Desktop uses a native engine (Wasmtime, with its fuel and NaN canonicalization off). The browser uses its own WebAssembly engine (open question 1). Standalone WASI tools use the wasmi interpreter. All run the same rewritten bytes (sections 3 and 4). The simulation accesses them through the same interface, keeping `vera20k-core` and `sim/` buildable for browsers. A browser module instance belongs to the main thread, so a browser match with modules keeps its simulation ticks there.
- Every module call accesses state through its existing owner. Properties, modifiers and variables each have one owner. The API introduces no competing state.
- Document the feature for modders under `docs/`. Update `docs/en/modding.md`, which currently describes mods as data and says VERA20k does not run their programs. Explain that modules run in a sandbox without file or network access, and simulation modules also lack clock access. The Mods menu and map list must identify mods and maps containing modules.
- Report module errors in-game as well as in logs.

### 15. Performance

Use 20,000 units and 30 houses as the performance baseline ([simulation thread budget](../sim-thread.md)). Hot paths use IDs or references cached during initialization. Reserve names for initialization and infrequent rules edits. Batch reads, pagination and event delivery use module buffers. Searches allocate no memory and sorting cost scales with results. Write per-frame projectile data directly into module result areas. The SDK reads events in place without allocating per-object or per-event wrappers.

#### 15.1 Implementation requirements

Review each of the following as an implementation acceptance criterion.

1. **Zero module overhead when absent.** Every event site and decision point checks a flag first. When clear, it builds no payload and runs no further module code. Each bound object and each object receiving a tag with a module trigger sets its own flag (section 7). Keep these flags in a side column in entity storage so the check does not load the object. Type, weapon, warhead and projectile-type binding flags live in mutable simulation tables. Rules data is read-only during a match, while type bindings can change.
2. **Cache effective values on change.** Adding, removing or expiring a modifier recomputes the affected effective property and caches it on the entity. Hot loops (movement, firing eligibility and target scoring) read only that cache, without side-table lookups or modifier composition. An unmodified property reads its base value. Store absolute expiry frames and bucket modifiers by expiry. Per-frame cost scales only with modifiers expiring that frame. Derive `Remaining` from expiry. This matches existing engine multiplier layers.
3. **Use Phobos read stages, operation order and rounding for equivalent modifiers** (section 6c), to Q16.16 precision. Shared code ships in every build. Runtime switches enable Phobos keys or module modifiers independently. No build feature gates them (section 14).
4. **Decide only at commit.** Call decidable events synchronously in deterministic engine commit order. Speculative or parallel precomputation (target acquisition previews, pathfinding batches, pursuit scoring) may discard its results and never issues calls. `count` is always 1 (section 6f). Delivered events likewise occur at result commits and never during speculative calculation (section 5).
5. **Decision-handler randomness** uses a substream derived from the request (key in section 4), so the number of decision calls never changes the module's main stream (section 4). A handler may write its own module memory since calls occur at commit in deterministic order.
6. **`ProjectileFrame`** (preview) runs inside the engine's projectile advancement loop in engine order, just before the projectile moves (section 9). There is no separate pre-advancement phase.
7. **Module memory hashing.** Hash only the memory grown so far (`memory.size`). Rotate through pages, hashing 1/15 each frame and combining with cached digests from other pages. The page count enters the digest, and new pages take digest 0 until their turn instead of being hashed together in the frame they appear, so there is no spike. The digest works on words and stays within the section 15.4 target at the memory limit. 0.1.0 digests each 64 KiB page with XXH32 and refreshes page p on frames where p ≡ frame (mod 15).
   - The **rotating hash** serves multiplayer sync checks and state hashes recorded periodically during a match. It guarantees only that a page difference persisting until that page's next turn becomes visible within 15 frames of the write, barring digest collisions. A difference that appears and disappears between checks, including one with the rotation's own period, may never be seen.
   - The **full hash** is computed on demand. It rereads all current module memory, neither using nor updating cached digests, and otherwise covers what the state hash covers. Save/load equivalence, cross-platform consistency and replay endpoint checks must use it. To locate the first divergent frame, replay on each machine and compute it every frame.
   - **Saves** hold module bytes, page count, nonzero pages in ascending page order (concatenated, DEFLATE level 1), globals and the rotating digests. On load, check page count and decompressed length against the limits first. Rotating digests only keep online checks after loading equal to a continuous run and are no evidence that memory was restored correctly. Do not save the merged rules text again with modules (not implemented in 0.1.0: a module save still carries it).
8. **Presentation snapshots exclude module state.** Per-frame copies for drawing exclude module instances, linear memory and globals.
9. **Sparse instances and side tables.** Store variables, modifiers, bindings and per-projectile module data in reference-indexed side tables, and type bindings in type-indexed tables. Allocate only for objects and types using them. Allocate per-object trigger state only when it differs from the default (section 7). Save and hash these tables. Update their contribution to each frame's sync check incrementally on writes without scanning all entries every frame.

10. **Engine work on behalf of modules is bounded.** Polls check whether they are due before collecting holders, and holders of type bindings do not come from scanning every object each frame. Searches use house, type and area indices. Adding and removing queue entries, bindings and modifiers never grows quadratically with the totals. This work is either charged to the module or has a per-frame cap independent of the object count, and the cost overlay shows it.

11. **Switches over per-frame decisions (0.3.0).** House production control is read by the engine in its own loops, never asked of a module: `IgnorePrerequisites` and a `ProductionAllowed` grant are one flag check in CanBuild; `BuildTimeMultiplier` and the live production keys are read where `Time_To_Build` is computed (build start and rate passes), and a change reruns the house's rate pass once; `InstantProduction` walks only the factories of the houses that hold it, after the Factory sweep. Without these, each read is one empty-map check. A `ProductionAllowed` decider bound to many types instead costs one `on_decide` call per house and type every frame, so lifting a whole house's gates is a property, not a decision.

#### 15.2 Hard limits on modules

These are proposed defaults, with values in section 15.4, fixed per API major (section 12) once measurements confirm them (open question 7).

- **Per-frame operation budget.** Each module gets one budget per frame regardless of record count. The slowest machine sets lockstep speed, metering slows module code, and browsers may be slower still. Size the budget for the slowest supported platform: the proposal is about 2 ms of operations there. Defer excess work to the next frame, leaving records queued (section 5). Disable and report a module that cannot keep up within the backlog cap.
- **Memory limits.** Map modules: 16 MiB. Mod modules: 32 MiB, plus 8 MiB for each "mod AI" seat in the room (section 6i). Bot modules: 32 MiB each (section 6j). The rewrite caps memory at this limit (section 3).
- **Raise events by binding scope.** High-frequency events and decidable events scoped to objects or types fire only for corresponding bindings. Global decisions follow the event table (sections 5 and 6a). The cost overlay warns on `bindAllTypes` (section 13).
- **Charge derived properties.** Charge the owning module for evaluating derived properties such as `NearbyEnemyCount` and `TargetInRange` in a filter (section 6a). The property tables mark costly derived properties. In 0.1.0 every host call costs 50 operations plus its work: 10 per value `get_many` reads and per reference `find` returns, 2 per candidate `find` examines plus 6 per clause, and 60 more per candidate for a clause on a "derived, high" property.

Provided every host call is charged by work in advance and engine work on its behalf is bounded (15.1 item 10), a poorly written module falls behind, or is disabled when a single call exceeds its limit or its backlog overflows. It cannot stall or desynchronize the match.

#### 15.3 SDK defaults

SDKs and templates stagger periodic work by object or house. Use one `get_many` for multiple objects or properties. Use filters for conditions that can be checked before queueing. Area effects use long-lived modifiers added on entry and removed on exit.

#### 15.4 Preview values

These are preview defaults, not frozen values. Values marked "measure" freeze with version 1 only after the measurements in open questions 7 and 17. The table gives the values 0.1.0 enforces. Where a draft value differs or is not enforced yet, the row says so.

| Item | Value | Basis |
| --- | --- | --- |
| Frame budget B | Mod 500,000 by default, capped at 500,000. Map 100,000 by default, up to 500,000 set by the mod. Each claimed seat adds `SeatBudget` (500,000 by default, capped at 500,000): B = Budget + seat count × SeatBudget. Any budget configured below 20,000 refuses the match. Each bot seat 500,000, fixed (section 6j). | Measure: calibrate host costs first. A 1-versus-7 match in the browser build is the worst case (open question 7). |
| Player-set budget | `[VERA] WasmBudget=` in `VERA.INI` overrides the mod's `Budget=` (with the same cap and floor). Single player uses it directly. Online, the host's value becomes a room setting, compared with the other room settings, and a mismatch prevents the match from starting. | The budget is simulation semantics and must be identical on every machine |
| Decision budget | B/2 per frame, at most 20,000 per call. `Defeat` separately B/4 per frame. | Measure |
| One-time budgets | `vera_init`, `on_rules` and `on_scenario_start` 5,000,000 each. The scenario-start INI records (section 6h) share the budget of `on_scenario_start`. `client_init` and `client_on_start` 5,000,000 each. At most 16,384 writes per `on_rules` layer (not enforced in 0.1.0). | Measure |
| Memory | Map 16 MiB, mod 32 MiB, plus 8 MiB per "mod AI" seat. Each bot 32 MiB | Measure: page digests ≤ 0.5 ms per frame at the limit |
| Module size (decompressed) | 8 MiB for every module, mod or map. The draft's 2 MiB per map module is not applied in 0.1.0. | Map transfer limit is 8 MiB |
| Load-time shape | 20,000 functions. 1 MiB body. 4,096 entries each in `vera.vars` and `vera.notify`. Not checked in 0.1.0: 1,024 locals per function, 256 distinct imports, 1,024 exports, 1,024 mutable globals, 65,536 table entries, 10,000 types, 10,000 of each segment kind and 4,096 entries in `vera.actions`. | Measure worst compile time |
| Call stack | 8,192 weighted slots: each call weighs 4 plus its parameters and declared locals, so at most 2,048 calls. No separate level limit. | A Chrome Web Worker held about 10,500 empty frames, Wasmtime's 512 KiB stack more than 2,048 |
| Delivery | At most 16 per call within the delivery area (the Rust SDK's area holds 8). 1,024 per frame. Backlog 16,384, queue 17,408. | Measure records per frame in battle |
| Search | Examine per call at most 16,384 items and no more than half the calling callback's budget pays for (at least one), returning a nonzero `next` if unfinished, also when nothing matched. Keys that hold no item, such as cells outside the map, are also charged and capped. `.first()` follows `next`. | Bounds the work of one host call. The budget still bounds the callback, so searches longer than B are paged across frames by the module. |
| Filter clauses | 16 per event and per query | 16 bytes each in the layout |
| Triggers | 256 per module, including 16 object poll events (an object-bound `Timer` counts as one). 16 events and 32 actions per trigger, 1,024 bytes per action text. Bindings are not capped in 0.1.0 (draft: 65,536). | Measure |
| Poll interval | ≥ 1 frame for every poll and `Timer`. The draft's floor of 15 frames for object-scope polls and `Timer` is not implemented in 0.1.0. | Measure |
| Chains | Depth 8. 256 chained firings per frame, one count for both sources. 4,096 pending per source. | Measure (open question 17) |
| Modifiers | 4,096 per origin. The cap of 64 layers per (origin, object, property) is not implemented in 0.1.0. | Measure memory |
| Variables | 262,144 non-default values per module (not enforced in 0.1.0) | Measure saves and hashing |
| Orders | 256 and 4,096 unit entries per frame, 1,024 entries per order | Measure the command step |
| Log | Every line goes to the log file. The chat list shows 8 lines per frame, 160 characters each. The draft's 64 lines per frame and 256 bytes per line are not applied. | Excess is not shown |
| Notifications | 256 bytes, 256 per frame | Measure in phase 2 |
| Messages | 96 bytes. 2 per player per source per frame and 16 in any 15 frames. | Measure in phase 2 |
| Client | Per render frame: the mod's `ui.wasm` 500,000 operations by default, capped at 500,000; a map's 100,000 by default, up to 500,000 set by the mod (`UIBudget`, `MapUIBudget`; below 20,000 refuses the match); 1,024 events. At most 32,768 events wait per source. 256 hotkeys per module, names up to 64 bytes. | Measure in phase 2 |
| Client module orders | 1 per unit per 15 frames. 4 house-level orders per 15 frames. An excess returns `Refused` and does not enter the command stream. | Section 6i |
| INI registration | 4,096 names per module. Names 1 to 63 bytes. | Section 6h |
| Result areas | `Fire` 768 bytes, `Launch` 416 bytes, `ProjectileFrame` 56 bytes, `MoveFrame` 16 bytes, `PathFound` 192 bytes (24 cells), `MissionStep` 24 bytes, others 0. An area is smaller when the module's delivery area holds less past the record. | From appendix layouts |
| Projectiles | Velocity, path speed and per-frame displacement at most 2,048 leptons per axis per frame; shot plans at most 16 entries, paths at most 16 points | From appendix layouts; to be measured |

## Process

1. **Draft.** Discuss this document publicly. Each revision increments the RFC version and updates the [revision history](#revision-history).
2. **Resolve open questions.** Answer the questions below with throwaway experiments and incorporate conclusions here.
3. **Acceptance.** Development starts after the maintainer marks a version accepted. Phases 1 and 2 were implemented as a preview while the text was still a draft. Version 0.1.0 aligns the text with that implementation, and acceptance remains open.
4. **Preview.** Release the API as `0.x`; breaking changes are allowed and logged. Previews are outside the released-version guarantee (section 12). Reimplement at least one real mission or game mode and invite external modders to try it.
5. **Stabilization.** Freeze functions in `vera:sim@1` and `vera:client@1`. Tables include only entries marked `v1` in the appendix. Each must be implemented, behave the same in every build and on every supported platform, be reported truthfully by `has_kind` and have a compatibility case. Otherwise mark it `later` for a minor version. Freeze `DamageIncoming` and `TargetArmor` only after the shield cases in section 6f pass. Add compatibility cases to CI.
6. **Growth.** Each batch of new table entries (event kinds, action kinds, properties) or new functions gets a small follow-up RFC and a new minor version. New data and features go into the tables first: a new read is a property, which `get`, `get_many`, `find` clauses and, for text, `name_of(String, id)` already serve; a new happening is an event kind; a new effect is an action kind. Change the imports, the exports, their signatures or a fixed layout only when no table entry can carry the feature. A table entry leaves every module built before it working, and a module that uses it can probe it with `has_kind` or `lookup` and still run, without it, on an older engine; a module that imports a new function does not load on an older engine at all.

Planned order after acceptance:

| Phase | Scope |
| --- | --- |
| 1 | `rules.wasm`: stock and new events and actions, filters, properties and modifiers, variables, search, AI actions and properties, type tag bindings, object bindings and trigger actions, the first three decidable events and the preview shield events (section 6f), INI registration (section 6h), house domain claims, `OrderRefused` and the read properties for driving a house (section 6i), map embedding, `asset` commands, TypeScript and Rust SDKs and templates |
| 2 | `ui.wasm`: UI tree with INI layout, node kinds and properties, client events, visibility filtering, messages and notifications |
| 3 | Reimplement a real mission with modules, test with external modders and freeze version 1 |
| Later | Additional decidable events individually, module trajectories (`Launch`, `ProjectileFrame`), peer calls, player UI modules |

Status at 0.1.0: phase 1 is in the engine, with the control points, the preview decisions of sections 6f and 9 and the Rust and TypeScript SDKs. The lobby does not yet offer "mod AI" seats or the "Allow automation" switch. Phase 2 is in the engine, except the lobby notice for `MapUI=no`. Phase 3 has not started. Items this text marks "not implemented in 0.1.0" remain open in their phase.

## Design scope

Use core Wasm modules and versioned function tables. Simulation modules can read full state. Clients read according to local visibility, and cross-client communication goes through the simulation. Ordinary events are batched. Synchronous decisions may write module memory and use decision RNG substreams. Retain data-driven triggers, Phobos trajectories and AttachEffect.

## Possible future directions

Outside version 1. Each item gets a follow-up RFC or a new minor version.

- Additional delivered events: `Built` (`other` builder), `Idle` (mission ended with no queued mission), `MoveFailed` and `Arrived` (`cell` destination), `Stunned` and `Unstunned` (`other` source), `Spotted` and `Lost` (`house` that gained or lost sight of the object), `AmmoChanged` (`value` old, `value2` new), `HouseDefeated`, `PlayerLeft` and `StorageFull` (`house`), `MotionEnded` (`value` reason).
- Module-defined custom missions executed per frame.
- Teach AI to use mechanics introduced by mods.
- Multiple tags on one object.
- A modifier for seeking targets among allies.
- In-match rules changes by type (section 8), module-written AI definitions (section 6d) and multilingual map text.
- UI-tree data binding (bind a node property to a public variable) and a client hook for rewriting orders.
- Module trajectories (`Launch`, `ProjectileFrame`), motion actions, peer calls and player-installed UI modules (see planned phases above).

## Open questions

Question numbers are unchanged so earlier discussion still resolves. **Decided**: the answer is in the main text. **To measure**: there is a provisional answer, which freezes with version 1 only after the listed experiment.

1. **Browser (decided in 0.1.0).** The browser build runs modules with the browser's own WebAssembly engine, on the same rewritten bytes as native builds (sections 3 and 4), and wasmi serves only standalone WASI tools. Measured in headless Chrome on 2026-11-24 with 200,000-operation calls after the rewrite: 0.025 ms of computation, 0.045 ms of calls and 0.22 ms of host calls (`get`) per call, against 0.9, 2.4 and 0.4 ms for wasmi 2, which missed the 2 ms bar on calls. The instance is a main-thread object, so a browser match with modules does not move frames to the simulation worker. A desktop client and a browser page played relay matches with two playtest mods for 5,091 frames without a desync. Still to measure: Firefox, Safari and the slowest supported device.
2. **TypeScript compiler (to measure).** The SDK pins AssemblyScript 0.28.20 (section 5a). Experiment: compile equivalents of `tutorial-bounty` and `decide-damage`, the latter allocating each frame, pass load checks and run 9,000 frames with a save and load midway. Equal full hashes, bounded memory and no budget overrun settle it. The example modules passed build, load and host-call checks. In the save/load experiment the module digests matched at each 500-frame checkpoint, but the final whole-match saves differed. A Rust-built control module showed the same discrepancy. Whole-match acceptance remains open. If only garbage collection overruns, switch to the `minimal` runtime. Failing that, measure WARPO, and failing that ship only the Rust SDK in version 1.
3. **Metering (to measure).** The rules are decided (sections 3, 4 and 15): shared instrumentation, per-operation NaN canonicalization and word-based page digests. Experiment: measure basic-block metering, stack metering and NaN canonicalization separately on native and browser builds, and a candidate digest (e.g. XXH32) on wasm32 over 53 pages and for one full hash. Results adjust only budgets and limits. 0.1.0 uses XXH32 per 64 KiB page for the digests (section 15.1).
4. **INI format (decided).** Mods use named sections and `Wasm.Tags` (the engine's name for the key drafts called `Vera.Tags`). Maps use stock trigger encoding and action 1036 (section 6a; not implemented in 0.1.0).
5. **Event and action numbers (decided, changed in 0.1.0).** Each table numbers new VERA kinds from 1000 upward (section 7 and appendix), as the engine does. The drafts' 100000 + n is 1000 + n. Property IDs are positions in the property table (appendix 7).
6. **FinalAlert2 (to measure).** The sources of FA2 v2.0, FA2sp, FA2sp-HDM and World-Altering Editor all keep unknown nonempty sections. Experiment: save maps embedding small, 512 KiB and 3 MiB modules twice each with stock FA2 1.02 and compare extracted modules and save times. Identical content settles it. If truncated, shorten lines or lower the map limit. If sections are deleted, require embedding after editing.
7. **Limits (to measure).** Section 15.4 gives preview values. On the experimental 0.0.15 implementation, native on an Apple M4 with 20,000 units, searching all objects until 200,000 operations ran out was measured at 2.34 ms with one clause and 10.05 ms with eight. Scaling shorter measurements to 200,000 operations gives about 12 µs for pure computation (measured at 168,071 operations) and 160 µs for property reads (measured at 139,815). Until host costs are calibrated by work, 200,000 operations does not mean 2 ms. Byte-wise page digests of 32 MiB take about 2.25 ms per frame and 16 type-bound object polls about 4.7 ms per frame, uncharged (15.1 items 7 and 10). Experiment: name the slowest supported machine, calibrate each class of host call until unit prices agree within 2× and spending B has a p95 of at most 2 ms, then verify the worst frame, bursts of records, worst compile time and all example modules at 20,000 units and 30 houses.
8. **Frame phases (decided).** The module phase is at the end of the Triggers step (section 5). A module trajectory replaces the "compute candidate position" step (section 9).
9. **Save size (decided).** Concatenate nonzero pages, compress with DEFLATE level 1 and do not save rules text again (section 15.1; 0.1.0 still saves the rules text). A typical module is well below 1 MiB. The worst case is bounded only by the memory limit, so 1 MiB is not promised.
10. **First decidable events (decided).** `TakeDamage`, `ProductionQueued` and `Defeat` (section 6f).
11. **Allowlist (decided).** Empty in version 1: no in-match rules changes by type (section 8).
12. **Version 1 inventory (decided).** See appendix section 9 and the tier columns, with the freeze threshold in Process step 5.
13. **Modifier stacking (decided).** See section 6c. Phobos AttachEffect keeps its instances and timers and is not mapped to modifiers.
14. **UI layout and node kinds (decided).** Mods use `veraui.ini`, maps `[VeraUI]` sections (section 10 and appendix 7.10).
15. **Map text (decided).** Use CSF in files distributed with the map, one language per map, with no new format (section 10).
16. **Campaigns (decided).** Each mission starts fresh and only globals in the stock carry-over record persist (section 6e).
17. **Chain bounds (to measure).** Defer past the limits, count per source, with values in section 15.4. 0.1.0 uses depth 8, 256 chained firings per frame shared by both sources and 4,096 pending per source. Experiment: measure native stack high-water marks at depth 8 on each platform (Windows debug first), which must be at most half the available stack. 1,024 chained firings must take at most 2 ms and a frame of 5,120 firings at most 15 ms, otherwise lower the limits.
18. **House control (decided, changed in 0.0.21).** Version 1 claims by domain (section 6i). The 0.0.20 answer "not in version 1" is withdrawn.
19. **Argument text in map triggers (decided).** In version 1 map action 1036 takes no arguments: FA2's `[Actions]` is comma-separated and cannot hold argument text (section 6h).
20. **Raising module events in decisions (decided).** Not supported in version 1: decision handlers cannot execute actions. For example, when a shield breaks in a `TakeDamage` decision, the event can be raised only in the next module phase (section 6h).
21. **Player-set budget (decided).** `[VERA] WasmBudget=` in `VERA.INI`. Online, the host's value becomes a room setting (section 15.4).
22. **Map default budget (decided).** 100,000, up to 500,000 set by the mod (section 15.4).
23. **Controller module memory (decided).** 8 MiB more per "mod AI" seat (sections 15.2 and 15.4).
24. **`SimEvent` kinds (decided).** A fixed set of 6, extended by table entries. Kinds chosen by client modules need a new function and are left for later (section 10).
25. **`Abilities` domain boundary (decided).** See the table in section 6i: ability missions the house AI gives belong to it, and units' automatic behavior under their own rules belongs to no domain.

## Revision history

- **0.6.14** (2026-12-22): Hits, projectiles, weapons, targets and turrets (preview). The events `HitByWarhead`, `HitTarget` and `ProjectileIncoming` are raised, and `TargetChanged` has its decision form ([appendix 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events)). The actions `CreateProjectile`, `DetonateProjectile` and `RemoveProjectile` ([5.3](0001-wasm-extension-modules-api.md#53-atomic-actions)) run, `find` has the scope `Projectiles` (9), and a projectile's `Target` can be written. The modifiers `PrimaryWeapon`, `SecondaryWeapon`, `DisableTargeting`, `Selectable`, `IgnoreOrders` and `Targetable` take effect, joined by `TurretIdleFacing` (248) and `TurretTurnLimit` (249) ([7.2](0001-wasm-extension-modules-api.md#72-modifiable-properties)); `TurretFacing` can be written; orders are refused with `IgnoresOrders`. No new import, export or fixed layout. The save layout gains the new modifier kinds; older saves load.
- **0.6.13** (2026-12-22): Stock actions that take a waypoint, such as `LightningStrike` (90), `NukeStrike` (95) and `ReinforceAt` (80), accept a plain cell or an object as [appendix 5.2](0001-wasm-extension-modules-api.md#52-stock-actions-0145) promised; they answered `Unsupported`. No import, ID or layout changes.
- **0.6.12** (2026-12-22): `DetonateWeapon` (1025) is a full detonation of the weapon: as when a fired round lands, it leaves the weapon's radiation and throws its projectile's shrapnel besides the area damage, and a warhead with its own effect, such as `MindControl`, acts on an object target instead. **Behavior change:** a module that relied on the area damage alone should use `DetonateWarhead` (1026). Older replays containing this action may play differently. Stock action 42 keeps the original trigger's area damage. Save, replay and state hash layouts are unchanged.
- **0.6.11** (2026-12-22): `Convert` (1034) and every other type conversion follow Phobos `FootExt::UpdateTypeData` when Phobos is on. The spawn pool and the slaves take the new type's kind and number: added slots fill after the new type's regeneration time, excess ones leave, and another kind replaces the pool. A resized pool keeps its regeneration and reload rates; a new type without `Spawns=` keeps the docked spawns and loses the launched ones, as in Phobos. The old type's own Phobos AttachEffects leave, subject to `AllowTransfer` and `AllowTransfer.Convert`, and the new type's attach. With Phobos off nothing changes. Save, replay and state hash layouts are unchanged.
- **0.6.10** (2026-12-20): Bot seat reads (section 6j, "Reading the seats"; [appendix 7.5](0001-wasm-extension-modules-api.md#75-houses)). New house properties `BotStatus` (243: 0 no bot, 1 waiting for its first frame, 2 playing, 3 stopped), `BotSeat` (244: the seat's `raw_slot_index`, −1 for no bot), `BotFile` (245, string: the launch's file name), `BotDigest` (246, string: the SHA-256 of the bot's bytes, 64 lowercase hex digits) and `BotFrameOps` (247: operations its last completed `on_frame` used), read by every simulation module through `get`, `get_many`, `find` clauses and `name_of(String, id)`. A bot reads its own seat during its own call. `Difficulty` (133) now also reads on a house reference: the difficulty the house plays with, 0 easy, 1 normal, 2 hard (a computer seat's level after any `CompEasyBonus=` step; a campaign player's chosen difficulty); client modules read it for every house, while the `Bot*` properties are `sim`. The state hash covers each bot’s file name, code and last completed frame cost. No new import, export or fixed layout; process step 6 now prefers table entries to new functions and layouts. No save or replay layout changes.
- **0.6.9** (2026-12-20) — While a bot holds `Forces`, its units retain orders to attack their own or allied targets (section 6j). Releasing `Forces` restores the usual computer targeting rules. The change leaves ordinary AI and map or mod claims alone. Save, replay and state hash layouts are unchanged.
- **0.6.8** (2026-12-19) — A module may order a computer-controlled Construction Yard to redeploy when a module holds the house's `Production` domain (sections 6i and 6j, [appendix 8.3](0001-wasm-extension-modules-api.md#83-enums)). The yard must be on the map. The match must allow MCV redeployment, and the usual mind-control restrictions apply. An accepted order completes even if the module releases control. Ordinary AI orders are unchanged. Older replays containing this order may play differently. Save and state hash layouts are unchanged.
- **0.6.7** (2026-12-14): "Allow automation" UI surfaces and player-installed co-pilot client module slot (sections 6i and 10). Exposes `[VERA] AutomationAllowed=` (default off) in Options → Gameplay / Extensions, Skirmish Game Options (visible by default and configurable via Play Profiles), and Multiplayer Room Game Options (`ALLOW_AUTOMATION`, falling back cleanly on older lobbies via `VERA:AllowAutomationNotTaken`, while Campaign and unhosted `-SPAWN` network launches keep it off). Adds client source `Source::Player = 2` (`Limits::PLAYER` = 32 MiB, fixed `CLIENT_FRAME_BUDGET` = 500,000 ops/frame) loaded from `<settings_dir>/Copilots/<file>.wasm` via `[VERA] Copilot=` (Options → Extensions, local preference outside the rules digest), independent of `[VeraWasm] MapUI=no`, with isolated storage under `wasm-storage/copilots/<sanitized-stem>-<hash>/store.bin`. Mod and map modules keep their full half of the non-host GUI node cap when no co-pilot is loaded; when a co-pilot is loaded, it receives a bounded slice (`share / 6`) and mod/map split the remainder equally, while co-pilot status templates are capped at 8 templates and 4 new variable bindings. Player co-pilots draw only in `Layer::Overlay`, write/remove only their own nodes (and mod/map modules cannot mutate player nodes), cannot restyle objects with `Decoration` `Tint`/`HideAnchor`, cannot hide native status bars, cannot call `client_send_message` (`Refused`), and resolve only `mod.`/`map.`-qualified module variables. No save, replay, or wire layout changes (`HostRules::automation_allowed` was already wired in 0.1.0).
- **0.6.6** (2026-12-14): Client rules introspection import `client_rules_get` (client import 23) (section 10, [appendix 2.1](0001-wasm-extension-modules-api.md#21-imports)). Lets `ui.wasm` modules read raw INI values from the match's merged rules (preferring `Simulation::ext_modules().rules_ini()` when simulation modules are installed and falling back to `NativeRulesProcessOwner::saved_scenario_rules().ini()` so it works with or without simulation modules and after save restores). Uses the same 7-argument signature, `len_out` probing and 50-operation base cost plus per-byte input/output metering as `rules_get`, validates `out..out+cap` up front, writes `-1` to `len_out` (and nothing to `out`) on every non-`Ok` status (`NotFound`, `Refused`, `Unsupported`), and answers `Unsupported` in `client_init` or when no merged rules INI is present. To preserve the RFC 10 anti-maphack and sim-only boundary without per-call scans, `UiModules::install` precomputes an O(1) dynamic section gate (`ClientRulesGate`) and refuses placed map entity/geometry/pack sections (`Units`, `Infantry`, `Structures`, `Aircraft`, `Terrain`, `Smudge`, `VeraDerelicts`, `IsoMapPack5`, `OverlayPack`, `OverlayDataPack`, `Preview`, `PreviewPack`, `Tubes`), sim-only script/trigger/team/AI/house/waypoint sections (`Triggers`, `Events`, `Actions`, `Tags`, `CellTags`, `TeamTypes`, `TaskForces`, `ScriptTypes`, `AITriggerTypes`, `AITriggerTypesEnable`, `VariableNames`, `Houses`, `Waypoints`, plus dynamic team/taskforce/script/pure-house sections matched at both native-truncated and full lengths), embedded map packs (`Digest`, `VeraWasmRulesPack`, `VeraWasmUIPack`), and scenario-house keys (`IQ`, `Edge`, `Allies`, `Country`, `Credits`, `PlayerControl`, `TechLevel`, `PercentBuilt`, `NodeCount`, `RatioTeam*`, `RatioAITriggerTeam`, `Degrades`, numeric base nodes) on shared Country/House sections. No save, replay, or wire layout changes.
- **0.6.5** (2026-12-14): Engine-side micro routines `AttachRoutine` (1043) and `DetachRoutine` (1044, code only) with `RoutineKind` (enum 29: `Retreat`, `Kite`, `SpyApproach`, `AirSplit`) (section 6i, section 6j, [appendix 5.3](0001-wasm-extension-modules-api.md#53-atomic-actions), [8.3](0001-wasm-extension-modules-api.md#83-enums)). Stored in `ActionHeld::routines`, saved in player snapshots, and included in the simulation state hash and multiplayer checksum (zero overhead and strictly unchanged hashes/checksums when empty, even with other held state present). Each origin (`Mod`, `Map`, or each `Bot(seat)`) has its own 512-routine quota and ownership isolation (a module cannot overwrite or detach another origin's routine). Due routines step once per frame during the module phase (with exact `hold_frames` cadence and up to 4-frame deterministic initial stagger) using reusable spatial threat-grid scratch buffers, seat sight/cloak/disguise filtering (`DetectDisguise=` respected), native weapon-selection/AA/AG/`MinimumRange`/`Range=-2` checks, passable retreat steps, neutral `Capturable=` support on `SpyApproach`, active armed-threat evasion, multi-aircraft `AirSplit` target spreading with ammo/docking awareness, and duplicate-order deduplication. Emitted orders raise `Commanded` with `CommandIssuer` 2 (`SimModule`) and routines detach automatically on completion/fallback, owner change, defeat, switch to human/player control, death/limbo, stall/avoid caps, 4 consecutive refusals, or module retirement. Player saves migrate cleanly from prior layouts with an empty routine map.
- **0.6.4** (2026-12-14): Client order reliability, `Commanded` issuer tagging and live `ControlGroup` reads (section 6i, [appendix 4.3](0001-wasm-extension-modules-api.md#43-new-delivered-events), [8.3](0001-wasm-extension-modules-api.md#83-enums)). `Commanded` (1016) now sets `EventRecord.id` to `CommandIssuer` (enum 28: 0 `Player`, 1 `ClientModule`, 2 `SimModule`). The simulation writes 0 for player-stream commands and 2 for simulation/bot house orders and the VERA AI commander; the local client tracks its own in-flight `client_send_order` unit commands (with radius-bounded formation-spread matching and consumption on `OrderRefused`, skipping `DeployMcv`/`UnloadPassengers`/`ToggleInfantryDeploy` whose `Unload` wire form raises no `Commanded`) and best-effort tags matching `Commanded` `SimEvent`s with 1 locally, with no wire or save changes. A `client_send_order` command that fails to enter the local command stream now queues a local `OrderRefused` `SimEvent` to its sending module (`RateLimited` when local command slots are short for the command, `Other` otherwise) instead of dropping silently. Live `ui.wasm` render frames now pass the simulation's projected control groups for the viewer's own objects into `LocalFacts`, so `ControlGroup` returns the player's assigned digit `0..9` (or −1 for unassigned, foreign objects and spectators). No save or replay layout changes; replays recorded on 0.6.3 or earlier with a simulation module bound to `Commanded` observe the new `id` values (0 or 2 instead of −1).
- **0.6.3** (2026-12-14): Budget introspection imports `budget_left` (simulation import 25) and `client_budget_left` (client import 22) ([appendix 1.1](0001-wasm-extension-modules-api.md#11-imports), [2.1](0001-wasm-extension-modules-api.md#21-imports)). Both return the operations remaining in the running call (clamped to `i32::MAX`) after charging their own 50-operation call cost (`HOST_CALL_COST`), reading the load-time rewrite's operation meter so every runtime reports the same count. Available in every export, including `vera_init`, `on_rules`, `on_decide`, `client_init` and `client_on_start`. In `client_on_events`, `client_budget_left` reports the remaining shared render-frame budget, so event handlers that throttle work must still leave headroom for `client_on_render`. No save or replay layout changes.
- **0.6.2** (2026-12-14): Planning Mode for house orders (section 6g). The commands `PlanWaypoint` (28), `PlanConnect` (29) and `PlanCommit` (30) let a simulation module give a computer house's units waypoint paths, looping ones included, as the player's Planning Mode does ([appendix 8.3](0001-wasm-extension-modules-api.md#83-enums)). The engine's planner executes them as the player's input, so paths sync, hash and run as the player's do. A player's own Planning Mode clicks now also raise `Commanded` and `CommandAllowed` with 28 and 29.
- **0.6.1** (2026-12-14): A bot's house plays by the player's economy and combat rules (section 6j, "The seat's economy"): no `MultiplayerAICM=` opening grant, no `AIVirtualPurifiers=`, the player's `RefundPercent=` on a sale, no `CompEasyBonus=` step, the player's `[Normal]` combat row, and player capture-keep, disguise, build-limit, crate and repair rules independent of launch difficulty. Until now a bot seat's house kept the computer's bonuses for its seat's difficulty, which this section did not mention: on the lobby's Normal seat it was paid 50% more for its ore and gems and sold at full price, and on a seat a launcher made Brutal it also started with five times the money. A bot that wants a bonus now gives it to its house itself. `Prop::Money` reads `available_money()` (cash plus stored ore on Ares storage maps). Saves and replays recorded earlier keep their rules.
- **0.6.0** (2026-12-14): Bridge state for modules (section 6i, "Reads"). New object property `OnBridge` (241): the object stands on a high bridge's deck. New cell property `BridgeDeck` (242): 1 for a high bridge's standing deck, 2 for a standing low bridge, 0 otherwise. Stock event 31 (`BridgeDestroyed`) now reaches module triggers bound to a cell: a collapse raises it on each bound cell of the span it walks, fallen or not, as it raises the map's CellTags there, with the cell in `cell`. A map script, a mission module or a bot can now tell whether a crossing stands and whether a unit is on it, to judge routes and plan a repair or a demolition. No save or replay layout changes.
- **0.5.6** (2026-12-14): A `Forces` claim (section 6i) also yields the base defense response and the computer arms that send a house's units hunting: after berserk, after leaving a destroyed building or vehicle, and after a driver takes a vehicle (Ares). The response sent up to six units of a bot or another module that drives a computer house to Rescue or Area Guard, also units on the module's orders, and the arms sent units hunting where a player's guard, move or wait for orders. These units now act as a player's do. Houses without the claim are unchanged.
- **0.5.5** (2026-12-13): A `Forces` claim (section 6i) also yields the computer arm of the capture mission that sends a capturer or demolitions unit with no target hunting. A `CaptureBuilding` or `PlantC4` order heads for its building with no target, so that arm turned such an order from a bot or another module that drives a computer house into Hunt before the unit set off. The order now plays out as the player's does. Houses without the claim are unchanged.
- **0.5.4** (2026-12-14): `random` reaches every value of `[lo, hi]` whatever the span ([appendix 1.1](0001-wasm-extension-modules-api.md#11-imports)). It was the native ranged draw, which returns `lo + 0x80000000` without drawing for a span of `0x7FFFFFFF` or more (natively the span `0x7FFFFFFF` returns that value too, and a wider span never ends): `random(0, 2147483647)` always wrote −2147483648, outside the interval, and `random(−2147483648, 2147483647)` always 0. Those spans now rejection-sample the module stream themselves. Narrower spans draw the same values from the same draws as before. A replay whose module drew such a span plays differently.
- **0.5.3** (2026-12-13): Native AI takes over the house of a bot that stops (sections 3 and 6j). The stopped bot's claims are released as any stopped module's are, and the house stays its seat, so no other module claims it. What the bot left in the house's production queues is cancelled and refunded, so a VERA AI commander, which delivers only what it ordered, is not held behind it. In a match between bots, a seat whose bot traps or runs past its budget is played to the end by native AI instead of standing idle. Sections 3 and 6i now say native AI resumes at once after a module stops, not from the next frame: the module phase runs before the house and object AI.
- **0.5.2** (2026-12-13): A bot may help its own house (section 6j): `action` `AddMoney` on its own house, and `set` of `IgnorePrerequisites` and `InstantProduction` on it. Every other action and every write to another house still refuse.
- **0.5.1** (2026-12-11): Trigger and modifier handles leave the objects' creation counter: each is bit 45 over (frame << 16) \| n ([appendix, References](0001-wasm-extension-modules-api.md#references)). A handle drawn from the counter renumbered every object made after it, and serials steer play (an object's random draws in its turn come from a stream its serial keys), so a module that only watched played a different match: a bot whose `Killed` trigger did nothing on its records ended its matches otherwise than without the trigger. Making a trigger or modifier no longer renumbers later objects, and a trigger whose actions are all `Module` deliveries no longer counts toward, or waits at, the chain caps (section 5, "Chains"), so a trigger that only delivers records leaves the match as it plays without it. Saves keep the handles they hold. The count of a frame's handles is not saved: after a load, a handle drawn in the save's frame and already gone can be drawn again.
- **0.5.0** (2026-12-09): Bot seats (section 6j). Players can seat a bot module on any computer seat. It is a simulation module of its own, with its own slot, random stream, 500,000-operation budget and 32 MiB of memory. It holds all four `ControlDomains` bits of its seat and may only read, order its own house and claim its own house's domains. A bot that stops keeps its claims, so its house stands idle. New global property `SeatHouse` (240). Launches, saves and replays carry each bot seat's file name and SHA-256, and a missing or different file refuses the match. Skirmish offers bots in the `Bots` folder, and `spawn.ini` seats them with `[HouseBots]`.
- **0.4.3** (2026-12-06): New object property `OnMap` (239): the object stands on the map, alive and not in limbo. `find` over objects also lists objects in their factory, in a transport or in a garrison; an `OnMap=1` clause leaves them out.
- **0.4.2** (2026-12-06): Waypoints as places. A `find` area may centre on a waypoint reference, as functions taking cells already did (a waypoint the map does not set answers `NotFound`). New cell property `Cell` (the shared ID of the object property): a cell's own reference, so reading it on a waypoint reference gives the waypoint's cell, such as a multiplayer start. The cell property `Waypoint` reads an index of the waypoint table instead of trying every waypoint slot, so a search over the map with a `Waypoint` clause costs what its candidates are charged.
- **0.4.1** (2026-12-06): Seat sight (section 6i). A house in which a module claims a domain keeps a sight map as a player does, to the end of the match, so `Visible` and `Revealed` answer for it what that player would see. Before, no map followed a computer house's sight: `Revealed` and `Visible` did not tell what it saw (a computer house's `Revealed` read 0 around its own base).
- **0.4.0** (2026-12-05): Picture files on client nodes. An `Art` naming a `.png` or `.webp` (a module node's, a map part's, a decoration's, a marker's or a status template's) shows that PNG, APNG or WebP as the file shows it: found as interface art is (the mod's files first, then the game's, a `.png` that is not there looked for as `.webp`; never bytes from the module), its straight RGBA with no palette, light or house colour, partly covered pixels blended on the stored colour bytes as an image editor's layer is, whole UI scales exact and the steps between area-weighted. Button pictures may have `NAME.hover.png`, `NAME.pressed.png` and `NAME.disabled.png` looks. Animations play by their own frame times; new node properties `ArtFrame` (235), `ArtFrames` (236), `ArtSpeed` (237) and `ArtLoop` (238) and client event `ArtEnded` (9) control them.
- **0.3.1** (2026-12-03): Client module budgets. The mod's `ui.wasm` gets 500,000 operations per render frame by default and at most; a map's keeps 100,000. The mod's `rulesmd.ini` sets them with `[VeraWasm] UIBudget=` and `MapUIBudget=`, read like `Budget=` and `MapBudget=` (below 20,000 refuses the match).
- **0.3.0** (2026-11-30): House production control. A house takes modifiers: `BuildTimeMultiplier` (231) scales its build times. New house properties `IgnorePrerequisites` (232), which lifts the tech level, country and prerequisite gates for that house, and `InstantProduction` (233), a mask of factory kinds whose builds finish at once. `ProductionAllowed` answers 2 to grant one type past those gates. New viewpoint property `ProductionQueued` (234) on TechnoTypes. `rules_set` writes `[General] BuildSpeed=` and `BuildTimeMultiplier=` during a match. A client module may send one order per input event without `AutomationAllowed`. New local action `BeginPlacement` (9) and client event `PlacementEnded` (8). The developer trainer's Instant Build and Tech All use the same completion and CanBuild paths; that shared code is in every build, while the trainer itself stays a `debug-tools` tool. Example `wasm-sdk/examples/rust/house-control`.
- **0.2.0** (2026-11-27): Battlefield visuals. Modifiable properties `TintColor` (override of `0xRRGGBB`) and `TintIntensity` (additions) become preview and tint objects for every viewer beside the Phobos tints. `AttachAnim` takes its frame count (negative: until the new action `DetachAnim`, 1046). A `DoorOpen` write holds a war factory's or gate's drawn door open or shut; the door itself runs on. New object property `ImageOverride` (230, preview) draws one object as another TechnoType of its category, buildings excepted. Client node kinds `Decoration` (8) and `MapMarker` (9) become preview; a marker takes `Items` (its line's cells), `Width` (a ground circle) and `Hold` (battlefield, radar or both); `Palette` and `Anim` stay `later`. New client import `client_status` (21) and the `[VeraStatus]` sections of `veraui.ini` and maps register status templates over the battlefield ([status templates](../wasm-modules/status-templates.md)), whose `HideNative=` may hide the original's health strip, pips, marks and group numbers for mods and `MapUI=full` maps.
- **0.1.0** (2026-11-26): Aligned the text with the engine now that phase 1, the control points and phase 2 are merged: where they differed, the text now follows the code, and design not yet built is kept and marked "not implemented in 0.1.0". New event and action kinds are numbered from 1000 (the drafts' 100000 + n is 1000 + n, map action `Module` is 1036), the type binding key is `Wasm.Tags`, the appendix lists property IDs, client event, action and node kind numbers and the real reference encodings of houses and superweapons, and section 15.4 gives the limits the engine enforces (among them 256 triggers per module, 1,024 records per frame, 256 chained firings per frame, 8,192 weighted stack slots, 8 MiB per module). Marked as not implemented: `[VeraVars]`, map action 1036, the bulk-memory restriction, `TargetArmor`, several load-time shape limits, the modifier layer cap, refusing a module map without `VeraMinVersion`, the `asset` commands for `ui.wasm`, and the lobby's `Api=` check and 6i options. Open questions 1 (the browser's own WebAssembly engine) and 5 (numbering) are settled. The Rust example uses the real SDK, and the TypeScript SDK is noted as in progress.
- **0.0.22** (2026-11-25): Added unit control-point events (appendix 4.3, 4.5): the decision-only `FireAllowed`, `Retaliate`, `DestinationSet`, `CrushAllowed`, `HarvestCell` and `DeployAllowed` (preview) and the delivered `Deployed`, `Promoted`, `ExperienceGained`, `Cloaked` and `Decloaked` (v1) and `MissionChanged` (later), numbered from 100044. `TargetChanged`, `Detonated`, `Crushed`, `SpiedBy` and `ThievedBy` become v1. `Birth` covers deploys, survivors and crew, the garrison passenger events cover leaving, and `FatalDamage` covers deaths without a damage commit. `SpeedMultiplier` also scales flying, jumpjet and rocket movement.
- **0.0.25** (2026-11-25): Client node looks (appendix 7.10): a module node's or map part's picture button draws its `Label` over the picture, and the picture dims while disabled, brightens under the pointer and darkens while held; new text property `Backdrop` (property 229): 0 draws a text over the battlefield without its black underlay.
- **0.0.24** (2026-11-25): Client module rules completed from the phase 2 implementation (section 10): a module may write `Name` once on a node it created (unique within its source; the map module and the map's `[VeraUI]` parts form one group), so `client_node_find` finds module nodes; `client_init` and `client_on_start` each have a one-time budget; messages sent by spectators are dropped; a `ui.wasm` that fails to load locally only disables that module and does not stop the match; a match with only `ui.wasm` still forwards `SimEvent`; after loading a save, client modules start again (they are never saved) and keep their local storage; `Art` names load on first use.
- **0.0.23** (2026-11-25): Shot plans and projectile trajectories are settled to what the engine can do (section 9): the decision forms of `Fire` and `FatalDamage`, `Launch` and `ProjectileFrame` become preview. The text now says that a module path replaces the homing and Vertical arms together with their detonation tests, that the ordinary tail runs for every module path, how fixed point converts and the 2,048 per-axis cap, how paths are computed, which shots a plan is not asked for and which effects still act on the native target. `FatalDamage`'s result becomes a death plan (appendix 4.3), dropping the wreck the engine does not have. Added the preview unit-level decisions `IdleMission`, `HarvestCell` and `MissionStep` (the outcome of the Guard, Area Guard, Hunt and Attack mission bodies, a `MissionStepResult` in the result area). House domain claims now cover the computer mission arms that had no gate (section 6i). Projectile properties (appendix 7.4) become preview. The current-tense mentions of Phobos `Trajectory=` and the frame fuse are removed. Added movement control (appendix 4.5, 5.3, preview): the decision-only `MoveFrame` (a ground mover's per-frame step, result `MoveStep`) and `PathFound` (an adopted route, result `PathCell`s), `Push` as a ground forced motion (preview, `value2` frames) and the new action `SetFacing` (100045). Added the modifiable property `ROTMultiplier` (appendix 7.2, preview), the body turn rate, and the decision-only `ApproachPoint` (appendix 4.5, preview, 100065): the cell an object approaching its target moves to.
- **0.0.21** (2026-11-24): Modules register INI keys, registries and module events with `ini_register` at initialization, and at scenario start the engine passes the registered names appearing in the rules to their handlers. Added `ModuleEvent`, `RaiseEvent` and module actions with arguments (section 6h). Modules can claim a computer house by domain and client modules can play for the local player. Added `OrderRefused`, `SimEvent` and the read properties for driving a house, reversing 0.0.20's "no house takeover in version 1" (section 6i, open question 18). The mod default budget becomes 500,000, with seat budgets and a player-set budget added. `EventRecord` grows to 120 bytes.

- **0.0.20** (2026-11-23): Stated where gameplay effects are listed that missions (`Mission` writes, `SetMission`) reach any house's units, a player's included; only `order` is limited to computer houses. The text read as if modules could not command a player's units.
- **0.0.19** (2026-11-23): The first event batch of a frame always starts. `ProductionAllowed` draws from B, so a module that refuses production every frame could otherwise receive no events at all until its backlog stopped it. The worst-frame bound gains one decision call's limit.
- **0.0.18** (2026-11-22): Sized a search page by the caller's budget as well. With two clauses a page of 16,384 items cost more than a whole callback's budget, so the paging 0.0.17 describes could never start. Keys without an item are charged and capped.
- **0.0.17** (2026-11-22): Corrected open question 7: the 4.6 ms search figure in 0.0.16 was extrapolated from 42,442 operations and presented as a measurement. Direct measurement gives 2.34 ms with one clause and 10.05 ms with eight, and the computation and property-read figures are now labelled as extrapolations. Made search pagination consistent with the per-call scan limit: `next` is nonzero whenever a scan is unfinished, `.first()` follows it and a scan never outruns the caller's budget.
- **0.0.16** (2026-11-22): Answered the 18 open questions (12 decided, 6 to measure with provisional answers). From external review: one request per decision call and complete substream keys; bulk memory reduced to `memory.copy` and `memory.fill` with exported memory; rotating hash separated from an on-demand full hash; `TakeDamage` stated as settled damage, with preview `DamageIncoming` and `TargetArmor`. From performance measurements: a used-up budget defers or skips instead of disabling a healthy module, host costs are charged in advance in proportion to work, and engine work for modules is bounded. Numbers now start at 100000, `Wasm.Tags` becomes `Vera.Tags`, files distributed with a map have only map permissions and random stream seeds separate their domains.
- **0.0.15** (2026-11-21): Host imports return a status and write values through out pointers, because stable Rust and AssemblyScript cannot import multi-value functions; frame returns its value directly.
- **0.0.14** (2026-11-19): Added `order` (section 6g), which lets simulation modules command computer houses through the shared command table, and the `Scatter`, `TogglePrimaryFactory` and `Enter` commands. Added open question 18 on house control.
- **0.0.13** (2026-11-18): Aligned triggers, query return values, default event fields and client visibility. Corrected binding examples and load-time validation order.
- **0.0.12** (2026-11-18): Streamlined appendix table columns and consolidated shared rules and exceptions.
- **0.0.11** (2026-11-18): Consolidated repeated examples and interface descriptions. Centralized signatures, layouts, numbers and version tiers in the appendix.
- **0.0.10** (2026-11-18): Added explicit pagination and house lookup by country. Returned values and status in the same host call, generated variable accessors from declarations, unified client cell jumps as a camera action and named modifier methods by operation.
- **0.0.9** (2026-11-18): Consolidated equivalent property writes and uniform property polling. The SDK exposes named fields per event and distinguishes immediate actions, queued callbacks and synchronous decisions in the trigger builder.
- **0.0.8** (2026-11-18): Completed the language requirements for writing mod modules and listed nine host language bindings for embedding Wasmtime in tools.
- **0.0.7** (2026-11-17): Reduced the API to five concepts (objects and properties, variables, events, actions, UI nodes) and frozen functions (23 simulation imports, 7 exports; 21 client imports, 4 exports). Events, actions and properties became append-only tables. Constraints became filter clauses, marks became scoped variables with visibility, persistent effects became property modifiers, queries became `get`, `get_many` and `find`, and override points became synchronous decidable events through `on_decide`. AI functions became actions and properties. Triggers became the sole subscription mechanism and gained object bindings. Clients use nodes, client events and `client_*` functions. Client messages reach only the same-origin simulation module. SDK wrappers are generated from tables. Dropped real-time delivery, separate constraints and a function-per-operation interface.
- **0.0.6** (2026-11-16): Added performance rules (section 15), module actions batched per module per frame, stock and atomic actions at trigger firing, creation serials as handles and sort keys, safe points, batch sections, non-reentrancy and chain limits. Defined atomic action targets and failures, error statuses, notification IDs, client queries limited to player-visible UI state, and core module ABI described in WIT. Reorganized text, moved implementation notes and proposal history out of the RFC, made the appendix reference-only, and removed the English edition pending finalization.
- **0.0.5** (2026-11-16): Resolved appendix proposals on override chaining, numeric marks and house marks, query order, damage versus health, probes, additional candidate events, error model, named notifications and fixed-point format. Declined arbitrary house-perspective queries and direct client-to-client communication.
- **0.0.4** (2026-11-16): Added API catalog appendix.
- **0.0.3** (2026-11-16): Added ordering, state retained after disabling a module, dedicated module RNG, saves, replays and reconnect, client orders and storage, queries, AI teams, spawning projectiles and `Override.Fire`.
- **0.0.2** (2026-11-16): Added constraints and polled events, atomic actions, persistent effects and marks, API granularity principles and a UI tree with INI layouts.
- **0.0.1** (2026-11-16): Initial draft.
