---
layout: default
title: "原版规则中未被启用的键"
lang: zh-CN
---

# 原版规则中未被启用的键

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

gamemd 会读取一些原版 INI 从不开启的规则键。mod 或地图一旦设置了它们，VERA 在每个构建里也会给出 gamemd 的行为。钩住同一段代码的扩展部分，在各扩展自己的链路文档里列出。

<a id="assaulters"></a>
## 突击者

```ini
[SomeInfantry]
Assaulter=yes   ; 默认 no；原版没有任何步兵设置它（Boris、Tanya、SEAL 都是 no）
```

一个不是 `Occupier=`、而是 `Assaulter=` 的步兵，可以进入里面有人、且其阵营不把该步兵视为盟友的驻军建筑（`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`，`0x00457DAD..0x00457DD3`）。玩家会看到与占领者相同的“进入”光标和占领命令。当他到达建筑时（`InfantryClass::AddGarrisonOccupant @ 0x00522910`，`0x00522A09..0x00522A45`）：

- 所有乘员都会被杀掉，后进先杀，走的是 `BuildingClass::KillOccupants @ 0x004585C0`：在该乘员的射击口播放突击者主武器的 `AssaultAnim=`（美术里是 `MuzzleFlash<n>=`，ZAdjust -200），乘员不播死亡动画直接离场；
- gamemd 把每次击杀都记反了：突击者的 Record_The_Kill 跑起来时，乘员成了击杀者（`0x004586D6`）。于是乘员的阵营记一次击杀、突击者的阵营记一次损失，经验也归乘员；
- 建筑保留原所有者；民用建筑在下一次 AI 时回到民用阵营，效果与乘员离开时相同；
- 突击者本人并不进入：他放弃目的地，并从建筑旁散开。

代码：`sim::passenger::can_dock_occupier_garrison`、`add_garrison_occupant` 和 `passenger::garrison_eject::kill_building_occupants`。装了 Ares 后，`Assaulter.Level` 限制突击者能拿下哪些建筑，击杀也记在他名下（[ares-transports.md](ares-transports.md)、[ares-bugfixes.md](ares-bugfixes.md)）。

<a id="detonating-a-bomb-on-a-click"></a>
## 点击即引爆炸弹

```ini
[CombatDamage]
CanDetonateTimeBomb=no   ; 默认 no；原版为 no
CanDetonateDeathBomb=no  ; 默认 no；原版为 no
```

由 `RulesClass::ReadCombatDamage` 读取（`0x0066C545`、`0x0066C564`）。开启其中一项后，玩家可以选中一个只携带本方阵营炸弹的单位并点击它：光标变成 Demolish 的帧（动作 0x37），炸弹立即起爆（`TechnoClass::What_Action_OnObject` `0x006FFF8D..0x00700003`）。系统不会询问该单位的所有者，所以选中敌方单位同样可行。死亡炸弹只有 Ares 才有，因此没装 Ares 的游戏只会用到 `CanDetonateTimeBomb`。工程师对自家被装炸弹的建筑，做的则是拆除。

这次点击会发出 DETONATE 事件（操作码 0x0A，携带载体的对象令牌，头部是炸弹所属阵营；`FootClass::ClickedAction_Object` `0x004D7616`）。它的 Execute（`0x004C7823`）会丢弃载体的计划令牌并引爆炸弹（`BombClass::Detonate @ 0x00438720`；载体处于 Limbo 时不发声）。

未实现的部分：携带炸弹的飞机或建筑，以及治疗类单位——后者对自身响应 Select 时会有别的回答。代码：`sim::bomb`（`bomb_detonate_action`、`execute_detonate_event`）、`app::input::context_order::self_detonates`。

<a id="visceroids"></a>
## 变异体

```ini
[General]
SmallVisceroid=VISC_SML  ; 原版点了这两种类型的名字，却一个都没定义
LargeVisceroid=VISC_LRG

[VehicleTypes]
900=VISC_SML

[VISC_SML]
SmallVisceroid=yes   ; UnitType 键，默认 no
; or LargeVisceroid=yes
```

类型设置了 `SmallVisceroid=` 或 `LargeVisceroid=` 的单位，会在自己的 AI 里、开火与转向之后运行 `UnitClass::UpdateVisceroid @ 0x00737180`（`0x0073666B..0x00736685`）：

- 空闲帧按周期走：Stage 值低于 90 时，取值为 `% 30 == 29` 就改用新的 `RandomRanged(0, 2) * 30`；到 90 及以上时，取值 `% 5 == 4` 便从 1 重新开始，本次更新到此结束（会抽取 Scenario 随机数）；
- 移动期间不做这些事；
- 小型变异体会把在相邻格地面上找到的第一个小型变异体单位（先搜北向）召到自己这里，除非对方已有目的地或目标；
- 既无目的地也无目标时，它一次游荡一格，方向（`+0x6D4`）保持到 `RandomRanged(0, 2)` 不为 0 时为止。

`Can_Enter_Cell` 允许小型变异体进入小型变异体单位所在的格子（`0x0073F5B5`），所以被召过来的那只就会开到另一只身上。gamemd 没有合并逻辑：两者随后共占一格，都仍是小型。装了 Ares 后，它们会合并为 `LargeVisceroid=`（[ares-tiberium.md](ares-tiberium.md)）。代码：`sim::visceroid`，由 `world::object_turn` 中的单位 AI 调用，以及 `world::object_entry`。
