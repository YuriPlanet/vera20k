---
layout: default
title: "可选的Ares弹头、技术和人工智能残留"
lang: zh-CN
---

# 可选的Ares弹头、技术和人工智能残留 <a id="optional-ares-warhead-techno-and-ai-residuals"></a>

[English](../ares-warhead-residuals.md) · **简体中文** · [Deutsch](../de/ares-warhead-residuals.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个构建都会运行这些；其他游戏保持其行为。这些是第一阶段切换在链之间留下的小机制。

```ini
[General]
TeamRetaliate=yes          ; a formed AI team takes its attacker as its focus
CanMakeStuffUp=yes         ; April fools: Rules redrawn, infantry panic
[GAPILL]                   ; BuildingType
AIInnerBase=yes            ; the AI places it with the inner-base key
EVA.Lost=EVA_StructureSold ; spoken when the player's building dies
[E1]                       ; TechnoType
EVA.Lost=none              ; a Foot loss stays silent (default EVA_UnitLost)
DontScore=yes              ; ... as does any DontScore/Insignificant type
```

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `sim/game_entity/emp.rs`：`ares_cell_spread_items`，getCellSpreadItems (`10076660`) 和 includeInAir 的一个端口，其中 applyIronCurtain (`10052890`)、applyAttachedEffect (`10052700`) 和 CreateEMPulse (`10062240`) 都经过：单元格列表，然后是 Location 在 `CellSpread * 256` 内且 GetHeight 大于 0 的每个 FootClass 对象；最终的 GetCoords 测试将空中飞机的距离减半。
- `sim/powered_by.rs`：EnableEMPEffect2（`10062980`）从其团队（`leave_team`，`0x006EA870`）中取出一只脚，在Deactivate后重新选择选定的受害者，并运行updateSpawnManager（`10063070`）和从属管理器的SuspendWork； DisableEMPEffect2 (`10062650`) 运行 updateSpawnManager 和 ResumeWork。 updateSpawnManager 键位于 EMP 计数器 (Techno+0x504) 上，因此 PoweredBy 停用会单独恢复而不是暂停生成计时器，如Ares (Ares) 中那样。 TechnoExt::Destroy (`10044300`) 是`ares_techno_destroy`。
- `sim/team_script_vm/team_ai.rs`：TeamClass_AttackedBy_Retaliate（`1003A180`，钩子`0x6EB432`）替换了`TeamClass::Took_Damage @ 0x006EB380`的死尾。 IsCloseEnoughToAttackCoords (vt+0x3B0, `0x006F7930`) 是中心 GetCoords 单元格与 SelectWeapon 的选择 (`techno_can_fire_at_target`) 的 CanFireAt。
- `sim/ai_base_site.rs`：HouseClass_FindPlaceToBuild_Evaluate（`10023860`，钩`0x506306`）：`AIInnerBase.Get(CloakGenerator)`选择内部基础键（`0x00506329..0x0050640D`，`SiteKey::InnerBase`）：单元中心距基础或起始单元坐标的Sqrt_Approx距离。
- `sim/combat/techno_death.rs`：`death_announcement_event`中的FootClass_Destroyed（`10049080`，钩`0x4D98C0`）：DontScore，Insignificant和Spawned是静默的，该行是类型的`EVA.Lost`（从未绑定到EVA目录的规则集采用Initialize的`EVA_UnitLost`），并且无论是否允许雷达事件都会播放（`app/match_runtime/sound_dispatch.rs`）。 BuildingClass_Destroyed_UnitLost (`10013F10`, hook `0x44D760`) 指向 `building_death_announcement`，`BuildingClass::Death_Announcement @ 0x0044D760` 的一个端口，Temporal 会擦除该端口，并在 Ares 下调用 BuildingClass_ReceiveDamage_Destroyed (`10014520`, hook `0x44266B`, 在 DestructionEffects 后)。
- `sim/ares_make_stuff_up.rs`：可以制作东西。 ValidateThings（`100677B0`，钩子`0x687C16`）在秘密实验室通过后从`finalize_scenario_post_map`开始运行，在每种模式下：它的25到28个规则抽奖加上日志的“Gremlins”洗牌的十个抽奖，按照DLL的顺序，保存为`AresMadeUpRules`（与模拟一起保存在其状态散列中）。 LogicClass_Update_1000（`100680F0`，钩`0x55AFB3`）主导主框架的逻辑：每第90帧，每个站立的InfantryClass行绘制`RandomRanged(0, 99)`（低于8个Panic `0x00521C10`，低于12个UnPanic `0x00521C40`），并且一个在415个lepton之上的伞降降落，掉落其天篷并作为FallRate 0的炸弹坠落。
- `sim/game_entity/emp.rs`：EMP 传送 (`10062320`) 现在会带走 Fly 和 Jumpjet 受害者和产卵者； enableEMPEffect (`10062B40`) 使用发射器运行 ​​updateSpawnManager，因此火箭杀伤是实时的 ([ares-emp.md](ares-emp.md))。

## 挂钩 <a id="hooks"></a>

|钩| Ares.dll |名称 |处置 |
|---|---|---|---|
| （助手）| `10076660` |助手::亚历克斯::getCellSpreadItems |移植：空中 FootClass 传球和半距离 |
| （助手）| `10062980` | EMPulse::启用EMPEffect2 |移植：团队、重选、重生和奴隶更新 |
| （助手）| `10062650` | EMPulse::禁用EMPEffect2 |移植：生成和从属更新；它的脚恢复是EMP尾部的主人|
| （助手）| `10063070` | EMPulse::updateSpawnManager |移植|
| `6EB432` | `1003A180` | TeamClass_AttackedBy_Retaliate |移植|
| `506306` | `10023860` | HouseClass_FindPlaceToBuild_Evaluate | HouseClass_FindPlaceToBuild_Evaluate |移植（没有 Ares 的游戏保留 `CloakGenerator=` 的普通密钥）|
| `4D98C0` | `10049080` | FootClass_Destroyed | 脚类_毁坏移植|
| `44D760` | `10013F10` | BuildingClass_Destroyed_UnitLost |移植|
| `44266B` | `10014520` | BuildingClass_ReceiveDamage_Destroyed | BuildingClass_ReceiveDamage_Destroyed | BuildingClass_ReceiveDamage_Destroyed移植|
| `51E748` | `10049710` | InfantryClass_GetActionOnObject_NoSelfGuardArea | 步兵类_GetActionOnObject_NoSelfGuardArea |移植：`Simulation::infantry_healer_guards_itself` |
| `687C16` | `100677B0` | CanMakeStuffUp 的规则随机化 |移植：绘制并保存值；消费者剩余，如下|
| `55AFB3` | `100680F0` | LogicClass_Update_1000 | 逻辑类移植|
| `6FFEC0` | `10056D30` | TechnoClass_GetActionOnObject_IvanBombsA | TechnoClass_GetActionOnObject_IvanBombsA |移植：`Simulation::bomb_detonate_action`，在狂暴和扭曲出口之前询问（[ares-ivan-bomb-abductor.md](ares-ivan-bomb-abductor.md)）|

## 残差 <a id="residuals"></a>

- `CanMakeStuffUp` 的规则读者：`AresMadeUpRules` 回答 DLL 写入的每个值（VeteranRatio、BuildSpeed、BuildupTime、RefundPercent、GrowthRate、Stray、FlightLevel、两个坠落率、三个机组人员、HoverHeight、WindDirection、MaximumQueuedObjects、MaxWaypointPathLength、CruiseHeight、四种颜色、PoseDir、DeployDir、Gravity、IvanTimedDelay、 PlayerAutoCrush、PlayerReturnFire、PlayerScatter），但是大约 110 个 Rust 阅读网站，其中许多是没有模拟的免费功能，仍然阅读编写的规则。触发器：`CanMakeStuffUp=yes`，由非零售 INI 设置。效果：所制定的价值观仍然有效；抽签、顺序和步兵传球均与 DLL 匹配。
- EMP：LaserFencePost 的栅栏重新计算 ([ares-emp.md](ares-emp.md))；包括每一个脚步移动器、隧道和着陆飞机的飞行旋转，并且覆盖每一个易受 EMP 影响的建筑物。
