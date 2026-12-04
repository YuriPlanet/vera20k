---
layout: default
title: "VSCR — VERA Script 语言设计草案（RFC 0002 草案，尚未提交）"
lang: zh-CN
---

# VSCR — VERA Script 语言设计草案（RFC 0002 草案，尚未提交）

状态：草案（未提交、未推送，尚不是 RFC）。范围：一门纯文本、零编译、由引擎解释执行的 mod 脚本语言，和 wasm 模块共用同一套 host 语义。

## 1. 定位

VSCR 是给"改一点规则、对事件做反应"的 mod 用的：作者写一个 `.vscr` 文本文件，放进 mod 或地图，游戏加载时解析、静态检查，事件到了由引擎解释执行。它不追求运行任意算法。

**做**：事件响应、条件判断、决策钩子（伤害/生产许可等）、调用引擎既有动作（核弹、空投、增援、任务指令）、读写每对象/全局脚本状态。

**不做**（v1 明确排除）：动态内存分配、数组与列表、闭包、递归、浮点、文件/网络/时钟访问、规则表热改写、每帧全对象遍历、返回列表的查询。

理由：这些要么破坏确定性/存档，要么在 20k 单位下把帧预算吃光（见 §13 与 RFC 0001 的预算测量）。需要重算法的 mod 走 wasm 模块。

## 2. 文件与加载

- 扩展名 `.vscr`，UTF-8，LF 或 CRLF 均可；`//` 行注释，`/* */` 块注释。
- 首行声明：`script "First Shot Nuke" version 1`。`version` 是语言版本，不是 mod 版本；不认识的语言版本直接拒绝加载并说明。
- 单文件上限 256 KB；一局最多 16 个脚本文件。
- 作用域分层：mod 的脚本先加载，地图的脚本后加载。同名 handler 跨文件允许，全部按加载顺序执行；同一文件内重名是加载错误。
- 路径解析限制在 mod 根 / 地图目录内，拒绝 `..` 与绝对路径。

绑定写在 INI（随 processed rules 分层读取，与 Ares/NPatch 键同一条路径）：

```ini
[VeraScript]
File=scripts/nuke_on_first_shot.vscr
Stride=15
Budget=100000
```

地图也可写同名段，`File=` 相对地图目录；`Stride=` 覆盖 `OnFrame` 的步长，`Budget=` 覆盖单回调步数预算。

## 3. 类型

| 类型 | 表示 | 语义 |
|---|---|---|
| `int` | i64 | 二进制补码，溢出按回绕（确定、不 panic） |
| `Fixed` | `SimFixed`（I16F16，见 `util::fixed_math`） | 仿真定点；乘除用该模块的既有封装与舍入，溢出饱和 |
| `bool` | 1 位 | `true` / `false` |
| `Unit` `House` `Cell` `Type` `Weapon` | 带代数（generation）的 i64 句柄 | 可为 `null`；比较只用 `==`/`!=` |
| `string` | 符号表索引 | 只作名字与提示文本，不参与运算、不拼接 |

- 字面量：`int` 十进制或 `0x` 十六进制；`Fixed` 必须带 `f` 后缀且是精确十进制（`1.5f` 经 `SimFixed::lit` 解析），**不接受科学计数法**，避免解析差异。
- 转换只有显式：`Fixed(i)`、`Int(f)`（向零截断）、`Bool(i)`（非零为真）。
- 没有数组、结构体、字符串拼接；需要"多个槽"就用具名全局/每对象标志（§9），槽数有上限。
- 句柄读取规则：`Alive(u)` / `Exists(u)` 永远安全；对 `null` 或已消失对象的其他读取是运行时故障（§12），不允许静默返回 0。

## 4. 词法

```
ident      := [A-Za-z_][A-Za-z0-9_]*
int_lit    := dec | "0x" hex
fixed_lit  := dec "." dec "f"
string_lit := '"' (任何非引号字符，允许 \\" 与 \\\\ 转义) '"'
keyword    := script | version | void | decide | if | else | for | in | while
            | return | break | continue | true | false | null | int | Fixed
            | bool | Unit | House | Cell | Type | Weapon
```

语言标识符区分大小写；引擎名字（类型 ID、INI 键、段名）按 ASCII 大小写不敏感折叠，与 gamemd 的 INI 处理一致。

## 5. 表达式

优先级由低到高：`||`、`&&`、`== != < <= > >=`、`+ -`、`* / %`、一元 `! -`、调用/成员。

- `&&`、`||` 短路；条件必须是 `bool`。
- 整数除法/取模向零截断；除数为 0 是运行时故障。
- 无隐式类型转换：`int + Fixed` 是静态类型错误。
- 只有内建函数调用，没有用户函数（也就没有递归/调用图问题）。多段逻辑用多个 handler 表达。

## 6. 语句

```
stmt := decl | assign | call ";" | if | for | while | return | break | continue | block
decl := Type ident "=" expr ";"
assign := ident "=" expr ";" | ident ("+=" | "-=") expr ";"
if := "if" "(" expr ")" block ("else" (if | block))?
for := "for" ident "in" expr ".." expr block
while := "while" "(" expr ")" block
block := "{" stmt* "}"
```

- 变量必须在声明处初始化，块作用域。
- `for` 的上下界各求值一次，`step` 恒为 1；循环体按步数计费。
- `while` 没有静态上限，靠预算兜底；死循环 → 该脚本停用（§12），比赛继续。
- `return` 在 `void` handler 里不带值；在 `decide` handler 里必须带值，且所有路径都要有返回值（静态检查）。

## 7. Handler 与事件表（v1 十个点）

每个 handler 的名字固定、签名固定；写了未实现的名字 → 加载错误并列出可用名字（不做静默忽略）。所有 handler 在同一脚本内按声明顺序注册，跨脚本按加载顺序。

| Handler | 参数 | 调用点 | 备注 |
|---|---|---|---|
| `OnScenarioStart` | — | 场景载入后、第一帧前 | 初始化全局/标志 |
| `OnFrame` | — | 模块相位末尾，每 `Stride` 帧 | 默认 15（1 秒）；只做与"本帧相关对象"有关的事 |
| `OnWeaponFire` | `Unit firer, Unit target, Type weapon` | 开火提交后 | 结果已生效 |
| `OnDamage` | `Unit victim, int amount, Unit attacker` | 伤害提交后 | 只读通报 |
| `decide int OnTakeDamage` | `Unit victim, int amount, Unit attacker, Type warhead` | 伤害提交前，同步 | 返回最终扣血，夹在 `0..2*amount` |
| `OnObjectDied` | `Unit victim, Unit killer` | 死亡提交后 | `killer` 可为 `null` |
| `OnBuilt` | `Unit building, House owner` | 建筑完成提交后 | |
| `OnUnitComplete` | `Unit unit, House owner` | 单位出厂提交后 | |
| `decide bool OnProductionAllowed` | `House house, Type type` | 生产许可判定，同步 | `false` 即拒绝，引擎照常回绝并记账 |
| `OnSuperWeaponReady` | `House house, Type sw` | 超武就绪提交后 | |

时序规则（与 wasm 模块一致，避免以后两套语义打架）：

- `decide` 类 handler 只在引擎提交点同步调用，不排队、不重入，顺序按对象 creation serial。
- 普通事件在提交点写入脚本队列，下一帧模块相位开头按入队顺序投递；同一帧内不再回调，避免重入顺序依赖。
- 模块相位位置：`advance_master_frame` 的 Triggers 步末尾（地图触发器轮询之后、shroud/teams/object turns/factories/houses 之前），与 RFC 0001 §5 相同槽位。

后续版本再加 `TargetChanged`、`FireAllowed`、`Retaliate`、`DeployAllowed`、`Promoted`、`Cloaked` 等；每加一个点必须在表里写清调用点与可做的动作。

## 8. Host 函数（v1 清单）

命名空间用 `Owner.Verb` 形式，全部为内建函数，不接受用户定义同名。

**Unit**：`Alive(u)`, `Health(u)`, `MaxHealth(u)`, `SetHealth(u, n)`, `TypeOf(u)`, `HouseOf(u)`, `CellOf(u)`, `Mission(u)`, `SetMission(u, mission)`, `IsOnMap(u)`, `Veterancy(u)`

**House**：`Owner(h)`, `IsPlayer(h)`, `Credits(h)`, `SetCredits(h, n)`（有上下限钳制）, `CountUnits(h, Type)`, `Defeat(h)`, `IsDefeated(h)`

**Type**：`Type("E1")`（不存在返回 `null`）, `Cost(Type)`, `TechLevel(Type)`, `IsBuilding(Type)`, `IsInfantry(Type)`

**Cell**：`Cell(x, y)`, `X(c)`, `Y(c)`, `Distance(a, b)`（返回 `Fixed`）, `CellOf(u)`

**World**：`NearestUnit(c, Type, range)`（同距按 creation serial 取小，唯一结果）, `NearestEnemy(h, c, range)`, `Frame()`（当前帧号，`int`）

**Random**：`Random(lo, hi)`（`int`，闭区间）

**Action**：`Nuke(h, c)`, `Spawn(Type, h, c)`, `Reinforce(h, Type, n)`, `Notify(h, "text")`

**State**：`Global("name")`, `SetGlobal("name", n)`, `Flag(u, "name")`, `SetFlag(u, "name", n)`, `ClearFlag(u, "name")`

**Rules**（只读，v1 仅这几项）：`RuleInt("General", "SomeKey")` 未实现前不开放；v1 先不给规则读接口，避免半套语义。

约束：

- 任何返回集合的查询都不提供；要给"全部单位"做统计就用 `CountUnits` 这类引擎侧聚合。
- 未列出的 host 名字在加载期即报错，不做运行时兜底。
- 每个 host 调用除步数外另计"工作量"（扫描对象按个数计），与 wasm 的计费口径一致，防止用一次调用绕过预算。

## 9. 状态模型

- 脚本全局：`Global`/`SetGlobal`，键为符号名，值为 `int`。每脚本上限 64 个键，值 64 位。
- 每对象标志：`Flag`/`SetFlag`，键符号名 + `int` 值；只允许挂在 `Unit`/`House` 上，每个脚本每对象上限 16 个键。
- 定时器/队列：只有引擎侧的待投递队列与 `Stride` 计数，脚本不能自建时钟。
- 所有状态进入存档、state hash 与联机校验（§10）。

## 10. 存档与联机

存档新增一段脚本状态：

```
ScriptState {
    slots: [ { name, version, bytes_hash, globals, flags, pending_queue, stride_phase, budget_used, disabled } ]
}
```

- 存档只存 `bytes_hash`，不存脚本文本；载入时重新读取 mod/地图里的文件并比对哈希。不一致 → 拒绝载入并指名（"脚本 scripts/x.vscr 已变更：期望 A，实际 B"），不做"部分加载"。
- 新增 wire 字段，旧布局一律补空脚本状态迁移（开关为"无脚本"），与 NPatch 那次 `npatch_inputs` 的做法一致。
- 多人大厅：脚本槽的 `(name, version, bytes_hash)` 进 `multiplayer_rules_digest`，并在 `app::rules_parts` 里给出玩家可读的条目名（"脚本不一致：nuke.vscr 版本 2 ≠ 3"）；`src/lib/rulesDiff.ts` 加对应文案。不一致就拒绝开局，不卡住。

## 11. 预算与执行

- 单回调步数预算默认 `100000` 步（可配），每帧总预算 `1000000` 步；两个数都在测量后冻结，写进文档而不是散落在代码里。
- 计费：语句 1 步、表达式节点 1 步、host 调用按工作量附加（属性读 1、单对象扫描每对象 1、聚合按返回规模）。
- 超预算处理：本次回调**推迟一次**到下一帧；若下一帧仍超 → 丢弃该回调并记日志，脚本不停用。`decide` 类超预算 → 返回"不改变"的默认值（`OnTakeDamage` 返回原值，`OnProductionAllowed` 返回 `true`），保证引擎继续。
- 每帧最多投递 `4096` 条记录；队列满则丢弃最旧并由 `Notify` 告知房主（仅单机/主机）。

## 12. 错误处理

- 载入期：文件名、行、列、错误码、可读信息；一次报出全部错误（不因第一个错误停下），最多 32 条。加载失败的脚本不参与本局，游戏内提示"脚本 X 加载失败，已跳过"。
- 运行期：类型错误不可能出现（静态检查过）；`null` 解引用、除零、越界句柄、超预算 → 该脚本停用，已产生的效果不回滚，游戏内提示一次并写日志。永不 panic、不中断比赛。
- 所有外部数据（INI 值、地图段、文件）在出口钳制：`Budget` 夹在 `[1000, 1000000]`，`Stride` 夹在 `[1, 450]`，超大/负数一律退回默认并记日志。

## 13. 确定性

- 整数回绕、`Fixed` 饱和与 `util::fixed_math` 的舍入规则在本文档冻结；跨平台只依赖这些规则，不使用任何 `f32/f64`。
- 顺序：脚本加载顺序 → 同文件声明顺序 → 队列 FIFO；跨对象事件按 creation serial；查询按 `(距离, creation serial)` 破平。
- 随机：`Random` 从 `(scenario seed, script slot, frame, handler, 调用序号)` 派生的独立子流取值，域标签与原生、wasm 流分离；不调用 `Random` 的脚本对原生随机序列零影响。
- 不读墙钟、不读环境变量、不依赖 `HashMap` 迭代顺序；宿主扫描走索引而非哈希遍历。

## 14. 与 wasm 的关系

- 共用：事件点、host 语义（属性/动作/修饰器/预算口径）、存档位、联机 digest 条目。
- 不共用：执行方式（解释 vs 沙箱字节码）、作者工具链、性能上限。
- 产品层面可以只发 vscr；wasm 若以后接入，是给同一张 host 表加第二个执行后端，而不是第二套规则。这样"能不能代替 wasm"就退化成"要不要保留重算法模块"，不会变成两套语义互相漂移。

## 15. 工具

- `vscrc`（`src/bin/` 下的检查器）：`--check <file>` 解析+静态检查并打印诊断；`--hooks` 列出本版本可用 handler 与 host 函数；`--hash` 打印脚本哈希。CI 不需要新工作流，检查器跑在现有 Rust 测试里。
- TextMate 语法文件（`.vscr` 高亮），随 docs 发布。
- 示例脚本 3 个：首发核弹、伤害减半护盾、定时检查残兵判负。

## 16. 版本

- `version 1` 为本文档冻结的接口。语言小版本只加 handler/host 名字，不改语义；大版本可改语义，旧版本文件继续按旧语义执行（引擎保留两套解释器规则，或拒绝加载并说明）。
- 脚本哈希覆盖文件字节；语言版本与 host 版本进 digest，避免"同名脚本不同语义"。

## 17. 示例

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

## 18. 实现落点

- 语言核心放 core crate：`src/script/{lexer,parser,ast,check,ir,eval,state}.rs`，无外部依赖、可在 wasm32 下编译。
- 采样/接线放 `src/sim/script_host.rs`：由 sim 的 owner 提供读写与动作，脚本侧只持有句柄，不复制状态。
- 调用点：`trigger_runtime` 的事件提交点、`production`/`factory` 的许可点、伤害提交点、死亡提交点；模块相位统一在 `advance_master_frame` 里加一步。
- 存档：`sim/snapshot` 增加 `ScriptState`，迁移链按 `npatch_inputs` 的先例处理。
- 测试：解析器（畸形输入不 panic）、静态检查、预算（超限推迟/丢弃）、确定性（同脚本两次跑同哈希）、存档往返、联机 digest 不一致拒绝、加载失败隔离。

## 19. 里程碑

| 阶段 | 内容 | 规模估计 |
|---|---|---|
| M1 | lexer + parser + 全部静态检查 + `vscrc --check` | ~900 行 + 测试 |
| M2 | 解释器 + 预算 + 3 个 handler（`OnScenarioStart`/`OnWeaponFire`/`decide OnTakeDamage`） | ~800 行 |
| M3 | 剩余 handler + host 函数补齐 + 状态模型 | ~700 行 |
| M4 | 存档/hash/联机 digest + 迁移 + 冻结 fixture | ~400 行 |
| M5 | 文档、示例、TextMate 语法 | 文档 |

## 20. 待定问题

1. `Fixed` 乘除最终按 `fixed` crate 默认还是 `util::fixed_math` 的既有路径——必须在 M1 前定，否则跨平台哈希不稳。
2. `OnFrame` 是否默认开放（默认 1 秒一次），以及 20k 单位下 `CountUnits` 的实际成本，需要 M2 后测一次再冻结预算数字。
3. 地图内嵌脚本的 INI 写法（多行字符串在 gamemd 的 INI 解析里能否原样保留）需要先验证再决定，否则只支持 `File=`。
4. 每对象标志的键上限（16 是否够）与是否需要"按类型"标志。
5. 与 RFC 0001 host 表的合并方式：两套表还是 vscr 直接读 wasm 的接口定义；倾向后者，但要在 RFC 落地前定。
