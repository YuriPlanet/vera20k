---
layout: default
title: "库存规则零售业被淘汰"
lang: zh-CN
---

# 库存规则零售业被淘汰 <a id="stock-rules-retail-leaves-off"></a>

[English](../dormant-stock-rules.md) · **简体中文** · [Deutsch](../de/dormant-stock-rules.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


gamemd 读取一些零售 INI 永远不会打开的规则键。设置它们的 mod 或地图在每个版本中也会在 VERA 中获得 gamemd 的行为。挂钩相同代码的扩展部分与其扩展的链文档一起列出。

## 突击者 <a id="assaulters"></a>

```ini
[SomeInfantry]
Assaulter=yes   ; default no; retail sets it on no infantry (Boris, Tanya, the SEAL say no)
```

不是`Occupier=`而是`Assaulter=`的步兵可以进入驻防建筑，该建筑的房屋不将其自己视为盟友，而任何人都在里面（`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`，`0x00457DAD..0x00457DD3`）。玩家获得与占领者相同的输入光标和捕获命令。当他到达建筑物时（`InfantryClass::AddGarrisonOccupant @ 0x00522910`，`0x00522A09..0x00522A45`）：

- 每个乘员都被杀死，最后一个，通过`BuildingClass::KillOccupants @ 0x004585C0`：攻击者主要武器的`AssaultAnim=`在该乘员的发射口（艺术中的`MuzzleFlash<n>=`，ZAdjust -200）发挥作用，并且乘员离开游戏而没有死亡动画；
- gamemd 书籍中的每个杀戮方式都是错误的：攻击者的 Record_The_Kill 运行时将占领者作为杀手（`0x004586D6`）。占领者的房屋获胜，攻击者的房屋失败，占领者获得经验；
- 建筑物保留其所有者；民用建筑在下一次 AI 时返回其民用房屋，就像其居住者离开时一样；
- 袭击者没有进去：他放弃了目的地并逃离了建筑物。

代码：`sim::passenger::can_dock_occupier_garrison`、`add_garrison_occupant` 和`passenger::garrison_eject::kill_building_occupants`。对于Ares，`Assaulter.Level` 限制了攻击者可以占领的建筑物，并且杀死他（[ares-transports.md](ares-transports.md)，[ares-bugfixes.md](ares-bugfixes.md)）。

## 单击即可引爆炸弹 <a id="detonating-a-bomb-on-a-click"></a>

```ini
[CombatDamage]
CanDetonateTimeBomb=no   ; default no; retail no
CanDetonateDeathBomb=no  ; default no; retail no
```

由`RulesClass::ReadCombatDamage` (`0x0066C545`, `0x0066C564`) 阅读。打开其中一个后，玩家选择一个单独携带玩家房屋炸弹的单位并单击它：光标位于拆除框架（动作0x37），炸弹立即爆炸（`TechnoClass::What_Action_OnObject``0x006FFF8D..0x00700003`）。不会询问该单位的所有者，因此选定的敌人也可以工作。死亡炸弹仅存在于 Ares 中，因此没有 Ares 的游戏仅使用 `CanDetonateTimeBomb`。一名工程师因自己被炸而自行拆除了炸弹。

单击发送 DETONATE 事件（操作码 0x0A，载体的对象令牌，标头中的炸弹房屋；`FootClass::ClickedAction_Object` `0x004D7616`）。它的执行（`0x004C7823`）会掉落航母的计划令牌并引爆炸弹（`BombClass::Detonate @ 0x00438720`，对于陷入困境的航母来说保持沉默）。

未代表：一架携带炸弹的飞机或建筑物，以及一个治疗者单位，该治疗者单位首先回答“选择”而不是自身。代码：`sim::bomb`（`bomb_detonate_action`、`execute_detonate_event`）、`app::input::context_order::self_detonates`。

## 内脏类 <a id="visceroids"></a>

```ini
[General]
SmallVisceroid=VISC_SML  ; retail names both types but defines neither
LargeVisceroid=VISC_LRG

[VehicleTypes]
900=VISC_SML

[VISC_SML]
SmallVisceroid=yes   ; UnitType key, default no
; or LargeVisceroid=yes
```

类型设置`SmallVisceroid=`或`LargeVisceroid=`的单位在其AI中运行`UnitClass::UpdateVisceroid @ 0x00737180`，在开火和转弯后（`0x0073666B..0x00736685`）：

- 其空闲帧周期：低于Stage值90，值`% 30 == 29`采用新的`RandomRanged(0, 2) * 30`；在 90 或更高时，值 `% 5 == 4` 从 1 重新开始，更新在此结束（场景绘制）；
- 当它移动时，仅此而已；
- 小的将其在相邻单元格的地面上找到的第一个小内脏单元（首先是 N）发送给自己，除非该单元已经有目的地或目标；
- 没有目的地或目标，它一次漫游一个单元格，将其方向 (`+0x6D4`) 保持在除 0 之外的 `RandomRanged(0, 2)` 上。

Can_Enter_Cell 让一个小内脏进入一个小内脏单元的单元格（`0x0073F5B5`），因此一个发送到另一个的驱动器。 gamemd 没有合并：两者共享一个单元并保持较小。与Ares一起，它们合并为`LargeVisceroid=` ([ares-tiberium.md](ares-tiberium.md))。代码：`sim::visceroid`，从`world::object_turn`和`world::object_entry`中的单元AI调用。
