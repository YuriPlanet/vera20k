---
layout: default
title: "可选的 Ares 弹头、科技对象与 AI 残留"
lang: zh-CN
---

# 可选的 Ares 弹头、科技对象与 AI 残留

当对局按 Ares 运行时（[Ares](ares.md)），每个构建都会运行这些机制；其他对局保持各自行为。它们都是第一阶段交接时落在各条链之间的小机制。

```ini
[General]
TeamRetaliate=yes          ; 成形的 AI 队伍把攻击者定为其焦点
CanMakeStuffUp=yes         ; 愚人节：规则重掷，步兵恐慌
[GAPILL]                   ; BuildingType
AIInnerBase=yes            ; AI 用内圈基地键放置它
EVA.Lost=EVA_StructureSold ; 玩家建筑被摧毁时播报
[E1]                       ; TechnoType
EVA.Lost=none              ; 步兵损失保持静默（默认 EVA_UnitLost）
DontScore=yes              ; ……任何 DontScore/Insignificant 类型同样
```

## VERA20K 的归属

- `sim/game_entity/emp.rs`：`ares_cell_spread_items`，`getCellSpreadItems`（`10076660`）的唯一移植，带 includeInAir，`applyIronCurtain`（`10052890`）、`applyAttachedEffect`（`10052700`）与 `CreateEMPulse`（`10062240`）都走它：先取格子列表，再取 Location 落在 `CellSpread * 256` 内且 `GetHeight` 大于 0 的每个 FootClass 对象；最后的 GetCoords 判定会把空中飞行器的距离减半。
- `sim/powered_by.rs`：`EnableEMPEffect2`（`10062980`）把步兵移出队伍（`leave_team`，`0x006EA870`），在 `Deactivate` 之后重新选中被选中的受害者，并运行 `updateSpawnManager`（`10063070`）与从属管理器的 `SuspendWork`；`DisableEMPEffect2`（`10062650`）运行 `updateSpawnManager` 与 `ResumeWork`。`updateSpawnManager` 以 EMP 计数器（Techno+0x504）为键，因此单是 `PoweredBy` 的停用会恢复、而不是暂停生成计时器，与 Ares 一致。`TechnoExt::Destroy`（`10044300`）即 `ares_techno_destroy`。
- `sim/team_script_vm/team_ai.rs`：`TeamClass_AttackedBy_Retaliate`（`1003A180`，钩子 `0x6EB432`）替换 `TeamClass::Took_Damage @ 0x006EB380` 中已失效的尾部。`IsCloseEnoughToAttackCoords`（vt+0x3B0，`0x006F7930`）就是中心 `GetCoords` 所在格的 `CanFireAt`，配 `SelectWeapon` 的选择（`techno_can_fire_at_target`）。
- `sim/ai_base_site.rs`：`HouseClass_FindPlaceToBuild_Evaluate`（`10023860`，钩子 `0x506306`）：`AIInnerBase.Get(CloakGenerator)` 选择内圈基地键（`0x00506329..0x0050640D`，`SiteKey::InnerBase`），即以格子中心的 `GetCoords` 到基地或起始格坐标的 `Sqrt_Approx` 距离。
- `sim/combat/techno_death.rs`：`death_announcement_event` 中的 `FootClass_Destroyed`（`10049080`，钩子 `0x4D98C0`）：`DontScore`、`Insignificant` 与 `Spawned` 保持静默；播报行取类型的 `EVA.Lost`（规则集从未绑定 EVA 目录时用 Initialize 的 `EVA_UnitLost`）；无论雷达事件是否被准入，它都会播放（`app/match_runtime/sound_dispatch.rs`）。`BuildingClass_Destroyed_UnitLost`（`10013F10`，钩子 `0x44D760`）是 `building_death_announcement` 的入口，即 `BuildingClass::Death_Announcement @ 0x0044D760` 的唯一移植；超时空抹除会调用它，Ares 下 `BuildingClass_ReceiveDamage_Destroyed`（`10014520`，钩子 `0x44266B`，在 DestructionEffects 之后）也会调用。
- `sim/ares_make_stuff_up.rs`：CanMakeStuffUp。`ValidateThings`（`100677B0`，钩子 `0x687C16`）在秘密实验室那一趟之后由 `finalize_scenario_post_map` 运行，所有模式都跑：它的 25 到 28 次 Rules 抽取，加上日志里 “Gremlins” 洗牌的十次抽取，按 DLL 的顺序，保存为 `AresMadeUpRules`（随 Simulation 存档，并计入其状态哈希）。`LogicClass_Update_1000`（`100680F0`，钩子 `0x55AFB3`）是主帧 Logic 的入口：每第 90 帧，每个站立的 InfantryClass 行抽一次 `RandomRanged(0, 99)`（低于 8 触发 Panic `0x00521C10`，低于 12 触发 UnPanic `0x00521C40`），而高度超过 415 lepton 的伞降步兵会丢掉伞盖，以 FallRate 0 像炸弹一样坠落。
- `sim/game_entity/emp.rs`：EMP 投送（`10062320`）现在也会作用到 Fly 与 Jumpjet 的受击者及其生成者；`enableEMPEffect`（`10062B40`）带着发射者运行 `updateSpawnManager`，因此火箭击杀是活的（[ares-emp.md](ares-emp.md)）。

## 钩子

| 钩子 | Ares.dll | 名称 | 处置 |
|---|---|---|---|
| （辅助函数） | `10076660` | Helpers::Alex::getCellSpreadItems | 已移植：空中 FootClass 一趟与半距离 |
| （辅助函数） | `10062980` | EMPulse::EnableEMPEffect2 | 已移植：队伍、重选、生成与从属更新 |
| （辅助函数） | `10062650` | EMPulse::DisableEMPEffect2 | 已移植：生成与从属更新；其步兵恢复归 EMP 尾部所有 |
| （辅助函数） | `10063070` | EMPulse::updateSpawnManager | 已移植 |
| `6EB432` | `1003A180` | TeamClass_AttackedBy_Retaliate | 已移植 |
| `506306` | `10023860` | HouseClass_FindPlaceToBuild_Evaluate | 已移植（不运行 Ares 的对局对 `CloakGenerator=` 保留普通键） |
| `4D98C0` | `10049080` | FootClass_Destroyed | 已移植 |
| `44D760` | `10013F10` | BuildingClass_Destroyed_UnitLost | 已移植 |
| `44266B` | `10014520` | BuildingClass_ReceiveDamage_Destroyed | 已移植 |
| `51E748` | `10049710` | InfantryClass_GetActionOnObject_NoSelfGuardArea | 已移植：`Simulation::infantry_healer_guards_itself` |
| `687C16` | `100677B0` | CanMakeStuffUp 的规则随机化 | 已移植：抽取与保存值；消费者仍为残留，见下 |
| `55AFB3` | `100680F0` | LogicClass_Update_1000 | 已移植 |
| `6FFEC0` | `10056D30` | TechnoClass_GetActionOnObject_IvanBombsA | 已移植：`Simulation::bomb_detonate_action`，在狂暴与超时空出口之前询问（[ares-ivan-bomb-abductor.md](ares-ivan-bomb-abductor.md)） |

## 残留

- `CanMakeStuffUp` 的规则读取点：`AresMadeUpRules` 会回答 DLL 写入的每个值（VeteranRatio、BuildSpeed、BuildupTime、RefundPercent、GrowthRate、Stray、FlightLevel、两个坠落率、三种乘员、HoverHeight、WindDirection、MaximumQueuedObjects、MaxWaypointPathLength、CruiseHeight、四种颜色、PoseDir、DeployDir、Gravity、IvanTimedDelay、PlayerAutoCrush、PlayerReturnFire、PlayerScatter），但约 110 处 Rust 读取点——其中不少是拿不到 Simulation 的自由函数——仍然读作者写的规则。触发条件：`CanMakeStuffUp=yes`，没有任何原版 INI 设置它。影响：作者写的值继续生效；抽取、顺序与步兵那一趟与 DLL 一致。
- EMP：LaserFencePost 的围栏重算（[ares-emp.md](ares-emp.md)）；包括每个步兵移动器、Tunnel，以及已降落飞行器的 Fly 旋转，并覆盖所有易受 EMP 影响的建筑。
