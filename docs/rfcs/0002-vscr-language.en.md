---
layout: default
title: "VSCR — VERA Script Language Design Draft (RFC 0002 draft, not yet submitted)"
lang: en
---

# VSCR — VERA Script Language Design Draft (RFC 0002 draft, not yet submitted) <a id="vscr-vera-script-语言设计草案rfc-0002-草案尚未提交"></a>

**English** · [简体中文](0002-vscr-language.md) · [Deutsch](../de/rfcs/0002-vscr-language.md)

*Machine first translation; terms, code and paths are kept as-is. The Chinese source is authoritative where wording differs.*


Status: Draft (not submitted, not pushed, not yet an RFC). Scope: A mod script language that is plain text, zero-compiled, interpreted and executed by the engine, and shares the same set of host semantics as the wasm module.

## 1. Positioning <a id="1-定位"></a>

VSCR is for mods that "change some rules and react to events": the author writes a `.vscr` text file and puts it into the mod or map. It is parsed and statically checked when the game is loaded. When the event arrives, it is interpreted and executed by the engine. It does not seek to run arbitrary algorithms.

**Do**: event response, condition judgment, decision-making hooks (damage/production permission, etc.), calling the engine's existing actions (nuclear bombs, airdrops, reinforcements, mission instructions), reading and writing per-object/global script status.

**Don't do** (explicitly excluded in v1): Dynamic memory allocation, arrays and lists, closures, recursion, floating point, file/network/clock access, rule table hot rewriting, full object traversal per frame, queries that return lists.

Reason: These either break determinism/archiving or eat up the frame budget at 20k units (see §13 vs. RFC 0001 for budget measurements). Mods that need to re-algorithm use the wasm module.

## 2. File and loading <a id="2-文件与加载"></a>

- The extension is `.vscr`, UTF-8, LF or CRLF; `//` is a line comment and `/* */` is a block comment.
- First line statement: `script "First Shot Nuke" version 1`. `version` is the language version, not the mod version; unfamiliar language versions will be directly refused to load and explained.
- The upper limit for a single file is 256 KB; a maximum of 16 script files per game.
- Scope layering: The mod script is loaded first, and the map script is loaded later. Handlers with the same name are allowed across files and are all executed in the loading order; duplicate names in the same file are a loading error.
- Path resolution is limited to the mod root/map directory, rejecting `..` and absolute paths.

Bindings are written in INI (read hierarchically with processed rules, same path as Ares/NPatch keys):

```ini
[VeraScript]
File=scripts/nuke_on_first_shot.vscr
Stride=15
Budget=100000
```

The map can also write a segment with the same name, `File=` is relative to the map directory; `Stride=` covers the step size of `OnFrame`, and `Budget=` covers the single callback step budget.

## 3. Type <a id="3-类型"></a>

| Type | Representation | Semantics |
|---|---|---|
| `int` | i64 | Two's complement, wrap around on overflow (OK, no panic) |
| `Fixed` | `SimFixed` (I16F16, see `util::fixed_math`) | Simulation fixed point; multiplication and division use the existing packaging and rounding of this module, overflow saturation |
| `bool` | 1 bit | `true` / `false` |
| `Unit` `House` `Cell` `Type` `Weapon` | i64 handle with generation | Can be `null`; comparison only uses `==`/`!=` |
| `string` | Symbol table index | Only name and prompt text, not involved in calculation or splicing |

- Literal value: `int` decimal or `0x` hexadecimal; `Fixed` must be suffixed with `f` and be exact decimal (`1.5f` is parsed by `SimFixed::lit`), **scientific notation is not accepted** to avoid parsing differences.
- The conversions are only explicit: `Fixed(i)`, `Int(f)` (truncate towards zero), `Bool(i)` (non-zero is true).
- There are no arrays, structures, or string concatenation; if you need "multiple slots", use the named global/per-object flag (§9), and there is an upper limit on the number of slots.
- Rules for handle reads: `Alive(u)` / `Exists(u)` are always safe; other reads of `null` or vanished objects are runtime faults (§12), silently returning 0 is not allowed.

## 4. Lexicon <a id="4-词法"></a>

```
ident      := [A-Za-z_][A-Za-z0-9_]*
int_lit    := dec | "0x" hex
fixed_lit  := dec "." dec "f"
string_lit := '"' (任何非引号字符，允许 \\" 与 \\\\ 转义) '"'
keyword    := script | version | void | decide | if | else | for | in | while
            | return | break | continue | true | false | null | int | Fixed
            | bool | Unit | House | Cell | Type | Weapon
```

Language identifiers are case-sensitive; engine names (type IDs, INI keys, section names) are folded according to ASCII case-insensitivity, consistent with gamemd's INI handling.

## 5. Expressions <a id="5-表达式"></a>

Priority from low to high: `||`, `&&`, `== != < <= > >=`, `+ -`, `* / %`, one yuan `! -`, call/member.

- `&&`, `||` short circuit; condition must be `bool`.
- Integer division/modulo truncation toward zero; dividing by zero is a runtime fault.
- No implicit type conversion: `int + Fixed` is a static type error.
- Only built-in function calls, no user functions (so no recursion/call graph issues). Multiple pieces of logic are expressed using multiple handlers.

## 6. Statement <a id="6-语句"></a>

```
stmt := decl | assign | call ";" | if | for | while | return | break | continue | block
decl := Type ident "=" expr ";"
assign := ident "=" expr ";" | ident ("+=" | "-=") expr ";"
if := "if" "(" expr ")" block ("else" (if | block))?
for := "for" ident "in" expr ".." expr block
while := "while" "(" expr ")" block
block := "{" stmt* "}"
```

- Variables must be initialized at the point of declaration, block scope.
- The upper and lower bounds of `for` are evaluated once each, and `step` is always 1; the loop body is charged based on the number of steps.
- `while` There is no static upper limit, and the budget is used to cover the bottom; infinite loop → the script is deactivated (§12), and the game continues.
- `return` does not have a value in the `void` handler; it must have a value in the `decide` handler, and all paths must have return values ​​(static check).

## 7. Handler and event table (v1 ten points) <a id="7-handler-与事件表v1-十个点"></a>

The name and signature of each handler are fixed; writing unimplemented names → loads errors and lists available names (does not silently ignore). All handlers are registered in the same script in declaration order and across scripts in loading order.

| Handler | Parameters | Call site | Remarks |
|---|---|---|---|
| `OnScenarioStart` | — | After the scene is loaded and before the first frame | Initialize global/flag |
| `OnFrame` | — | End of module phase, every `Stride` frame | Default 15 (1 second); only do things related to "objects related to this frame" |
| `OnWeaponFire` | `Unit firer, Unit target, Type weapon` | After firing and submitting | The result has taken effect |
| `OnDamage` | `Unit victim, int amount, Unit attacker` | After injury submission | Read-only notification |
| `decide int OnTakeDamage` | `Unit victim, int amount, Unit attacker, Type warhead` | Synchronize before submitting damage | Return to final blood deduction, sandwiched in `0..2*amount` |
| `OnObjectDied` | `Unit victim, Unit killer` | After death submission | `killer` can be `null` |
| `OnBuilt` | `Unit building, House owner` | After the construction is completed and submitted | |
| `OnUnitComplete` | `Unit unit, House owner` | After the unit is delivered from the factory | |
| `decide bool OnProductionAllowed` | `House house, Type type` | Production license determination, synchronization | `false` means rejection, the engine will reject it as usual and record the account |
| `OnSuperWeaponReady` | `House house, Type sw` | After Chaowu is ready and submitted | |

Timing rules (consistent with the wasm module to avoid future conflicts between the two sets of semantics):

- `decide` Class handler is only called synchronously at the engine submission point, without queuing or re-entry, and the order is object creation serial.
- Ordinary events are written into the script queue at the submission point, and are delivered in the order of entry into the queue at the beginning of the module phase of the next frame; there are no callbacks in the same frame to avoid re-entry order dependence.
- Module phase position: end of Triggers step of `advance_master_frame` (after map trigger polling, before shroud/teams/object turns/factories/houses), same slot as RFC 0001 §5.

Subsequent versions will add `TargetChanged`, `FireAllowed`, `Retaliate`, `DeployAllowed`, `Promoted`, `Cloaked`, etc.; each time a point is added, the clearing call point and possible actions must be written in the table.

## 8. Host function (v1 manifest) <a id="8-host-函数v1-清单"></a>

The namespace uses the form `Owner.Verb`, all are built-in functions, and user-defined names with the same name are not accepted.

**Unit**: `Alive(u)`, `Health(u)`, `MaxHealth(u)`, `SetHealth(u, n)`, `TypeOf(u)`, `HouseOf(u)`, `CellOf(u)`, `Mission(u)`, `SetMission(u, mission)`, `IsOnMap(u)`, `Veterancy(u)`

**House**: `Owner(h)`, `IsPlayer(h)`, `Credits(h)`, `SetCredits(h, n)` (with upper and lower limit clamps), `CountUnits(h, Type)`, `Defeat(h)`, `IsDefeated(h)`

**Type**: `Type("E1")` (returns `null` if it does not exist), `Cost(Type)`, `TechLevel(Type)`, `IsBuilding(Type)`, `IsInfantry(Type)`

**Cell**: `Cell(x, y)`, `X(c)`, `Y(c)`, `Distance(a, b)` (return `Fixed`), `CellOf(u)`

**World**: `NearestUnit(c, Type, range)` (the same distance is based on creation serial, whichever is smaller, the only result), `NearestEnemy(h, c, range)`, `Frame()` (current frame number, `int`)

**Random**: `Random(lo, hi)` (`int`, closed interval)

**Action**: `Nuke(h, c)`, `Spawn(Type, h, c)`, `Reinforce(h, Type, n)`, `Notify(h, "text")`

**State**: `Global("name")`, `SetGlobal("name", n)`, `Flag(u, "name")`, `SetFlag(u, "name", n)`, `ClearFlag(u, "name")`

**Rules** (read-only, v1 only has these items): `RuleInt("General", "SomeKey")` It will not be open until it is implemented; v1 does not provide a rule reading interface to avoid half-set semantics.

constraint:

- Any query that returns a collection is not provided; if you want to do statistics for "all units", use engine-side aggregation such as `CountUnits`.
- Host names that are not listed will report an error during the loading period and will not be covered at runtime.
- In addition to the number of steps, each host call counts an additional "workload" (scanned objects are calculated according to the number of objects), which is consistent with the billing caliber of wasm to prevent one call from bypassing the budget.

## 9. State model <a id="9-状态模型"></a>

- Script global: `Global`/`SetGlobal`, the key is the symbol name, and the value is `int`. Limit per script 64 keys, 64 bit values.
- Per-object flag: `Flag`/`SetFlag`, key symbol name + `int` value; only allowed to be hung on `Unit`/`House`, each script has an upper limit of 16 keys per object.
- Timer/Queue: Only the queue to be delivered on the engine side counts with `Stride`, and the script cannot build its own clock.
- All states enter archiving, state hashing and online verification (§10).

## 10. Archive and online <a id="10-存档与联机"></a>

A new script status is added to the archive:

```
ScriptState {
    slots: [ { name, version, bytes_hash, globals, flags, pending_queue, stride_phase, budget_used, disabled } ]
}
```

- The archive only saves `bytes_hash`, not the script text; re-read the files in the mod/map and compare the hashes when loading. Inconsistency → Refuse to load and specify ("script scripts/x.vscr changed: expected A, actual B"), do not do "partial loading".
- A new wire field is added, and the old layout is always filled with blanks and the script state is transferred (the switch is "no script"), which is consistent with the `npatch_inputs` approach of NPatch.
- Multiplayer lobby: `(name, version, bytes_hash)` of the script slot enters `multiplayer_rules_digest`, and gives a player-readable entry name in `app::rules_parts` ("Script inconsistency: nuke.vscr version 2 ≠ 3"); `src/lib/rulesDiff.ts` adds corresponding copywriting. If there is any inconsistency, refuse to start the game and don’t get stuck.

## 11. Budget and Execution <a id="11-预算与执行"></a>

- The single callback step budget defaults to `100000` steps (configurable), and the total budget per frame is `1000000` steps; both numbers are frozen after measurement and written into the document instead of scattered in the code.
- Billing: 1 step for statements, 1 step for expression nodes, host calls appended based on workload (attribute read 1, single object scan 1 per object, aggregation based on return size).
- Over budget processing: This callback is **postponed once** to the next frame; if the next frame is still over budget → discard the callback and record the log, and the script will not be deactivated. `decide` Class over budget → Return the "unchanged" default value (`OnTakeDamage` returns the original value, `OnProductionAllowed` returns `true`) to ensure that the engine continues.
- A maximum of `4096` records are delivered per frame; when the queue is full, the oldest is discarded and `Notify` is notified to the host (single machine/host only).

## 12. Error handling <a id="12-错误处理"></a>

- Loading period: file name, row, column, error code, readable information; all errors are reported at one time (does not stop with the first error), up to 32 errors. Scripts that fail to load will not participate in this game, and the game will prompt "Script X failed to load and has been skipped."
- Runtime: Type errors cannot occur (statically checked); `null` Dereference, division by zero, out-of-bounds handle, over-budget → The script is deactivated, the effects that have been generated are not rolled back, the game prompts once and writes a log. Never panic, never interrupt the game.
- All external data (INI values, map segments, files) are clamped at the exit: `Budget` is clamped in `[1000, 1000000]`, `Stride` is clamped in `[1, 450]`, oversized/negative numbers will be returned to the default and logged.

## 13. Certainty <a id="13-确定性"></a>

- The rounding rules for integer wrapping, `Fixed` saturation, and `util::fixed_math` are frozen in this document; cross-platform relies only on these rules and does not use any `f32/f64`.
- Sequence: script loading order → same as file declaration order → queue FIFO; cross-object events are created by creation serial; queries are broken by `(距离, creation serial)`.
- Random: `Random` takes the value from an independent substream derived from `(scenario seed, script slot, frame, handler, 调用序号)`, and the domain label is separated from the native and wasm streams; scripts that do not call `Random` have zero impact on the native random sequence.
- Does not read wall clocks, does not read environment variables, does not rely on `HashMap` iteration order; the host scans through indexes instead of hash traversal.

## 14. Relationship with wasm <a id="14-与-wasm-的关系"></a>

- Common: event points, host semantics (properties/actions/decorators/budget calibers), archive bits, online digest entries.
- Not shared: execution method (interpretation vs sandbox bytecode), author tool chain, performance ceiling.
- At the product level, only vscr can be sent; if wasm is connected in the future, a second execution backend will be added to the same host table instead of a second set of rules. In this way, "can it replace wasm" will degenerate into "should we retain the heavy algorithm module", and will not become two sets of semantics that drift with each other.

## 15. Tools <a id="15-工具"></a>

- `vscrc` (checker under `src/bin/`): `--check <file>` Parse + static check and print diagnosis; `--hooks` List the handler and host functions available in this version; `--hash` Print script hash. CI requires no new workflow, the checker runs within existing Rust tests.
- TextMate syntax file (`.vscr` highlighted), distributed with docs.
- There are 3 sample scripts: first nuclear bomb, damage halved shield, and regular check of remaining soldiers to determine defeat.

## 16. Version <a id="16-版本"></a>

- `version 1` The interface is frozen for this document. The small language version only adds the handler/host name and does not change the semantics; the large version can change the semantics, and the old version files continue to execute according to the old semantics (the engine retains two sets of interpreter rules, or refuses to load and explain).
- The script hash covers the file bytes; the language version and the host version are digested to avoid "different semantics for scripts with the same name".

## 17. Example <a id="17-示例"></a>

```c
script "First Shot Nuke" version 1

void OnScenarioStart() {
    SetGlobal("nuked", 0);
}

void OnWeaponFire(Unit firer, Unit target, Type weapon) {
    if (Global("nuked") != 0) return;
    if (HouseOf(firer) == HouseOf(target)) return;
    if (IsBuilding(TypeOf(target))) return;

    SetGlobal("nuked", 1);
    Nuke(Owner(HouseOf(firer)), CellOf(target));
    Notify(Owner(HouseOf(firer)), "First blood: nuke launched.");
}

decide int OnTakeDamage(Unit victim, int amount, Unit attacker, Type warhead) {
    if (TypeOf(victim) != Type("GAPOWR")) return amount;
    if (Flag(victim, "shielded") == 0) return amount;
    return amount / 2;
}

void OnFrame() {
    if (IsDefeated(Owner)) return;
    if (CountUnits(Owner, Type("E1")) == 0) Defeat(Owner);
}
```

## 18. Realize the landing point <a id="18-实现落点"></a>

- The language core is placed in the core crate: `src/script/{lexer,parser,ast,check,ir,eval,state}.rs`. It has no external dependencies and can be compiled under wasm32.
- Sampling/wiring amplifier `src/sim/script_host.rs`: The owner of the sim provides reading, writing and actions. The script side only holds the handle and does not copy the state.
- Call points: `trigger_runtime`’s event submission point, `production`/`factory`’s permission point, damage submission point, death submission point; module phase unification is added in `advance_master_frame`.
- Archive: `sim/snapshot` Added `ScriptState`, and the migration chain will be processed according to the precedent of `npatch_inputs`.
- Tests: parser (no panic for malformed input), static checking, budget (delay/discard when exceeded), determinism (same script is run twice with the same hash), archive round trip, online digest inconsistency rejection, loading failure isolation.

## 19. Milestones <a id="19-里程碑"></a>

| Stage | Content | Size Estimate |
|---|---|---|
| M1 | lexer + parser + all static checks + `vscrc --check` | ~900 lines + tests |
| M2 | Interpreter + budget + 3 handlers (`OnScenarioStart`/`OnWeaponFire`/`decide OnTakeDamage`) | ~800 lines |
| M3 | Remaining handler + host function completion + state model | ~700 lines |
| M4 | archive/hash/online digest + migrate + freeze fixture | ~400 lines |
| M5 | Documentation, examples, TextMate syntax | Documentation |

## 20. Pending issues <a id="20-待定问题"></a>

1. `Fixed` Multiplication and division are finally done by `fixed` The default path of the crate is still the existing path of `util::fixed_math` - it must be determined before M1, otherwise the cross-platform hashing will be unstable.
2. `OnFrame` Whether to open by default (default is once every second), and the actual cost of `CountUnits` under 20k units, M2 needs to post-test before freezing the budget number.
3. The INI writing method of the map embedded script (whether the multi-line string can be retained intact in gamemd's INI parsing) needs to be verified before making a decision, otherwise only `File=` is supported.
4. Key limit per object flag (is 16 enough) and whether "by type" flag is required.
5. The method of merging with the RFC 0001 host table: whether the two sets of tables or vscr directly reads the interface definition of wasm; the latter is preferred, but it must be decided before the RFC is implemented.
