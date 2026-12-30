---
layout: default
title: "Wasm 扩展模块：开发状态"
lang: zh-CN
---

# Wasm 扩展模块：开发状态

[English](../../en/wasm-modules/status.md) | [简体中文](status.md)

实现 [RFC 0001](../rfcs/0001-wasm-extension-modules.md)（API 见[附录](../rfcs/0001-wasm-extension-modules-api.md)）的当前检查点。工作推进时直接替换本页内容，不要追加日记。

## 工作在哪里

- 仓库：`YuriPlanet/vera20k`。阶段 1（#5183）、控制点（阶段 2a，#5245）和客户端模块（阶段 2，`ui.wasm`，#5251）都已进入 `main`。
- 范围：先 RFC 阶段 1（`rules.wasm`），再阶段 2（`ui.wasm`），然后阶段 3。模块作者可以使用 [Rust SDK](rust-sdk.md) 或 [TypeScript SDK](ts-sdk.md)。
- 反馈：RFC 草案 PR [YuriPlanet/vera20k#4653](https://github.com/YuriPlanet/vera20k/pull/4653) 带有两条请求评审的评论：mod 教程和四个 playtest mod。

## 代码地图

| 部分 | 位置 |
| --- | --- |
| 沙箱：加载检查、预算、投递、内存/全局变量的存档，以及运行在一个 runtime 上的一个 `SimModule` | `crates/wasm-ext/src/module.rs` |
| 每个 runtime 都执行的加载期改写：基本块计量、批量内存计费、带权调用深度、NaN 规范化、浮点全局变量以整数位存储、内存上限限制在限额内、导出可变全局变量 | `crates/wasm-ext/src/instrument.rs` |
| `vera:sim` 导入：在一个 `Guest` 视图上编写一次，再链接到两个 runtime。新增导入就是这里的一个函数，加上 `for_each_import!` 中的一行；两个 runtime 文件都不改 | `crates/wasm-ext/src/host.rs` |
| runtime：Wasmtime（桌面）、wasmi（独立 WASI 工具）、浏览器自己的 WebAssembly 引擎（经 js-sys，浏览器） | `crates/wasm-ext/src/native.rs`、`crates/wasm-ext/src/browser.rs`；改写测试在 `rewrite_tests.rs` |
| ABI 类型：导入表、`Status`、`SimHost` trait、`PROPERTIES`、`Query`/`Clause` 解析 | `crates/wasm-ext/abi/src/lib.rs` |
| 动作种类名称和编号（原版 0..149，原子动作从 1000 起）、`lookup`/`name_of(ActionKind)` | `crates/wasm-ext/abi/src/action_kinds.rs` |
| `TriggerDef`/`EventDef`/`ActionDef` 解析、`EventRecord`、事件和动作编号 | `crates/wasm-ext/abi/src/triggers.rs` |
| 自定义段 `vera.vars`、`vera.actions`、`vera.delivery`（一个读取器） | `crates/wasm-ext/src/sections.rs` |
| 带假宿主的沙箱测试 | `crates/wasm-ext/src/sandbox_tests.rs`、`trigger_tests.rs`、`sections_tests.rs` |
| 模拟侧：槽位、模块阶段、宿主（`Host` 在一次调用期间持有 `&mut Simulation`、覆盖层注册表和帧效果）、存档、哈希、校验和 | `src/sim/ext_modules/mod.rs`, `src/sim/ext_state/mod.rs`，测试在 `ext_modules_tests.rs` 和 `ext_modules_trigger_tests.rs`（XMP03T4，零售数据） |
| 修饰器存储，以及战斗和移动所有者读取的每对象缓存；所属方修饰器（`BuildTimeMultiplier`，0.3.0）合成到 `HouseState::module_build_time_factor`，由 `object_time_to_build` 读取 | `src/sim/ext_state/modifiers.rs` |
| 声明的变量（`vera.vars` 值，ID 从 1000 起） | `src/sim/ext_state/vars.rs` |
| 模块触发器：触发事件、子句、触发、投递 | `src/sim/ext_modules/triggers.rs`；注册表 `src/sim/trigger_runtime/module_triggers.rs` |
| 事件覆盖：哪些种类会触发（`events::raises`）、事件作用域、原版事件和轮询胶水 | `src/sim/ext_modules/events.rs`；与地图触发器共享的原版谓词在 `src/sim/trigger_runtime/events.rs`（`house_event_holds`、`near_waypoint`），胶水在 `trigger_runtime/module_events.rs` |
| 链上限（深度 8，每帧 256 次链式触发，延迟触发） | `src/sim/ext_modules/chains.rs` |
| 决策：`on_decide`、`DecideRecord`、决策预算和随机子流 | `src/sim/ext_modules/decide.rs`；常量在 `crates/wasm-ext/abi/src/decide.rs` |
| INI 声明的触发器（`Wasm.Tags`、mod 的 `rulesmd.ini` 中的标签段和触发器段） | `src/sim/ext_modules/ini_triggers.rs`；事件名在 `crates/wasm-ext/abi/src/event_kinds.rs` |
| 属性写入（`Health`、`Owner`、`Rank`、`Mission`、`Ammo`、`Online`） | `src/sim/ext_modules/writes.rs` |
| 基础之外的对象、类型和全局属性读取；视角读取（`read_in`） | `src/sim/ext_modules/props.rs` |
| 跨帧保留的动作状态：`AllowType` 禁止、定时的 `Convert` 回退、所属方生产控制 `IgnorePrerequisites` 和 `InstantProduction`（0.3.0） | `src/sim/ext_state/held.rs`；在 `production::can_build` 和 `production::step_factories` 中读取（`FactoryEdit::complete_now`，与 trainer 共享）；测试 `ext_modules_production_tests.rs` |
| 实时生产规则（RFC 8，0.3.0）：对局中由 `rules_set` 写入的 `[General] BuildSpeed=` 和 `BuildTimeMultiplier=` | `src/sim/production/live_rules.rs`，保存在 `ProductionState`，由 `time_to_build_inputs` 和 `type_build_time` 读取；写入是 `src/sim/ext_modules/mod.rs` 中模块宿主的 `rules_set` |
| INI 注册（RFC 0001 第 6h 节）：注册名、事件 ID、字符串表 | `src/sim/ext_state/ini_names.rs`；启动记录 `ini_start.rs`；`actions.rs` 中的 `RaiseEvent`；`ini_triggers.rs` 中的 `Event=Wasm:`、`Wasm:name(target,text)`；测试 `ext_modules_ini_register_tests.rs`，演示冒烟 `ini_demo_mods_reach_their_marks` |
| modder 指南 | `docs/en/wasm-modules/guide.md`（中文：`docs/zh-CN/wasm-modules/guide.md`） |
| 教程 | `docs/en/wasm-modules/rust-tutorial.md`（Rust 模拟模块）、`docs/en/wasm-modules/rust-ui-tutorial.md`（Rust 客户端模块）；`docs/zh-CN/wasm-modules/ts-tutorial.md`（TypeScript，中文） |
| Rust SDK 参考 | `docs/en/wasm-modules/rust-sdk.md` |
| `action` 导入和触发器动作：`run_action`（原子动作经过各自所有者，原版动作映射到地图触发器执行器） | `src/sim/ext_modules/actions.rs`；没有活动触发器时原版动作的执行器输入 `src/sim/trigger_runtime/untriggered.rs` |
| 所属方命令：每个模块槽位的 `order` 检查和队列；`take_due_orders` 把它们变成玩家命令 | `src/sim/ext_modules/orders.rs`；由 `master_frame.rs` 中 `run_network_command_tail` 的 `Simulation::run_ext_module_orders` 执行（`src/sim/world/command_schedule.rs`） |
| 地格和全局属性，对地格的 `find` | `src/sim/ext_modules/cells.rs` |
| 所属方领域声明（RFC 6i）：`ControlDomains`、声明存储、“mod AI”席位、原生 AI 询问的 `Simulation::module_claims` | `src/sim/ext_state/claims.rs`（门控列在其模块文档中）；席位来自 `initialize_skirmish_launch_houses` 中的 `SkirmishLaunchSession::mod_ai_slots`；测试 `ext_modules_claim_tests.rs` |
| 超级武器引用、属性，以及对超级武器的 `find` | `src/sim/ext_modules/supers.rs` |
| 6i 读取：`Visible`（`Simulation::object_seen_by`、`techno_ai/common_body.rs`）、`Engage`（`Simulation::engage_check`、`techno_ai/target_scan.rs`）、工厂（`FactoryRegistry::owner_view`、`production/factory.rs`）；测试 | `src/sim/ext_modules/props.rs`；`ext_modules_drive_tests.rs` |
| 规则阶段：`[VeraWasm]` 策略、`VeraMinVersion`、`PreparedExtModules`（`ExtRulesHook`）、用于 `vera_init`/`on_rules` 的 `RulesHost`、`rules_get`/`rules_set` | `src/sim/ext_modules/rules.rs`；钩子 trait `ExtRulesHook` 和 `src/rules/native_processing.rs` 中的额外处理；入口 `NativeRulesProcessOwner::load_scenario_with_ext_rules`（`process_owner.rs`） |
| 构建版本和 `version_serves`（mod 和地图） | `src/util/version.rs`（`GAME_VERSION`） |
| 模块阶段钩子 | `src/sim/world/master_frame.rs` 中 Triggers 分支末尾 |
| 状态哈希 / MP 校验和 / 存档恢复 | `world_hash.rs`、`multiplayer_checksum.rs`、`snapshot/simulation_restore.rs` |
| 模块停止时的玩家提示 | `TriggerEffect::ExtModuleStopped`，在 `src/app/match_runtime/sim_tick.rs` 处理 |
| 地图内嵌（`[VeraWasm]`、`[VeraWasmRulesPack]`） | `src/map/ext_module_pack.rs` |
| 加载 | `headless_scenario.rs`、`app/loading/init.rs`：规则加载前的 `PreparedExtModules::load`（mod 文件夹的 `rules.wasm`，然后地图），模拟存在后的 `install_scenario_ext_modules` |
| `asset wasm-check / wasm-embed / wasm-extract` | `src/asset_tools/verb_wasm.rs` |
| Rust SDK | `wasm-sdk/rust/vera20k-sdk`（no_std；`props.rs`、`vars.rs`、`triggers.rs`）；示例 `wasm-sdk/examples/rust/minimal-rules`、`modifier-vars`、`panic-triggers`、`actions-demo`、`orders-rules`、`decide-damage`；教程的 `tutorial-bounty`；playtest mod `playtest`、`veteran-fury`、`siege-doctrine`、`meteor-storm`、`trigger-lab`（这四个按领域拆分 API，互不重叠，见 `docs/en/wasm-modules/guide.md`）；小游戏 `muster-field`（带自己的 `ui.wasm`）；基准 `control-bench`；所属方生产控制演示 `house-control`（0.3.0，带自己的 `ui.wasm`） |

构建一个示例：`cd wasm-sdk/examples/rust/<name> && cargo build --release`（它的 `.cargo/config.toml` 以允许的特性为目标 wasm32）。当 `VERA20K_TEST_RULES_WASM`、`VERA20K_TEST_MODIFIER_WASM`、`VERA20K_TEST_TRIGGERS_WASM`、`VERA20K_TEST_ACTIONS_WASM`、`VERA20K_TEST_ORDERS_WASM` 和 `VERA20K_TEST_DECIDE_WASM` 指向构建出的 `.wasm` 文件时，引擎测试 `a_rust_built_module_runs`、`a_rust_built_modifier_module_runs`、`a_rust_built_trigger_module_receives_its_records`、`a_rust_built_actions_module_runs`、`a_rust_built_orders_module_runs` 和 `a_rust_built_decide_module_halves_damage` 会运行它们。`playtest_modules_keep_running` 用 `VERA20K_TEST_PLAYTEST_WASM` 列出的每个模块（以 `:` 分隔）与一个电脑所属方打一场战役 2000 帧，并检查它持续运行、没有触发器被拒绝；`--nocapture` 会打印模块日志。这些测试需要 `RA2_DIR`（零售安装），否则会提前返回并通过，实际没有运行。

基准 mod `wasm-sdk/examples/rust/control-bench` 在一个模块里覆盖几乎每个阶段 1 控制点（规则阶段 222 个标记、四个区域和终局，全部在大约第 2900 帧前完成），并通过 `control_bench_reaches_every_mark` 运行（`VERA20K_TEST_CONTROL_BENCH` 是构建出的模块，`VERA20K_TEST_CONTROL_BENCH_FRAMES` 是帧数，默认 6000；基准的 `mod.ini`、`rulesmd.ini` 和 `map.ini` 取自模块上方最近一个含 `mod.ini` 的文件夹）：测试按 modder 发布 mod 的方式建立 mod 文件夹（`rules.wasm`；零售 `rulesmd.ini` 合并基准的规则，因为 mod 的 `rulesmd.ini` 会替换游戏的；`mod.ini`；`ControlBench.map`，即带基准 `map.ini` TeamTypes 的 XMP03T4），并通过该 mod 加载与一个电脑所属方的战役（`headless_scenario::load_with_mod_folder`），因此 `vera_init` 和 `on_rules` 在规则阶段运行。终局在区域完成时或第 4800 帧开始。它演练 `SuspendProduction`，先否决再允许 `Defeat`，并调用 `EndFor`。测试要求 `DEMO-OK bench.all`，并在出现任何 `BENCH-FAIL` 或拒绝时失败。它会报告失败和仍缺失的标记。它的 `README.zh-CN.md` 列出省略了什么以及为什么。示例的 `.cargo/config.toml` 被根 `.gitignore` 忽略；新增时用 `git add -f`。

编写模块：`no_std` 模块里的 `core::fmt`（`write!`、`format_args!`、`{:?}`）会引入一种加载检查拒绝的编码（`zero byte expected`）；示例改用一个小型 `Line` 构造器格式化数字。每个模块只导出一个 `on_frame!`（把定时器合并到一个函数）。

## Playtest 设置

- 快速客户端：`python3 -m tools.cargo_run -- build --profile fast -p vera20k --bin vera20k --bin asset`，把 `CARGO_TARGET_DIR` 设为你选择的构建目录；二进制落在 `owned-worktrees/<sha256(worktree path)[:16]>/fast/`。在它们旁边放一个 `VERA.INI`（`[Paths] GameDir = "<retail install>"`），否则客户端找不到 `ra2md.mix`，mod 启动失败。`cargo_run` 的缓存保留会删除已移除 worktree 的命名空间，包括二进制。
- mod 放在用户数据文件夹（macOS 上是 `~/Library/Application Support/VERA20k/Mods/<Name>/`），内容为 `mod.ini` 加 `rules.wasm`；用 `vera20k --mod <Name>` 启动。启动失败的 mod 会在下次启动时跳过一次（崩溃保护）。
- 模块的 `log` 行出现在聊天列表（每帧 8 条）和 `logs/ra2.log` 的 `ext_module` 目标下。


## 已完成（阶段 1）

- 加载和校验、操作预算、确定性 NaN、模块随机流、出错时禁用并给出对局内提示、存档、状态哈希、MP 校验和。
- 浏览器 runtime（开放问题 1）：浏览器构建用浏览器自己的 WebAssembly 引擎运行模块（经 js-sys 的 `WebAssembly.Module`/`Instance`；导入是进入引擎的 wasm-bindgen 闭包，`i64` 用 BigInt）。2026-11-24 在无头 Chrome 中测量，改写后每次 200,000 次操作的调用：每次调用计算 0.025 ms、调用（fib）0.045 ms、宿主调用（`get`）0.22 ms；wasmi 2 解释器为 0.9 / 2.4 / 0.4 ms，在浏览器里的调用上未达到 2 ms 标准。独立 WASI 工具使用 wasmi。所有 runtime 执行相同的改写字节（`instrument.rs`，RFC 第 3、4 节）：每个基本块在运行前整块计费，每条原指令一个操作；`memory.copy/fill/init` 和 `table.copy/init` 每 8 字节长度加一个操作；每个函数把 4 + 参数 + 声明局部变量加到一个上限 8,192 槽的深度计数器（2,048 帧：Chrome Web Worker 大约保持 10,500 个空帧，主线程 20,600）；可能为 NaN 的浮点结果替换为规范 NaN；可变浮点全局变量以整数位存储，因此 JavaScript 能精确读取；内存上限就是模块的限额，所以 `memory.grow` 在同一大小失败。Wasmtime 的 fuel 和 Cranelift 的 NaN 规范化关闭。实例是主线程的一个 JavaScript 对象，因此带模块的浏览器对局从不把 tick 借给模拟 worker。模块内存按页复制用于摘要。2026-11-24 一起实测：一个桌面客户端（`--no-default-features --features wasm-net`，浏览器包匹配的构建）和一个浏览器页面在同一中继对局中，带 VeteranFury 和 MeteorStorm（`tools/spawn/run.sh browser`、`BROWSERS=1 MOD=…`，一个 AI），各 5,091 帧，无不同步，页面模块日志与桌面一致。
- 地图内嵌、mod 文件夹的 `rules.wasm`、`asset` 动词。
- 导入：`frame`、`random`、`log`、`has_kind`、`lookup`、`name_of`、`get`、`get_many`、`set`、`modify`、`unmodify`、`var_get`、`var_set`、`find`、`action`、`trigger_create/remove/bind/unbind`、`rules_get`、`rules_set`、`order`；导出 `on_events` 和 `on_rules`。
- `action` 和触发器动作共用一个入口 `run_action`。原子动作：`LaunchSuperWeapon`（Fire_SW `0x004FAE50`）、`Remove`、`Kill`、`Damage`、`CreateObject`、`ClearTarget`（Assign_Target `0x006FCDB0`）、`AddMoney`、`SetOwner`（ChangeOwner）、`SetVar`（`var_set` 写入器）、`DetonateWarhead`（Apply_area_damage `0x00489280`）、`EndFor`、`Log`。原版动作 0..149 在没有活动触发器时经 TActionClass::Execute `0x006DD8B0` 运行，操作数按 `TActionClass::Read` 存储它们的方式映射（表在 `actions.rs`）。`has_kind(Action)` 回答哪些会运行；无效参数会禁用模块。
- 一个宿主路径：`on_frame`、`on_scenario_start`、`vera_init` 和 `on_events` 的投递都经 `Simulation::with_ext_module` 走完整 `Host`（注册表、帧效果、槽位的命令队列和合并后的规则文本）；事件点到达同一函数进行子句读取和立即动作。唯一例外是导出 `on_rules` 的模块：它的 `vera_init` 和 `on_rules` 在规则阶段的 `RulesHost` 上运行（见下）。`has_kind` 和由规则支持的名字种类由两个宿主共享。
- 规则访问和 `on_rules`（RFC 8）：加载器在场景规则加载前构建 `PreparedExtModules`（两个模块都加载、读取策略），并作为 `ExtRulesHook` 交给 `load_scenario_with_ext_rules`。mod 的模块在 `RULESMD.INI`、`LANGRULE.INI` 和模式层之后运行，地图的模块在地图层之后运行（两者都在 `RulesLayerStack::process_internal` 的 Scenario 层内）。只有导出 `on_rules` 的模块在那里运行：先 `vera_init` 一次，然后 `on_rules`，它看到目前处理过的规则（对类型引用用 `get`，对合并文本加自己的写入用 `rules_get`）。`rules_set` 收集 INI 文本，由规则所有者再作为一遍处理（原生读取器、钳制、后处理）；只有存在写入时才把它们折进规则内容哈希。故障会拒绝场景（`RulesError::ExtModule`）。那里的初始化解析规则类型名、声明变量（ID 按对局编号）和 `has_kind`。没有 `on_rules` 的模块仍在安装时运行 `vera_init`，在所有模块的变量声明之后。对局中 `rules_get` 读取合并规则文本，`rules_set` 返回 `Refused`（允许列表为空）。
- 所属方命令（6g）：对未战败、且不是本地玩家的电脑所属方使用 `order`；命令表（附录 8.3）检查目标和值种类，单位必须是对象引用，每个模块每帧最多 256 条命令和 4096 个单位项。命令在模块槽位排队（保存、哈希，模块停止时清空），并在下一帧的命令步骤中、玩家命令之后执行（`run_network_command_tail` 中的 `run_ext_module_orders`），作为该所属方玩家会发送的玩家命令，经同一接收器（`apply_one_due_command`）。死亡或改变所属方的单位会退出；战败所属方的命令会被丢弃。`PlanWaypoint`、`PlanConnect` 和 `PlanCommit`（RFC 0.6.2）是该所属方玩家的计划模式记录，由 `sim::world::planning::encode_house_planning_record` 用所属方自己的命令来源构造，经 PlanMgr 接收器执行：路点是 `value` 中命令的 MEGAMISSION，计划标志为 1，目标作为 NavComAux，每个单位一条；连接是点击已计划路点的 0x2A（在单位自己的路径上即为循环），执行时经 63AC70 检查、由 0x0063AD50 扩展（`Simulation::house_connect_group`）；提交是退出计划模式的 0x2B。`order` 还对所列的该所属方单位做计划模式按下时的检查（不能有建筑，没有 `ExtendedAircraftMissions` 时不能有飞机），路点还检查选择是否一致以及规划器的容量。在自定义控制授权下、共用所属方而该所属方没有自己的来源时，以及从 `client_send_order` 发出时返回 `Unsupported`。有模块加载时，Execute_DoList 也执行电脑所属方的计划派发（计划标志 2，每台机器自己生成、从不接收；`DoListHost::admits_ineligible`），原生只有玩家所属方才执行。
- 命令结果（6i）：接收器应用一条命令时，对每个执行者触发 `Commanded`（1016，对象），`value` 是 8.3 编号，`other`/`cell` 是目标，`value2` 是一个模块命令或同一所属方连续同目标命令（一次点击）共享的序列号；被拒绝的命令触发 `OrderRefused`（1043，全局），每个执行者一次，或对所属方范围命令一次且 subject 为 0、`id` 为类型，`house` 是发出者，`value2` 是 `RefuseReason`。没有执行者的已应用命令还会触发一次本地临时 `OrderSucceeded`（1056，全局，不是已冻结的 RFC 编号）：subject 为 0，`house` 是发出者，`value` 是命令，`other`/`cell` 是目标，`value2` 是同 `Commanded` 的序列号，`id` 是发出者（`Player` 0 或 `SimModule` 2）。只有 `StandardPlayer` 席位能监听它，其他模块得到 `Unsupported`。执行者命令保留逐执行者的 `Commanded` 而不触发它，拒绝只触发 `OrderRefused`。三者都是模块触发器事件，不是新增的客户端 `SimEvent` 转发种类；玩家命令和模块命令都在 `apply_one_due_command` 中接收器之后触发，且只在有模块触发器监听时触发。接收器（`apply_command_with_overlays`）返回 `Result<(), CommandRefusal>`：MEGAMISSION 执行者门控 `Gone`，令牌门控 `IllegalTarget`；`CommandAllowed` 和 `ProductionQueued` 否决 `Vetoed`；没有工厂的 PRODUCE（或对模块命令，没有玩家前置条件）`Prerequisite`，被拒绝的追加或忙碌的建筑工厂 `QueueFull`；没有完成产品的 PLACE `NotReady`，被拒绝的放置或出口 `CannotPlace`；未授予的超级武器 `Prerequisite`，未充能 `NotReady`；其他拒绝 `Other`，当其执行者不再存活时读作 `Gone`。
- mod 策略（mod 自己的 `rulesmd.ini` 中的 `[VeraWasm]`）：`Budget`、`MapBudget`（钳制到 1..=200000 次操作：一次调用最多使用多少，以及帧的使用量超过多少后不再开始新的事件批次）、`MapWasm=no` 拒绝带模块的地图、`MapUI`、`Api`。地图的 `[Basic] VeraMinVersion=` 高于此构建时，会带消息拒绝地图；`version_serves` 移到 `util::version`，同时服务 mod 和地图。
- 修饰器：Add/Multiply/Override，带持续时间、来源、组（相同来源、对象和组会替换）和 origin；在模块阶段开始时到期；保存、哈希，随对象丢弃；`get` 读取有效值；修饰器属性（7.3）和 `find` 作用域 `Modifiers`。已接入：`FirepowerMultiplier`（FireAt 的 Phobos 火力阶段 `0x006FE352`，还有 EstimateDamage 和子弹初始化）、`ArmorMultiplier`（Phobos 接收护甲除法 `0x00701966`，还有 EstimateDamage）、`SpeedMultiplier`（Phobos GetCurrentSpeed 阶段 `0x4DB218`）。每个都合成到 Phobos AttachEffect 乘积上；没有修饰器时，所有者计算和以前一样。
- 变量：`vera.vars` 在加载时解析和检查；全局、所属方和对象作用域带默认值；作用域错误会禁用模块；`lookup(Variable)` 带 `mod.`/`map.`；对象值随对象走；保存和哈希；对候选对象使用 `find` 变量子句；触发器 `Where` 变量子句（Global/Subject/Other/House 目标，在 `trigger_create` 时按声明作用域检查）和立即 `SetVar` 动作（对象作用域写动作的目标对象，所属方作用域写所属方目标，全局忽略目标）通过 `VarStore` 读写声明变量，写入经宿主的 `var_set`。
- 经所有者写入：`Health`（不记击杀；0 或更少被拒绝）、`Owner`（ChangeOwner，和原版改变所属方动作一样）、`Rank`（SetRookie/Veteran/Elite）。
- runtime 触发器：每个模块最多注册 256 个触发器和跨这些触发器的 16 个对象轮询事件。超过任一限制创建触发器返回 `Refused`。移除触发器会释放容量。触发器 runtime 保存并校验注册表，在非空时把它纳入哈希和校验和。对象离开游戏时移除对象绑定状态。事件 `TakeDamage`（Strength 写入之后，Object5F5390）、`Killed`（终止性 `record_the_kill` 末尾，Techno702D40）、`Fire`（FireAt 发射子弹之后，Techno6FDD50）、`Timer`（模块阶段开始）。对象和 TechnoType 绑定；对 Subject/Other/House 属性和变量的过滤子句；立即动作是 `run_action` 实现的每种动作，所属方 0 使用触发器所属方（`trigger_create` 检查种类和 SetVar 的作用域）；`Module` 动作排队 112 字节的 `EventRecord`，按 subject 顺序投递给 `on_events`，每次最多 16 条。每次调用有整个预算。一帧的第一次调用总是开始，帧使用量低于预算时还会开始另一次。投递会丢弃已禁用或移除触发器的记录，并在游戏结束时停止。投递最多 1024 条记录后，超过 16384 条记录的积压会停止模块。入队超过 17408 条待处理记录也会在进一步投递前停止模块（`Fault::Backlog`）。触发器的 `Enabled`/`House`/`Repeat` 可经 `get`/`set` 访问。
- 自定义段：`vera.vars`、`vera.actions` 和 `vera.delivery` 在加载时由一个解析器读取和检查；`lookup(ModuleAction)` 从 `vera.actions` 回答。
- 可读属性：对象 `Type`、`Owner`、`Category`、`Health`、`Strength`、`HealthPercent`、`X`、`Y`、`Z`、`Cell`、`Rank`，以及三个已接入的乘数；所属方 `Index`、`Money`、`PowerOutput`、`PowerDrain`、`LowPower`、`IsDefeated`、`IsHuman`；TechnoType `Strength`、`Cost`；地格（按地格或路径点引用）`LandType`、`Height`、`Overlay`、`Ore`（Get_Tiberium_Value `0x00485020`）、`Waypoint`、`CellTag`；全局 `Frame`、`PlayerCount`、`GameSpeed`。
- `lookup`/`name_of`：TechnoType、Weapon、Warhead、SuperWeapon、Country、TeamType、Variable、ModuleAction、Property、ActionKind。`find`：Objects、Houses、Cells（地格索引顺序、地图、圆或矩形）、Modifiers。
- 一个引用解码器（`decode_ref`）：路径点（种类 3）和全局引用（种类 4，载荷 0）在那里解码；`run_action` 也用它。
- Rust SDK：每个导入的原始绑定，上述内容的包装（`Order` 和 `House::order`、`Rules::get/set`、`Global`、`Cell` 属性、`Find::cells`、`TypeRef::super_weapon`），导出宏包括 `on_rules!`，每个属性的 `Prop::<Name>` 常量（一个 wasm-ext 测试对照 `PROPERTIES` 检查它们）、`Modifier`、`vars!`、`Trigger` 构造器、`ActionDef` 构造器、事件视图、`on_events!` 和 `named_actions!`，每个已实现原子种类一个 `Action` 函数（`Action::*` 持有 `ActionDef` 使用的种类编号）。

- 模块触发器的事件覆盖：原版对象事件 1、4、6、7、29、34、35、38..44、48、49（对象 Tag 漏斗 `0x006E53A0`）；地格事件 25、26、31（地格绑定；31 自 0.6.0 起）；原版所属方事件 5、8..12、15..22、30、32、52、55..58（每第 8 帧轮询）和逻辑事件 13、14、27、28、36、37、45..47、60、61（每帧），全部经地图触发器使用的原版谓词。新事件 `Birth`（RecordLastBuilt `0x004FB6B0`）、`TransportEntered`/`PassengerAdded`（AddPassenger `0x00710670`）、`HouseTransferred`（ChangeOwner `0x007014A0`）、`SuperWeaponLaunched`（SuperClass::Launch `0x006CC390`）；轮询 `PropertyPoll`、`VariablePoll`（变量写入会重启其定时器，原版和声明的都算）。武器/弹头类型绑定（`Fire`）、地格绑定；`Killed` 携带致命弹头。
- 链（开放问题 17）：模块触发器自己的动作引发的触发最多嵌套 8 层，每帧 256 次；超过后连同记录等到下一个模块阶段（保存、哈希）；超过 4096 条等待会停止模块。
- 决策（6f，开放问题 10）：`TakeDamage` 最终伤害（Object5F5390，在 Strength 写入前）、`ProductionQueued`（Begin_Production `0x004FA350`，Factory_AI 开始）和 `Defeat`（Blowup_All `0x004FC6D0` 前的所属方战败门控）。`on_decide` 同步运行，先 mod 链接后地图链接；每个写入导入都会禁用模块；每次调用 20,000 次操作，来自帧预算的一半（`ProductionAllowed` 从帧预算取，用完后保留上一次拒绝；`Defeat` 从自己的四分之一取，用完后否决）；`random` 使用 (seed, source, frame, subject, kind) 的子流，不消耗主流。模块调用内引发的决策可以在其池仍有时询问另一个模块。
- INI 触发器：mod 的 `rulesmd.ini` 中 TechnoType 上的 `Wasm.Tags`、标签段和触发器段（`Event`、`Where`、`Action` 为 `Wasm:name` 或 `name(target,…)`、`Decide=Wasm:name`、`House`、`Difficulty`、`Repeat`）经 `trigger_create` 的路径变成模块触发器，绑定到标签类型，随注册表保存。错误会拒绝对局并指出段和键。
- 更多经所有者的原子动作：`Heal`、`SetMission`（玩家的 MEGAMISSION 命令）、在地格上的 `SpawnAnim`（原版 41 的所有者）和 `DetonateWeapon`（完整引爆）、`AddExperience`、`AddAmmo`、`Teleport`、`ClearDisguise`、`ClearMindControl`、`Convert`、`SetScore`、`AddScore`；`SetProperty`、`Modify`、`RemoveModifiers` 路由到 `set` 和修饰器所有者。写入 `Mission`、`Ammo`、`Online`。触发器动作保留其文本（`Log`、原版文本动作）。MP 校验和覆盖修饰器和声明变量。
- 规则注册表：弹头和抛射体按固定顺序编号（`[Warheads]` 顺序；抛射体按武器顺序）。它们的 HashSet 顺序因进程而异，所以模块的 Warhead ID 也一样。

- 阶段 1 收尾：
  - 事件：Ares 开启时的 Ares 事件 62..86（TEventExt::HasOccured `1004F7A0`）、原版 23 和 50、`AttackedBy`、`FatalDamage`、`TransportExited`、`PassengerRemoved`、`ModifierStart`/`Stacks`/`Expire`；轮询 `HousePowerPoll`、`ModifierCountPoll`、`DistancePoll`；抛射体类型绑定；`Timer` 与对象事件一起；增援、超时空增援和触发器生成对象的 `Birth`；心灵控制的 `HouseTransferred` 值为 1。
  - 决策：`ProductionAllowed`（CanBuild `0x004F7870`，每帧询问一次）和 `CommandAllowed`（EventClass::Execute `0x004C6CB0`，每条玩家命令、模块命令和 `SetMission`）。模块 A 调用内的决策仍会询问模块 B 的链接。
  - 动作：`FireWeapon`（GetFireError `0x006FC0B0`，然后直接开火访问）、`AttachAnim`（作为 team script 51）、`AllowType`（在 CanBuild 中检查）、`AddPassenger`、定时 `Convert`。已接入的修饰器包括 ROF、武器射程（乘数和额外值）、暴击（Phobos 构建）、`Unkillable`（Phobos 构建）、`Cloakable`、`ForceDecloak`、`DisableWeapons`、`ImmunityFlags`（preview，见 `ext_state/modifiers.rs`；修饰器 `Stat::Immunity` 改变了存档布局）。
  - 属性：7.1 的大部分（层、目标、经验、储存、运输、乘客、伪装、移动、朝向、护甲、与视角的关系）、7.6 的 `Passable.<SpeedType>`、`Revealed`、`Placeable`（带类型的地格 `find`）、7.7 的 TechnoType/Weapon/Warhead 键、7.8 的 `Difficulty`、任务计时器、环境光、离子风暴。`lookup`/`name_of` 支持 Projectile、Anim、VoxelAnim、ParticleSystem。
  - INI：武器、弹头和抛射体段上的 `Wasm.Tags`；anim 和枚举参数的名称；地图设置 `Wasm.Tags` 时的对局提示；4.4 和 4.5 种类的事件名。
  - 哈希和校验和：模块内存按 64 KiB 页摘要，在 `page ≡ frame (mod 15)` 的帧上用 XXH32 重新摘要每页（新页立即计入，轮到时摘要为 0）；哈希和校验和读取摘要（RFC 4/15）。摘要会被保存。

- `object_turn_lookup_tests.rs` 中 `Seldom` 的大小上限是 680 字节：稀疏无线电接触、分布式开火状态、奴隶链接、每观察者视野时钟、粒子链接、空袭状态、乘客/消耗状态和仅建筑类型事实，为 Wasm 修饰器缓存指针留出空间。


## 已完成（阶段 1b：INI 注册）

RFC 0001 第 6h 节（0.0.21）：模块给 modder 提供 INI 名称。

- `ini_register`（导入 24，仅 `vera_init`；其他地方无效）在段种类（`IniSection` 0..6）、注册表（列表段）或模块事件（对象或全局）上注册一个键。名称 1..63 字节的 `[A-Za-z0-9._]`，在 mod 和地图之间按种类唯一（后注册的得到 `Refused`），`Vera.` 被拒绝，每个模块 4096 个。两条初始化路径都会注册：`RulesHost`（带 `on_rules` 的模块，保存在 `PreparedExtModules::ini` 直到安装）和安装时的 `Host`。
- 每个模块的 `on_scenario_start` 之前，模块阶段从合并规则文本投递 `IniEntry`（1041；其注册表中的每个不同条目，`args` 是条目名，`value` 是其位置），然后投递 `IniKey`（1042；该键种类的每个值非空的段，`subject` 是其类型引用，`args` 是值）；这些使用一次性预算，不受每帧记录限制。
- `ModuleEvent`（1040，`EventDef.id` 是事件 ID）由原子动作 `RaiseEvent`（1042；1041 `ApplyEffect` 保留）触发；INI 中为 `Event=Wasm:name` 和 `RaiseEvent(target,Name,value,value2)`。对象事件经过类型和对象绑定，全局事件发给每个带它们的全局触发器。
- 模块动作携带 `args`（参数文本作为字符串 ID，在 `trigger_create` 时 intern 一次，放入 `Module` 动作未使用的 `value`）和 `target`；INI 中为 `Wasm:name(target,text)`。名字种类 18 `String` 读取字符串 ID，24 `ModuleEvent` 查找事件。
- `EventRecord` 是 120 字节（`args` 108，`target` 112），`DecideRecord` 160；SDK 投递区容纳 8 条记录。注册和字符串会被保存（`SavedExtModules::ini`），并进入状态哈希和校验和。
- 演示 mod，仅用 INI 配置（`wasm-sdk/examples/rust/ini-shield`、`ini-aura`、`ini-counter`、`ini-academy`，每个都有 `rulesmd.ini` 和中文 README）：`ini_demo_mods_reach_their_marks` 用每个演示打 3000 帧（或条目的可选第四字段），并在 `VERA20K_TEST_INI_DEMOS` 列出 `module.wasm|rulesmd.ini|marks[|frames]` 条目（以 `;` 分隔）时检查其 `DEMO-OK` 标记：shield `entry,key,absorb,broken,restore`，aura `entry,key,apply,event,action`，counter `entry,count,reward,event`，academy `entry,key,enter,promote,event,action`。全部通过（2026-11-24）。它们发现的已知缺口：`CreateObject` 不能以工厂为目标（奖励出现在工厂旁），INI 触发器听不到全局模块事件（只有代码触发器），没有原版驱逐动作（academy 通过任务卸载）。
- Rust SDK：`ini::{key, registry, event}`、`IniKeyRecord`、`IniEntryRecord`、`ModuleEventRecord`、`Trigger::on_module_event`、`Action::raise_event`、`ActionDef::module_with`、args 辅助函数（`ini::split`、`ini::int`、`ini::ints`）。

## 已完成（阶段 1c：所属方领域声明）

RFC 0001 第 6i 节，声明部分（`OrderRefused`、读取属性和席位预算是单独的工作）。

- 所属方属性 `ControlDomains`（`Domain` 掩码，附录 8.3 枚举 25）：`get` 读取，`set` 声明和释放。值是写入者在该所属方上持有的位集合；`DOMAIN_ALL` 之外的位无效；对人类、已战败或本地玩家的所属方，以及另一个来源持有的位返回 `Refused`；省略某个位只释放写入者自己的。停止的模块释放其所有位。有声明时保存（`SavedExtModules::claims`）、哈希并进入校验和。`ExtModules::claimed_seats(source)` 计算一个来源的席位数。
- “Mod AI”席位：`SkirmishLaunchSession::mod_ai_slots`（AI 的 `raw_slot_index` 值，为空时不进入启动 JSON）指定席位。模块在启动所属方存在之前安装，因此 `initialize_skirmish_launch_houses` 调用 `Simulation::seat_mod_ai_houses`；当 mod 的 `[VeraWasm] Controller=yes`（`WasmPolicy::controller`）且其模块运行时，它为 mod 模块声明全部四位；否则原生 AI 保留席位，日志会说明。
- 原生 AI 门控（`Simulation::module_claims`，无声明时只做一次空检查）：
  - `Production`：`HouseClass::Update` 的选择器块（`update_production_choices`）、`Factory_AI` 的生产开始（`factory_ai`）、策略 tick 中的 `AI_Manage_Build_Queue` 和 `Fire_Sale`、所属方 AI 的 MCV 部署（`owner_builds_its_own_base`）；被拒绝的部署回退到 Guard 而不是 Hunt（`finish_initial_attempt`），新覆盖 `Production` 的声明会把所属方 AI 已派去 Hunt 的 MCV 转为 Guard（`mcv_deploy::yield_base_hunts`），因此 Mission_Hunt 的部署分支不会部署它。
  - `Forces`：队伍创建和 AI 触发器（`update_team_creation`）、`TeamClass::AI` 中所属方的队伍（`team_ai`，队伍原地不动）、策略 tick 中的 `All_To_Hunt`、MCV 部署后的重组、`Mission_Capture` 让没有目标的占领或 C4 单位转去 Hunt 的电脑分支（`mission::capture`，所以 `CaptureBuilding` 和 `PlantC4` 指令能走到建筑）、基地遇袭响应（`combat::base_defense_response`，所属方基地遇袭时单位保留原有命令），以及电脑方给这些单位的 Hunt（改为人类所属方的 Guard、Move 或不下命令）：狂暴结束的单位（`techno_ai::berserk_step`）、从被毁建筑或载具中出来的幸存者、乘员和乘客（`crew_survival`）、被驾驶员夺取的载具（Ares，`vehicle_theft`）。
  - `Abilities`：仅电脑的单位分支：`Deployer=` 步兵的 AI 自动部署、`Mission_Hunt` 的电脑取消部署、电脑占领分支（工程师占领、间谍渗透、驻军）。
  - `SuperWeapons`：`AI_TryFireSW`（`superweapon::ai_fire::try_fire`）。
- 认领 `Production` 后（0.6.8），模块可以用 `UndeployBuilding` 把电脑阵营已经放置的建造厂收回为基地车。多人对局、基地车重新部署和心灵控制的限制仍然生效。VERA AI 自己的命令仍受普通电脑阵营的限制。`a_bot_packs_up_its_construction_yard_as_a_player` 测试覆盖了开启和关闭重新部署的情况。
- 残留（也在 `claims.rs` 中）：策略 tick 的敌人搜索、愤怒和计时器抽取继续运行；声明 `Production` 时已在建造场中的建筑仍会放置；生产模式仍在出口步进；`Abilities` 没有所属方级入口（所属方 AI 的能力命令大多经队伍脚本）；撤出驻军和其他电脑方 Hunt 分支（伞兵和单位空投落地、心灵控制器控制的单位、EMP 恢复）不受门控；被声明所属方的空队伍在声明解除前不会解散。认领控制权后，电脑阵营的单位仍不会向受铁幕保护的目标开火。大厅还不提供“mod AI”（它必须发送 `mod_ai_slots`；旧游戏会拒绝这种启动，`deny_unknown_fields`）。
- 演示 mod `wasm-sdk/examples/rust/ai-takeover`（`rulesmd.ini` 带 `Controller=yes`，中文 README）：声明每个电脑所属方，仅通过命令操作它（MCV 部署、在 `Placeable` 地格放置四建筑订单、用 `TakeProduct` 放出步兵和坦克、在玩家基地 `AttackMove`），监听 `Commanded`、`OrderRefused` 和 `Birth`；战车工厂建好后进攻。它在 4500 帧内的 `ini_demo_mods_reach_their_marks` 标记（精炼厂和战车工厂各约 1260 帧）：`claim,deploy,build,place,train,attack,order-rejected,native-idle,base|4500`；所属方在第 2400 帧前建起全部四座建筑，并用 40 个单位进攻。`find` 也会返回工厂持有的产品（在地图外），所以演示只把建筑工厂持有的那一座之外的建筑算作已建成。SDK：`Event::ORDER_REFUSED`、`Order::take_product`。

## 已完成（阶段 1c：驱动所属方的读取）

RFC 0001 第 6i 节的读取面（声明和命令是单独的工作）：

- 对象：`Destination`（NavCom，地格或对象）、`WeaponReady`（重新装填计时器走完）、`Deployed`（`is_fully_deployed`）、`UnderConstruction`（BState 0）、`Parasite`（ParasiteEatingMe）；`ControlGroup` 回答 `Unsupported`（仅客户端）；`Armor` 已经可读。
- 视角：`Visible`（视角所属方的雾，按半透明雾的绘制方式、`FogOfWar` 下的当前视野，以及屏幕 GetVisualState `0x00703860` 处理伪装和传感器；`FogState::shows_objects_to` 现在是绘制计划、选择器和模块共享的唯一所有者）和 `Engage`（`EngageResult`：不带射程的 GetFireError、所选弹头对目标护甲的 Verses、InRange）。`Query.viewpoint` 可以是对象：`Engage` 为它读取，所属方视角属性为其所有者读取；过滤子句保留触发器所属方。对“派生、高代价”属性（`HIGH_COST_PROPERTIES`：`Engage`、`NearbyEnemyCount`、`TargetInRange`、`CanFireAtTarget`）的子句每个候选多花 `HIGH_CLAUSE_COST`（60）。
- 所属方：六种工厂的 `Factory.<Kind>.Type/Progress/Ready/Queued`，来自所属方槽位工厂，或对电脑所属方，来自第一个由建筑持有的工厂。
- 地格：`Zone.<MovementZone>`（MapClass::GetZoneID `0x0056D230`）、`Obstructed`（地格中有建筑，或有墙或不可通行覆盖物）。
- 桥（0.6.0）：对象属性 `OnBridge`（OnBridge `Object+0x8C`；低桥算地面，在上面读 0），地格属性 `BridgeDeck`（高桥桥面的结构位 `0x100` 读 1，未坍塌的普通低桥覆盖物读 2，否则 0；在 `src/sim/ext_modules/cells.rs`），以及绑定到地格的模块触发器的原版事件 31：坍塌逐格遍历桥段时，在地图自己的 CellTag 之后触发（`Simulation::dispatch_bridge_cell_tag_event`）。修复不触发事件。测试在 `src/headless_scenario/ext_module_tests/ext_modules_bridge_tests.rs`。
- 全局 `AutomationAllowed` 在大厅提供房间开关前读作 0。
- 超级武器：引用（第 46 位、所属方索引和 `[SuperWeaponTypes]` 索引）、`Type`、`Owner`、`Ready`、`ChargePercent`（写入运行原版动作 129），以及 `find` 作用域 8 `SuperWeapons` 在已授予的 Super 上，按所属方再按类型。


## 已完成（阶段 2a：RFC 0.0.21 缺口和单位控制点，RFC 0.0.22）

控制点计划的第 1、2 项：

- RFC 已承诺的缺口：模块触发器的原版 `SpiedBy`（2）和 `ThievedBy`（3）（仅模块触发；原生站点不会在 Tag 上触发它们）；已部署建筑、未部署单位、幸存者、乘员和 Ares 飞行员的 `Birth`；驻军在弹出和内部移除时的 `TransportExited`/`PassengerRemoved`（`value2` 为 1）；没有伤害提交的死亡上的 `FatalDamage`（每个 Strength 仍有剩余的 `record_the_kill` 终止调用者；出售不算死亡）；Techno 接收器入口的 `DamageIncoming`（preview）；Fly、Jumpjet 和 Rocket 上的 `SpeedMultiplier`（仅模块修饰器作用于其类型速度）；`Crushed` 和 `Detonated`（仅已发射的抛射体）。
- 控制点（`ext_modules::control`）：仅决策的 `FireAllowed`、`Retaliate`、`DestinationSet`、`CrushAllowed`、`HarvestCell`、`DeployAllowed`（preview，1044..1050，不含 1048）；投递的 `TargetChanged`、`Deployed`、`Promoted`、`ExperienceGained`、`Cloaked`、`Decloaked`。没有新的存档状态：每个决策在其提交点完成，每个事件在那里触发。
- `DeployAllowed` 在每次部署前询问：MCV 的（在放置测试之后）、简单部署者的开始，以及每个步兵的 Do_Action(Deploy)。Mission_Unload 在其强制 Do_Action 前询问；非强制请求（`deploy::infantry_request_deploy`：待处理部署、电脑自动部署、Approach 分支）会留一个注记，由第一个持有世界的调用者在调用后立即询问（待处理部署在运行其回调的停止返回后），因此单位的停止从不调用模块。拒绝会让 DeploysInto 单位排队 Guard，简单部署者或步兵的 Unload 以 Guard 结束而不部署，其他单位原地站立。取消部署不询问（RFC 4.5）。测试：Control Bench 的 `movement.DeployInfantry`、`movement.DeployMcv`、`movement.DeployAllowed`（直升机）。
- 维护者推迟：`MissionChanged`（1048，层级 `later`；没有触发点：任务转换由许多调用者写入，没有规则或帧效果）。`has_kind` 对它回答 0（`ext_modules_control_tests.rs`）。

## 已完成（Copilot 接口 `vera:copilot@1.0`）

- Copilot 模块是宿主选定以标准玩家身份运行的模块：本地玩家自己的 Copilot（`src/sim/ext_modules/player_proxy.rs`、`offline_async/player_worker.rs`），或策略为 `BotSeatPolicy::StandardPlayer` 的机器人席位。它经 `SimModule::load_copilot`（`World::Copilot`）加载，链接 `vera:sim@1.0` 的全部导入，外加 `vera:copilot@1.0` 的临时导入：`snapshot_capture`、`copilot_intents`、`async_submit`、`async_receipt` 和 `order_at`（`abi::COPILOT_IMPORTS`、`crates/wasm-ext/src/copilot_host.rs`）。
- 标准玩家身份的机器人席位还能读以下属性，其他模块没有这些属性（`abi::standard_only_property`）：科技类型的 `BuildCost`；对象的 `VisibleBombAttachment`；以己方单位为视点的 `find` 里的 `CanEnter`，即它可以用 25 号命令进入的己方载具；阵营的 `PerFactoryQueues`、`UsesPerFactoryQueues`；己方阵营的 `Factory.<Kind>.Exists`、`.Generation`、`.BalanceOwed`、`.Suspended`、`.OnHold`。己方建筑对所有 `Factory.<Kind>` 属性返回该建筑自己的队列，`.Waiting` 是只指定这座建筑的排队数，`NativeFactory.*` 是它的原生工厂，另有 `IsPrimaryFactory`。
- `rules.wasm`、`ui.wasm`、地图模块和普通机器人看不到这个接口：它们的模块若导入它就无法加载，它们的导入表也没有变化。
- 操作预算与其他模块相同。异步工作线程的一次调用最多使用 100 份机器人帧预算（`offline_async::CALL_BUDGET`），超过即停止。
- 离线时，玩家的 Copilot 可以下 0 至 3、6 和 21 号命令（部队）、9 和 11 号（生产）、12 号（放置）和 19 号（特殊能力），各自受玩家授予的权限限制。6 号命令等于替一个步兵或车辆按部署键，检查也与部署键相同：基地车会展开为建造厂。它不能让建筑或飞机里的单位出来。局域网里只有 0 号命令能通过。
- 异步工作线程的 `log` 写入日志文件（目标 `copilot`），每次调用最多 8 行、每行 160 个字符，不会出现在玩家的消息列表里。
- 离线时，玩家的 Copilot 和外部桥接需要玩家 `VERA.INI` 里的 `[VERA] AutomationAllowed=yes`。局域网改为由房间里每个玩家按 SHA-256 同意房主的模块，房间的“允许自动操作”以及其他所有模块都不受影响。第一次点开始后如果又改了房间选项，再点开始会重新发布审阅。
- 局域网对局中有其他玩家离开时，Copilot 在本局剩余时间内停用。已排队的一条移动命令仍会像普通玩家命令一样执行。
- 测试：`sandbox_tests.rs`（`only_a_copilot_guest_may_import_the_copilot_interface`）、`standard_reads_tests.rs`、`startup_handshake_tests.rs`、`lan_service/automation.rs`。

## 临时编号（开放问题 5）

- 属性 ID：第 7 节名称按首次出现顺序，重复合并（`vera20k_wasm_ext::PROPERTIES`）。
- 新事件从 1000 起按附录顺序，先 4.3 再 4.4 再 4.5：`TakeDamage` = 1000，`Killed` = 1004，`Fire` = 1005，`Birth` = 1011，`TransportEntered` = 1012，`PassengerAdded` = 1014，`HouseTransferred` = 1019，`Timer` = 1023，`SuperWeaponLaunched` = 1024，`Commanded` = 1016，`OrderRefused` = 1043；本地临时 `OrderSucceeded` = 1056（不是 RFC 100056；执行者命令保留 `Commanded` 而不触发它）；轮询 1026..1030（`PropertyPoll`、`HousePowerPoll`、`ModifierCountPoll`、`DistancePoll`、`VariablePoll`）；仅决策 1031..1036（`ProductionAllowed` 1031、`ProductionQueued` 1032、`Defeat` 1033、`CommandAllowed` 1034、`Launch` 1035、`ProjectileFrame` 1036）；单位级仅决策事件从 1060 起（`IdleMission` 1060，RFC 100060；`MissionStep` 1062，RFC 100062；`MoveFrame` 1063、`PathFound` 1064 和 `ApproachPoint` 1065，RFC 100063..100065；尚无 INI 名称）；`HarvestCell` 是 1049（RFC 100049），在每次矿石扫描中询问。原版事件保留 0..88。名称表：`crates/wasm-ext/abi/src/event_kinds.rs`。
- `Passable.<SpeedType>` 属性追加到 `PROPERTIES`（ID 173..180）。
- 所属方保留在第 47 位引用上：把它们放到共享创建计数器会重新编号每场游戏中的每个对象，无论有没有模块（原版状态哈希、存档、回放），并会破坏 SDK 的 `const fn House::from_index`。记录在 `HOUSE_REF_BIT`。
- 原子动作从 1000 起按附录 5.3 顺序（`ATOMIC_ACTIONS`）：`LaunchSuperWeapon` = 1001，`Remove` = 1004，`Kill` = 1005，`Damage` = 1006，`CreateObject` = 1008，`ClearTarget` = 1011，`AddMoney` = 1015，`SetOwner` = 1017，`SetVar` = 1024，`DetonateWarhead` = 1026，`EndFor` = 1030，`Log` = 1033，`Module` = 1036；原版动作保留编号 0..149。一个 wasm-ext 测试对照表检查触发器常量。
- TechnoType ID：规则对象注册表中的位置；Weapon/Warhead ID：规则武器/弹头注册表中的位置（武器按规则处理器顺序，弹头按 `[Warheads]` 顺序）（`RuleSet::weapon_index`/`warhead_index`）；Country ID：`CountryIdx`；TeamType ID：地图定义序号；超级武器 ID：`[SuperWeaponTypes]` 顺序；覆盖物 ID：覆盖物类型索引；路径点引用种类 3，全局引用种类 4。
- 引用：对象 = 实体 `stable_id`；所属方 = 第 47 位加所属方索引（RFC 希望所属方在共享创建计数器上）；超级武器 = 第 46 位加 `(house index << 16) | [SuperWeaponTypes] index`（同样原因；记录在 `SUPER_REF_BIT`）；触发器/修饰器 = 第 45 位加 `(frame << 16) | n`（`MODULE_HANDLE_BIT`，RFC 0001 0.5.1，脱离对象创建序号计数器以免旁观模块重排后续对象）；类型 `(1<<48)|(kind<<32)|id`；地格 `(2<<48)|(x<<16)|y`；全局 `4<<48`。
- `Command` 编号（附录 8.3）0..25，与 SDK 的 `Command` 列出的一致；`Order` 布局是 24 字节头（kind、count、target、value）加单位句柄。
- 修饰器和触发器句柄：来自模块句柄段（`MODULE_HANDLE_BIT`、`Simulation::allocate_module_handle`）的种类 0 句柄，不再取自对象的共享创建计数器。
- 变量 ID：从 1000 起，先 mod 模块的声明，再地图的，按声明顺序。


## 无模块时的开销（2026-11-24）

`sim-bench` release 构建，52857e028（任何扩展代码之前的引擎：没有 `wasm-ext`，相同的非扩展引擎提交）和 bad49319b（阶段 1、INI 注册、6i、浏览器 runtime），无模块，零售 Death.mmx，各 5 次交错运行。每个最终状态哈希都相同：遭遇战 9000 tick `9d2f3b9e068b45ec`，行军 20000 单位 150 tick `fc907cef24f6b40f`，对局 1800 tick `89503a631feffc5c`。平均帧时间，5 次的中位数（无 / 有扩展）：遭遇战 0.61 / 0.60 ms，行军 33.85 / 33.67 ms，对局 31.74 / 31.42 ms；主线程 CPU 同样（对局 22.05 / 21.74 ms）。机器有负载（load average 15 到 43），但运行是交错的。无模块时扩展只增加空检查：`module_claims`（空声明存储）、`module_listens`（空种类列表）在 `Commanded`、`OrderRefused`、驻军和其他模块事件之前，以及没有槽位时的席位预算循环。

## 阶段 1 剩余

- RFC 0.0.21 第 6i 节：模拟侧已实现（声明和原生 AI 门控、“mod AI”席位、`Commanded`/`OrderRefused`、命令表、读取属性、预算 500,000/100,000/`SeatBudget`、作为个人规则的 `[VERA] WasmBudget`、每个“mod AI”席位 8 MiB）。客户端侧（`SimEvent`、`AutomationAllowed`、客户端命令速率限制）随阶段 2 到来（见下）。剩余：大厅和启动器提供“mod AI”席位（`mod_ai_slots`）；随机地图的席位不会获得额外内存。

就本引擎对 RFC 表格拥有所有者的范围而言，阶段 1 已完成；剩下的列在残留中。playtest mod 发现的小后续：

- 读取所属方属性 `IsCivilian`（`ext_modules/mod.rs` 中的 `house_property`）。
- 一个不依赖 `core::fmt` 把数字转成文本的 SDK 辅助函数。
- 依赖构建的效果：`Unkillable` 和暴击修饰器只存在于 Phobos 构建；模块无法提前知道（在 RFC PR 上提出）。

在版本 1 之前（RFC “Process”）：阶段 3（带模块的真实任务、外部 modder、冻结），以及后续项（对等调用、`MissionChanged`）。

## 已完成（控制点、preview，RFC 0.0.23）

- `on_decide` 中的结果区（`crates/wasm-ext/abi/src/decide.rs` 的 `ResultArea`、`ProjectileSpec`、`PathSpec`、`ProjectileStep`；SDK 视图 `FireDecision`、`LaunchDecision`、`ProjectileFrameDecision`）。
- `Fire` 决策形式，射击计划：`src/sim/combat/fire_plan.rs`，在 `BulletClass::Fire`（`0x006FF014`）之前的 `world_fire::emit_admitted_fire` 中询问。
- `Launch` 和 `ProjectileFrame`、抛射体引用和属性（7.4）、每个抛射体的模块数据和路径：`src/sim/ext_state/projectiles.rs`；`ProjectileStore::reaches_candidate_step`、`src/sim/projectile.rs` 中的 `ModuleMotion`；从 `combat::projectile_delivery::admit_fired_bullet` 和 `Simulation::visit_logic_bullet` 询问。测试 `ext_modules_flight_tests.rs`。
- `FatalDamage` 决策形式，死亡计划：`src/sim/combat/death_plan.rs`，在 `world_receiver::handle_death` 入口读取；测试 `ext_modules_death_tests.rs`。第 6 位是 Ares 的 TiberiumRemains（引擎没有残骸对象）：死亡分支只按计划放置残骸（`Simulation::ares_leaves_tiberium_remains` 是其原生值）；其往返在 `death_plan.rs` 中测试（测试台没有 Ares 场景）。
- `IdleMission`：`src/sim/ext_state/unit_ai.rs`（`HarvestCell` 在 `control.rs`，其测试与 idle 一起）；6i 声明漏掉的电脑任务分支已门控（`claims.rs` 模块文档）；测试 `ext_modules_unit_ai_tests.rs`。
- `MissionStep`（MIS-S3..S6，preview），步兵和载具的 Guard、Sticky、Area Guard、Hunt 和 Attack 主体的结果：结果区中的 `MissionStepResult`（目标、目的地、要排队的任务、延迟），在主体之后、`MissionClass::AI` 的队列和计时器写入（`0x005B3060`）之前，于 `mission_handlers::dispatch_foot_mission` 中询问，并通过类 setter 在 `src/sim/ext_state/unit_ai.rs` 中应用。主体先完整运行，因此其场景抽取不变（列表 4.4）；它做的其他事（射击、部署、空闲时排队的任务）保留。没有存档状态。SDK `MissionStepDecision`；测试 `ext_modules_unit_ai_tests.rs`。
- 移动（第 6 步）：`MoveFrame`（结果 `MoveStep`）、`Push` 和 `SetFacing`（原子 1035、1045）在 `src/sim/ext_state/motion.rs`，从 `Simulation::process_active_locomotor`（`world/object_turn.rs`，FootClass::AI 的 Process 调用 `0x004DA877`）为没有进行中步骤的 Drive/Ship/Walk/Mech/Hover 移动者触发；push 会保存和哈希（`ExtModules::motions`，存档字段 `motions`）；模块移动激活时站立步兵保持唤醒（`world/idle_sleep.rs`）。`PathFound`（结果 `PathCell`）在 `src/sim/ext_state/paths.rs`，在 `movement/foot_path.rs` 的 `search_foot_path`（Find_Path `0x004D3920`，在 `0x004D3E82` 复制之前）询问；路径批次保持开启（决策在采用时，在 Foot 的回合）。SDK `MoveFrameDecision`、`PathFoundDecision`、`Action::push`、`Action::set_facing`。测试 `ext_modules_movement_tests.rs`。
- `ApproachPoint`（MOV-S18，preview，地格引用）：在 `src/sim/ext_state/paths.rs`（`approach_point_ask`），在 `movement/foot_approach.rs` 的 `approach_foot_target`（FootClass::Approach_Target `0x004D5690`）中，一旦环形搜索、CloseRange= 点或 Jumpjet 的第一个候选选定了地格（`0x004D689A`），在设置目的地之前询问。搜索及其点抽取先完整运行。接近在没有选定地格的情况下结束时不会询问。SDK `ApproachPointDecision`；测试 `ext_modules_movement_tests.rs`。
- `ROTMultiplier`（MOV-S14，preview），车体朝向的转向速率：`src/sim/ext_state/modifiers.rs`（`ModifierStore::apply_rot`、`Simulation::set_body_rot`）。事件驱动：当对象的修饰器变化（开始、替换、移除、到期、加载）以及引擎后来的类型速率写入（Ares 转换、Carryall 投放、Phobos 的磁电吊起与落地）时写入车体的 `FacingClass`；转向代码从不读取修饰器。属性保持期间原生字保存在修饰器存储中（存档字段 `native_rots`）并精确恢复。测试在 `ext_modules_movement_tests.rs`。

## 已完成（第一批之后的属性）

`src/sim/ext_modules/props.rs`（其模块文档列出每个属性的所有者）：

- 对象：`Cloaked`（CloakState 2）、`NearbyEnemyCount`（所有者在 `Sight=` 内的敌人）、`TargetInRange` 和 `CanFireAtTarget` 对 TarCom（`Simulation::target_check`：InRange 和带槽位 SelectWeapon 所选武器射程的 GetFireError）、`DoorOpen`（DoorClass 未关闭；战车工厂、大门、带 `Passengers=` 的载具）、`Animating`（BState Active）。三个搜索是“派生、高代价”（`HIGH_COST_PROPERTIES`）。
- 类型：TechnoType `Points`（`Points=`，解析到 `ObjectType::points`）、任何规则类型的 `Name` 和全局 `GameMode`（会话的多人模式类，其 `mpmodes` 段）作为字符串 ID；`get` 把文本加入字符串表（保存和哈希），过滤子句只查找已持有的。`Name` 在 `on_rules` 中也可读。
- TechnoType `Buildable`（视角：`production::buildable_by_player`）和 `find` 作用域 3 `Types`（TechnoTypes、Weapons、Warheads；通配符或一个类型；没有区域或所有者）。SDK `Find::types`、`TypeRef::any`。
- 测试：`ext_modules_drive_tests.rs`（GI 决斗的读取、战车工厂的门、名称、点数、`GameMode`、带 `Buildable` 的 `Types`）、`ext_modules_control_tests.rs`（伪装修饰器下的 `Cloaked`）。Control Bench 标记 `basics.type-name` .. `basics.door-open`。


## 已完成（阶段 2：客户端模块，RFC 0.0.24）

PR #5251（已合并）。mod 和地图的 `ui.wasm` 在表现侧以 `vera:client@1.0` 运行。

- 沙箱：`crates/wasm-ext/abi/src/client.rs`（`ClientHost`、`ClientEvent`、记录、种类）、`client_module.rs`（`ClientModule`：加载检查、`client_init`、`client_on_start`、投递区的 `client_on_events` 批次、`client_on_render(dt, alpha)`）、`client_host.rs`（20 个导入；两个世界共享的读取经 `host.rs` 的 `Reads`）。每个渲染帧一个预算，mod 的 `ui.wasm` 默认 500,000 次操作，地图的默认 100,000 次（`[VeraWasm] UIBudget`、`MapUIBudget`，与模拟预算一起在 `WasmPolicy` 中读取），每个渲染帧 1,024 个事件；`client_init` 和 `client_on_start` 各 5,000,000 次（参照模拟一次性调用的假设）。允许浮点；改写仍会规范化 NaN。`client_random` 是沙箱自己的 xorshift。
- 模拟（`src/sim/ext_modules/`）：`Command::ModuleMessage`（VERA 操作码 `0x34`，98 字节主体）经命令流进入 `on_message`（`messages.rs`：96 字节，每个来源每玩家每帧 2 条，15 帧内 16 条，观察者和已结束对局被丢弃，仅在任何等待时保存和哈希）；`send_notify` 和 `vera.notify`（`sections.rs`，FNV-1a ID，加载时冲突检查）；客户端发件箱（`client_outbox.rs`：通知和转发的 `SimEvent`，从不保存或哈希，保留最新 4,096 条）；来自房间规则的全局 `AutomationAllowed`（`HostRules`/`RulesSettings`，默认关闭）。
- 客户端读取：`sim::ext_modules::client_reads`（在 core crate 中，位于模拟自己的读取器旁边，它在可见性门后调用它们：`object_seen_by`、屏幕所示的伪装、仅盟友的 `seen` 属性、按房间的观察者）。应用重新导出它（`src/app/ui_modules/reads.rs`）。
- 应用（`src/app/ui_modules/`）：`mod.rs`（在 `MapUI=` 下加载 mod 和地图的模块，新加载和存档恢复都一样；渲染帧顺序；追赶跳过模块并欠下 `client_on_start`；故障禁用一个模块并带走其节点）、`host.rs`（导入路由）、`tree.rs`（节点在对局自己的 `Gui` 上，所有者按 RFC 10，名称、光标、指针路由、地图的 `[VeraUI]` 部分、按钮外观）、`paint.rs`（Panels 和 Overlay 层，图片按名称首次使用时加载）、`local.rs`（客户端动作、热键、选择、`Notify`/`SimEvent` 投递、命令和消息；回放拒绝两者）、`storage.rs`（`<settings>/wasm-storage/<key>/store.bin`，每秒最多写穿一次）。
- `veraui.ini`：类型 `Image`、`Bar`、`List`；没有 `Command` 的按钮；带 `Label` 的文本（`docs/en/interface-layout.md`）。
- SDK：`wasm-sdk/rust/vera20k-sdk/src/client.rs`、`notify.rs`；示例 `wasm-sdk/examples/rust/ui-reinforcements`（RFC 10 的往返）。
- 存档：布局 `CLIENT_MESSAGES` `0xF8E3612E`（`snapshot/migration.rs`）；旧世界没有等待消息，也不允许自动化。
- 已验证：往返 `ui_reinforcements_round_trip`（向一个 Rhino 发消息和一条通知；第二次购买被拒绝）；无模块的 `sim-bench` release 构建 60d988324 和此分支给出相同的最终哈希（遭遇战 9000 tick `9d2f3b9e068b45ec`，对局 1800 tick `89503a631feffc5c`）和相同的帧时间；混合中继房间（`tools/spawn/run.sh browser`、`BROWSERS=1`、`MOD=` 为 `wasm-sdk/examples/rust/ui-ping` mod，桌面构建 `--no-default-features --features wasm-net`）：每个玩家的 `ui.wasm` 自己发送消息，两台机器的 `rules.wasm` 都收到两条消息（各自记入其发送者），每个玩家只收到自己的 `Pong`，无不同步。

尚未完成：客户端模块的 `asset` 动词（`wasm-embed` 只写 `[VeraWasmRulesPack]`，`wasm-check` 只加载 `vera:sim` 模块，所以地图的 `[VeraWasmUIPack]` 没有工具）；在真实客户端查看绘制出的模块节点；`MapUI=no` 和房间开关“允许自动化”的大厅提示；`Decoration`、`MapMarker`、`ItemProgress`（`later`）。待评审的选择：每个网格一个 `ItemTooltips` 值（最后写入者胜）；`veraui.ini` 部分上的模块 `Art` 只显示 `veraui.ini` 命名的图片；文本按钮的悬停是四分之一阴影；借出的 tick 持有世界时模块调用跳过一个渲染帧（其发布帧没有对象）；SDK 中的 `Storage::read` 用 `Storage::len` 询问长度，而不是再读一次；地图文件自存档以来发生变化时，恢复会丢失其 `[VeraUI]` 部分（仅记录日志）。

## 已完成（战场视觉，RFC 0.2.0）

- `TintColor` 和 `TintIntensity` 修饰器（preview）：`ext_state/modifiers.rs`（`Stat::TintColor`、`Stat::TintIntensity`、`GameEntity::module_tint`）；颜色只接受 `0xRRGGBB` 的覆盖，强度只接受加法。帧记录捕获染色，`lighting::custom_tint` 把其 RGB565 字按位或进 Phobos 护盾和 AttachEffect 染色并加上强度，每个观察者相同。测试 `ext_modules_control_tests.rs`（`tint_modifiers_compose_into_the_module_tint`）和 `lighting_tint_tests.rs`。
- 带 `value2` 的 `AttachAnim` 和 `DetachAnim`（1046，preview）：`ext_state/held.rs` 保留每个循环动画（`hold_loops`）及其对象、来源和结束帧；模块阶段让恰好需要的动画存活（`maintain_ext_module_anims`）：时间到或对象离开游戏时销毁，对象在运输中或完全伪装时取下，之后或引擎销毁它时放回。随其他保留状态保存和哈希。SDK `attach_anim_for`/`detach_anim`、`attachAnim(.., frames)`/`detachAnim`。测试 `attach_anim_holds_for_its_frames_or_until_detached`。
- `DoorOpen` 写入（preview）：`ext_state/held.rs` 保留绘制出的门（`ext_module_door`）；战车工厂在其最后开启帧绘制 `DeployingAnim=` 门为开，否则不画（`instances::shp::factory_unload_art`），大门绘制其开启阶段（`building_art::gate_held_body_frame`）。门自己的状态、读取和运行不受影响。测试 `a_war_factory_reads_its_door`。
- `ImageOverride`（230，preview）：`ext_state/held.rs` 按对象保留绘制类型（保存，随保留状态哈希）；`write_image_override` 接受对象类别中不是建筑的 TechnoType。帧记录携带它（`module_image`）；`instances::units::drawn_model_id` 和 `instances::shp` 中的步兵 SHP 选择绘制它；SHP 图集覆盖以每种颜色加载它（`EntityAtlasCoverage`），单位图集接受体素（`admit_world_and_image_models`），带覆盖的变化对象会请求完整图集检查。步兵覆盖用对象自己的 `Sequence=` 绘制。测试 `image_override_takes_a_type_of_the_objects_category`。
- 状态模板（`client_status`，客户端导入 21，以及 `veraui.ini` 和地图中的 `[VeraStatus]`；`docs/en/wasm-modules/status-templates.md`）：`app/ui_modules/status.rs` 把它们解析成 `vera20k-gui` 状态模板（`Origin::External`），`app/ui_modules/field.rs` 在 `ui_overlays::module_status_anchor` 允许的对象上绘制它们，并在对象之后绘制战场层；`HideNative=` 从每个 `TechnoExtras` 清除原版的类别（`hide_families`）。数量来自帧记录（`StatusFacts`），变量按其 RFC 6e 可见性读取。测试在 `status.rs`。
- `Decoration`（8）和 `MapMarker`（9）节点（preview）：`app/ui_modules/tree.rs` 把它们保留为隐藏 GUI 节点，带 `Attached` 显示（句柄、所有者和移除与每个模块节点一样）；`app/ui_modules/field.rs` 在战场层绘制它们（图片、数字、标签、点、线和地面圆），标记绘制为雷达点（`MinimapRenderer::build_marker_dots_in_rect`）。装饰的 `Tint` 和 `HideAnchor` 作为局部外观进入帧记录（`SimHost::set_local_looks`、`frame::LocalLook`）：`lighting::custom_tint` 在 Phobos 染色之后折入染色，车体准入跳过隐藏车体（它仍可选择）。`Palette` 和 `Anim` 尚未绘制。测试 `decorations_and_markers_hold_their_display`。
- 在对局内检查中发现（BayOPigs，示例 `kill-stars`）：世界副本完全没有保留模块状态，因此从表现副本绘制的战场层找不到变量声明；`ExtModules` 的克隆现在保留它们（值仍属于模拟）。模板不提供 `Pips`（其与数量等长的行占整个份额，`vera20k-gui` 只给宿主）；带数量的 `Segments` 可以。`AtMost` 加入条件。


## 已完成（机器人座位，RFC 0.5.0）

RFC 0001 第 6j 节：每个电脑座位可以放一个机器人模块，不同作者的机器人可以在有人观战时互相对战。

- 机器人有自己的槽位 `ModuleSource::Bot(seat)`，排在 mod 和地图之后；它有自己的随机数流（种子标记 2 + 座位）、固定的每帧 500,000 次运算预算（`BOT_FRAME_BUDGET`）和 32 MiB 内存（`Limits::BOT`）。`PreparedExtModules::add_bot` 拒绝导出 `on_rules` 或声明 `vera.vars` 的机器人。机器人在 `install_scenario_ext_modules` 之前才加入（应用和无界面加载器都是），所以随机地图提前的规则加载不需要启动信息。
- 声明存储是机器人操控哪个阵营的唯一所有者：`HouseClaim::bot_seat` 和 `by_bot`，以及 `DomainClaims::bot_house`。`seat_bot_houses` 在开局时把四个位全部交给这个阵营；无法安排的座位会返回一条通知，开局时作为 `ExtModuleNotice` 发布。机器人只能认领自己的阵营，其他模块不能认领机器人的阵营。
- 宿主里的权限：机器人可以读取一切；`order` 只能给自己的阵营；`set` 只允许自己阵营的 `ControlDomains`、`IgnorePrerequisites` 和 `InstantProduction`，自己对象的 `Mission` 和自己触发器的 `Enabled`；`action` 只允许对自己阵营的 `AddMoney`；`trigger_create` 只允许不带决策键的 `Module` 动作；触发器相关调用只能用于自己的触发器；其他 `action`、`modify`、`unmodify`、`var_set`、`rules_set`、`ini_register` 和 `send_notify` 返回 `Refused`。`order_mission` 拒绝其他模块给机器人对象设置任务；`queue_order` 拒绝其他模块给机器人的阵营下指令。
- 停止的机器人和其他模块一样释放它的声明（`ExtModules::retire_source`），原生 AI 在同一帧接管它的阵营：模块阶段在阵营和对象 AI 之前运行（RFC 0.5.3）。阵营保留 `HouseClaim::bot_seat`，所以其他模块不能认领它或给它下指令。每个模块阶段结束时，对没有模块认领 `Production` 的停止机器人的阵营，凡是产品不是指挥官订购的阵营队列都被放弃并退款（`clear_stopped_bot_house_queues`、`production::abandon_uncommanded_house_queues`）：VERA AI 指挥官只交付自己订单的产品（`PendingObject::commander_order`），否则会被它们卡住。停止原因和显示的日志行会标明它的文件和座位。
- 机器人的阵营按玩家的经济规则玩（RFC 0.6.1，`RulePolicy::bot_seat_player_economy`）：`HouseState::bot_seat` 由声明得出（`sync_module_seats` 中的 `Houses::mark_bot_seats`，读档时重新得出），关掉 `AIVirtualPurifiers=`（`effective_purifier_count`）、`MultiplayerAICM=` 赠款（`apply_skirmish_ai_opening_credits`）、`CompEasyBonus=` 上调和电脑的难度行（`populate_launch_houses`、`play_player_difficulty_row`）、全额出售退款（`type_refund`）、Ares 的现金入账和训练器的电脑收入百分比，并统一玩家的占领保留、伪装侦测、建造上限、箱子和维修规则。更早的存档和回放不带这个标志，保留电脑的经济规则；没有机器人的对局玩法和哈希都不变，机器人的阵营在哈希里多一个 `house-bot-player-economy-v1`。
- 机器人持有 `Forces` 时，单位会像玩家强制攻击时一样保留己方或盟友目标（RFC 0.6.9）。交还 `Forces` 后恢复原有规则。地图和模组模块认领的阵营沿用原有规则。此改动不新增模拟状态。测试见 `a_bot_seat_attacks_its_own_and_its_allys_units`。
- 状态哈希包含每个机器人的代码摘要（`Slot::code_digest`，由模块字节得出，不存档）；没有机器人的对局哈希与以前相同。存档保存 `SavedSlot::name` 和声明（存档布局 `0xDFF2CD6E`，带迁移和冻结存档 `bot-seats-05756bb86.sav`）。回放在蓝图里记录 `bot_seats`。
- 启动：`SkirmishLaunchSession::bot_seats`（文件名和 SHA-256，只通过 `set_bot_seats` 写入，为空时不出现在 JSON 里）。`bot_files::read_verified` 读取设置文件夹的 `Bots`（浏览器中是 `import_bot_file` 填充的 `/bots`）并核对摘要。`spawn.ini` 的 `[HouseBots]` 与 `[HouseBotDigests]`（带 `[Relay] Room` 时按房间的 `bot_seats`，见 `SpawnRoom::apply`）；`--probe` 的 `house_bots` 和 `bots`；遭遇战的电脑行列出 `BotChoices`；`vera20k-play --bot`；`sim-bench --bot`（每个座位一份报告：停止、操作数、域和对自己阵营的帮助）；`tools/spawn` 的 `BOTS=`。
- 测试：`ext_modules_bot_tests.rs`（零售对战中两个机器人上座、各种拒绝、存档读档、陷入陷阱的机器人；普通、冷酷和 VERA AI 座位上停止的机器人由原生 AI 接管；普通和冷酷机器人座位与原生电脑同场时按玩家的经济规则玩，读档后和更早的启动信息也验证）、`bot_seats_take_the_players_*` 和 `bot_seats_keep_the_players_*`（`scenario_vera_ai_retail_tests.rs`）、`spawn_ini_tests.rs` 的 `house_bots_seat_a_bot_with_its_digest`、探测的键列表。文档：RFC 6j、[机器人教程](bot-tutorial.md)、两份 SDK 参考的“机器人”一节、`spawn.md`。

## 已完成（类型转换的 Phobos 部分，RFC 0.6.11）

- 启用 Phobos 时，`convert_techno_type`（`src/sim/game_entity/type_conversion.rs`）最后更新奴隶（`convert_slave_manager`）、子机池（`convert_spawn_manager`）和类型自带的 AttachEffect（`convert_phobos_attach_effects`），对所有类型转换生效。
- 待办：心灵控制、超时空和空袭管理器，以及寄生、运动器目标、炸弹探测和移动音效仍沿用旧类型。

## 已完成（读取机器人座位，RFC 0.6.10）

- 所属方属性 `BotStatus`、`BotSeat`、`BotFile`、`BotDigest`、`BotFrameOps`（243..247）追加到 `PROPERTIES`（`crates/wasm-ext/abi/src/lib.rs`），没有新增导入或布局；由 `src/sim/ext_modules/bots.rs` 从声明表的座位（`DomainClaims::bot_seat`，`src/sim/ext_state/claims.rs`）和座位的槽位读取。调用期间槽位不在列表里，所以 `with_ext_module` 在此期间把调用中机器人的信息放在 `ExtRuntime::calling`（`bots::CallingBot`）；机器人能读自己的座位，它的调用引发的决策也能读。两个字符串属性走 `property_text`（`src/sim/ext_modules/props.rs`）。所属方的 `Difficulty` 由 `HouseState::difficulty` 换算为 0 简单、1 普通、2 困难。客户端读取：`Difficulty` 公开，`Bot*` 列入 `SIM_HOUSE`（`src/sim/ext_modules/client_reads.rs`）。
- 测试：`houses_tell_which_bot_plays_them`（`ext_modules_bot_tests.rs`：机器人在自己的调用中读自己的座位，另一个机器人的等待、运行和停止，原生电脑，`find` 子句，存档）和 `house_difficulty_is_public_and_bot_properties_are_the_simulations`（`client_reads_tests.rs`）。
- 所属方 `Difficulty` 按控制者换算原生难度行：电脑按"最难在前"，玩家控制的所属方按战役菜单行（`HouseState::is_controlled_by_human`）。`Slot::name` 改为 `Arc<str>`，调用期间借给 `CallingBot` 不用复制；状态哈希覆盖代码摘要、文件名和上一次完成的帧的运算次数（`hash_slots`）。
- 待办：两个 SDK 中这五个属性的具名常量（wasm-sdk 仓库；在那之前可用 `Prop::named` 按名字查找）；客户端读取 `Bot*`（展示副本里没有槽位和声明），不过模拟模块读过 `BotFile` 或 `BotDigest` 之后，客户端可以用 `client_name_of(String, id)` 在共享字符串表里找到这些文本，和表里其他字符串一样。

## 已完成（战斗控制，RFC 0.6.14）

- 事件 `HitByWarhead`（1001）、`HitTarget`（1007）、`ProjectileIncoming`（1009）；`TargetChanged`（1008）的决策形式，在 `apply_target`（`src/sim/mission/concrete_effects.rs`）中经 `target_changed_ask`（`src/sim/ext_state/control.rs`）询问。
- 动作 `CreateProjectile`、`DetonateProjectile`、`RemoveProjectile`（1027..1029），`find` 范围 9 `Projectiles`，抛射体的 `Target` 可写。
- 修饰器 `PrimaryWeapon`、`SecondaryWeapon`（每个按对象读取武器的地方都经过 `combat_weapon::own_weapon`）、`DisableTargeting`、`Selectable`、`IgnoreOrders`（`obeying_actors`，拒绝原因 `IgnoresOrders`）、`Targetable`，以及新增的 `TurretIdleFacing`（248）和 `TurretTurnLimit`（249）；`TurretFacing` 可写。
- 仍未解决：替换的武器不会创建管理器（心灵控制、超时空抹除、寄生、子机、空袭），对象自己没有时该功能不起作用；正在执行的计划路径的后续各段、清除集结点和 Ares 的战壕转移不理会 `IgnoreOrders`；同类免疫的 EMP 判断和 Ares 的光棱转发读类型的武器；引擎直接写目标和并行索敌不询问 `TargetChanged`；不经抛射体的伤害不引发 `HitTarget`。
- 测试：`ext_modules_combat_api_tests.rs`。

## 残留

- MCV 上的 `Deployed` 和 `DeployAllowed`，以及其建造场和建筑幸存者的 `Birth`，没有引擎测试（决斗场景的 MCV 不部署；幸存者判定是随机抽取）；Control Bench 在一场战役中覆盖它们（`movement.DeployMcv`、`movement.BirthYard`、`movement.BirthSurvivor`）。载具乘员的 `Birth` 两者都未测试。
- 停止模块的通知已翻译（`VERA:ModuleStopped`），但其中的故障原因只有英文。
- 未触发的事件：原版 0、24、33、51、53、54、59，Ares 87、88；4.3 的 `SpawnFire`、`HouseTransfer`、`ProductionCancelled`、`MissionChanged`（原因在 `events.rs` 和 `control.rs`）。`Birth` 漏掉空降、生成飞机、箱子单位和初始对象；非离开式货物移除和 Ares 的战壕穿越不触发乘客事件；`TargetChanged` 漏掉新对象的初始目标；`DeployAllowed`/`Deployed` 漏掉简单部署者之外的 Ares 部署时转换分支；`CrushAllowed` 不被 Can_Enter_Cell 的碾压代码询问（碾压者仍会开进去）；`DamageIncoming` 不预检查 Ares 等级免疫、CanTargetHouse、TypeImmune、掩体或传送门；类型绑定计时器到期时扫描每个对象，类型绑定轮询遍历 ID，只读取到期阶段的类型；只有武器/抛射体绑定的 `Timer` 从不触发。
- 决策：决策触发器不能带立即动作；`ProductionAllowed` 不能撤销 CanBuild 自己的拒绝，也会询问 Neutral/Special；`CommandAllowed` 对没有 8.3 编号或执行者的命令、以及 AI 自己的任务不询问；嵌套决策没有合并规则文本。
- 移动：`MoveFrame` 和 `Push` 只覆盖 Drive、Ship、Walk、Mech 和 Hover（不覆盖 Fly、Jumpjet、Rocket、Tunnel、Teleport、被运输、跃迁或火车对象），并等待进行中的原生步骤结束；模块步骤只检查终点地格，把 Can_Enter 的碾压和交通代码视为阻挡，从不离开桥面，并保留步兵的子格位置；被取走的帧会跳过原生 Process 自己的抽取（Walk 的子格选择）；第一个 `MoveFrame` 决策者出现时睡着的站立步兵，从其下一个完整回合开始询问；Scatter 的立即 Walk Process 可能在一帧内询问两次。`ROTMultiplier` 只缩放车体（PrimaryFacing）：不缩放炮塔（其速率由 `Facing_Update` 每次瞄准时按 `ROT=` 重写），也不缩放 Fly 的转向（SecondaryFacing）、Hover 的操舵朝向、Jumpjet 的飞行朝向或 Walk 的对齐车体；Carryall 复制到货物上的速率在运输期间被修饰器变化覆盖。`Push` 不会把单位弹到空中。`PathFound` 只回答路线的第一个窗口，不询问火车排队延伸或带管道步骤的路线，并在 Foot 被抬起时询问（Mark0）。
- 不支持的动作：`RemovePassenger`、队伍动作；所属方修饰器（`PowerOutage`）；需要活动触发器的原版动作（3、6、9、13、36..38、52、74、75、81、91、111、113、119..124、126、130，Ares 146、147），声音 ID（19、98、99），40、15、39、49、50。暴击和 `Unkillable` 修饰器只存在于 Phobos 构建，其所有者也是。`ROFMultiplier.ApplyOnCurrentTimer` 未应用；`Cloakable` 的 Override 0 不会移除类型自己的 `Cloakable=`。定时转换进入状态哈希，不进入 MP 校验和。
- 未读取的属性：`Team`/`Tag` 值（队伍和标签没有种类 0 句柄：队伍按自己的计数器编号，标签是标签存储索引，句柄会改变存档布局）、所属方的 `Name`（玩家名不是模拟状态）、`ControlGroup`（仅客户端：本地玩家的编组会让模拟不同步）、伪装成地形的 Mirage 的 `DisguiseType`（地形类型没有名称种类）、所属方的 `IsCivilian`（回答 `Unsupported`，所以其上的子句不匹配任何东西；由 `wasm-sdk/examples/rust/veteran-fury` 发现）；`Animating` 不可写，且只对导弹发射井的发射读作 1（美术 `AnimActive=` 未绑定）；`DoorOpen` 写入只保持绘制出的门；`lookup(Armor)`、`lookup(Sound)`；`Passable` 忽略对象和覆盖物；`PropertyPoll` 没有视角读取。
- `Health` 写入 0 或更少回答 `Refused`；`Ammo` 写入会重启正在运行的装填时钟；`AddExperience` 使用基础 Cost。
- 修饰器钳制到 `[0, 32768]`（护甲至少 2^-16）；`Override` 也会替换 Phobos 乘积。
- 规则阶段：`random` 写入 0 并返回 `Ok`；`on_rules` 中对类型引用的 `set` 回答 `Unsupported`；合并规则文本随每个模块存档保存；`MapUI` 不保存；大厅既不比较 `on_rules` 结果，也不比较 `Api=`。
- 命令：没有接收器因资金拒绝（没有 `CannotAfford`）；`EjectBunker` 回答 `Unsupported`；`Enter` 跳过进入点击的 What_Action 行（它们读取本地玩家的控制视图）；原生 AI 下达任务时不带命令，所以其单位不触发 `Commanded`；被收窄的集结点 `CommandAllowed` 仍会在每个被点名的生产者上触发 `Commanded`；玩家的 SUSPEND、移动 PLACE 和墙出售拒绝携带 `id` -1；计划模式之外携带 NavComAux 的 MEGAMISSION 记录、计划路径自己各段的派发和路点删除、以及 Ares 付费两阶段超级武器命令都不触发结果事件（每一段仍按它自己的命令询问 `CommandAllowed`）；模块计划的路径在模块停止后仍留在单位上，直到单位收到别的指令。
- INI：声音只接受数字；地图 `Wasm.Tags` 警告是对局提示，不是大厅警告；每个触发器的一个模块 `Wasm:` 动作。
- 6i 读取：`Engage` 使用目标类型自己的护甲（没有 `TargetArmor`），瞬时的 GetFireError 回答（Rearm、Facing、Moving、Busy 等）在射程内读作 `Ok`，可能掩盖后来的 Illegal 检查；`Visible` 对每个客户端使用 `FogOfWar` 下的当前视野，并把隧道单位的涟漪算作可见；`Zone.<MovementZone>` 读取桥面下的地面区域；`Obstructed` 忽略树和单位；有两种同类工厂的电脑所属方报告先建的那座；大多数充能时间下 `ChargePercent` 50 读作 49（SetPercentage 的 f32 0.01）。Rust SDK 还没有作用域 8 或对象视角的 `Find` 辅助函数（直接设置 `Query` 字段）。
- 两个类别共享的类型名解析到第一个。带区域、类型或所有者的所属方查询回答 `Unsupported`。
- Rust SDK 的投递区固定在地址 8（9 条记录）；每个模块一个 `named_actions!` 和一个 `vars!`。
- 调用深度只计参数和声明局部变量，不计操作数栈高度：表达式栈很深且递归很深的函数，可能在 8,192 槽限制之前耗尽引擎自己的栈（Wasmtime 的 512 KiB、浏览器 worker 的栈）；模块随后只在那台机器上以“call stack exhausted”停止。
- 浏览器：速度只在 Chrome 中测量（不是 Firefox、Safari 或慢设备）；陷阱文本因浏览器而异（只有“stopped”进入状态哈希）；Chrome 拒绝在主线程同步编译超过 8 MB 的模块，所以接近 8 MB 输入限制的改写模块在那里加载失败。
- 机器人座位（RFC 0.5.0）：VERA 的局域网和在线房间还不提供机器人座位（房间选项里没有）。机器人的日志行和所有模块共用每帧显示的行数上限。多个机器人就是多个模块的预算，没有按 20,000 单位的基准测量过。引擎不会隐藏机器人的阵营看不到的东西。遭遇战设置把机器人那一行记成普通。

## 验证命令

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

上次运行（合并 EncoreAlpha 的评审改动 `4b4ed4243` 和 upstream main 之后，HEAD `fc78b8e90`）：wasm-ext 21/21；带 `sim::trigger_runtime::` 的 `sim::ext_modules::` 通过 395，忽略 5，六个 Rust 示例全部运行；`rules::`、`assets::`、`headless_scenario::`、`sim::attach_effect::`、`sim::capture_manager::`、`sim::combat::`、`sim::crates::`、`sim::passenger::`、`sim::production::`、`sim::team_script_vm::`、`sim::world::`、`sim::movement::` 通过 5086，忽略 173，2 个仅本机失败（中文零售 CSF；没有未分层零售 `ini/`）；客户端检查、wasm32 检查和 `group_tests check` 通过。

此后（HEAD `6e8124e67`）：`playtest_modules_keep_running` 用四个 playtest mod 通过。一个 `--profile fast` 客户端在零售遭遇战中通过应用加载器加载了 mod 模块：模块运行、写入聊天列表并支付资金；`veteran-fury` 的波次因 `IsCivilian` 失败，直到模块停止使用它。其他三个 mod 只在无头测试中运行过。
