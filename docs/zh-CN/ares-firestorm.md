---
layout: default
title: "可选的Ares风暴墙"
lang: zh-CN
---

# 可选的Ares风暴墙 <a id="optional-ares-firestorm-walls"></a>

[English](../ares-firestorm.md) · **简体中文** · [Deutsch](../de/ares-firestorm.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


Ares 3.0 恢复了泰伯利亚之阳的风暴墙作为超级武器（`Type=Firestorm`、SW_Firewall），在排水时为房屋的 `Firestorm.Wall=` 建筑部分提供动力。搭载 `ares.mix` 的游戏会在每个版本中读取以下按键 ([Ares](ares.md))；其他游戏保留库存`FirestormWall=` 路径。

```ini
[SuperWeaponTypes]
0=FirestormSpecial

[FirestormSpecial]
Type=Firestorm                  ; Action=None, UseChargeDrain=yes and
RechargeTime=2                  ;   SW.CreateRadarEvent=no are forced
SW.ChargeToDrainRatio=1.0       ; the common charge-drain keys apply

[GAFWLL]                        ; BuildingType
Firestorm.Wall=yes              ; a section of the firestorm wall
GuardRange=8                    ; how far a placed section links (cells)
IgnoresFirestorm=no             ; any ObjectType: the firestorm spares it

[AudioVisual]
FirestormActiveAnim=GAFSDF_A    ; defaults: Find of these four names on
FirestormIdleAnim=FSIDLE        ;   the rulesmd.ini pass
FirestormGroundAnim=FSGRND      ; a victim below 100 leptons
FirestormAirAnim=FSAIR          ; a higher one

[CombatDamage]
FirestormWarhead=               ; unset: C4Warhead=

[General]
DamageToFirestormDamageCoefficient=0.0 ; drain frames lost per point of damage
```

## 它的作用 <a id="what-it-does"></a>

房屋的火焰风暴在其超级火焰风暴耗尽时启动，或者在触发操作 92（激活火焰风暴）之后直到操作 93、排水结束、其丢失或保持、第二次点击或低电量（每当房屋电量不足时，房屋更新就会将其丢弃）。每次更改都会更新众议院的每个部分：

- 剖面图展示了其车身框架中的 4 个同屋邻居（北、东、南、西），以及 32 个通电状态的邻居。非直线部分的动力部分显示`FirestormActiveAnim`，并闪烁`FirestormIdleAnim`（在不能被8整除的帧上每次更新绘制一个场景，16中的1个开始它）。
- 动力部分会燃烧其单元中的每只脚（其生命值为`FirestormWarhead`，没有攻击者，忽略防御），并且站立在其中的一只脚会在下次更新时燃烧；敞篷运输工具和 `IgnoresFirestorm=yes` 类型的脚可以幸免。烧伤显示地面或空中的动物。
- 如果子弹的路径穿过另一座房屋的动力部分，则会重新瞄准该房屋，并且其发射器可能会在下一次扫描时掉落目标。进入这样的牢房的子弹会在那里燃烧而不会爆炸； `Inviso=` 子弹在放置之前就会燃烧（无论它是 `IgnoresFirestorm=`），并且其发射算作失败。
- 供电部分不会受到损坏：`F2I(damage * DamageToFirestormDamageCoefficient)` 帧会从该品牌第一款 Firestorm Super 的充电计时器中脱落。
- 步兵和车辆不能进入动力部分并穿过非动力部分；动力部分无法出售且不显示生命值。
- 每个更改以 `Update_Pathfinding_1`（RebuildZoneConnectivity `0x0056C510`，来自保留类）和 `Update_Pathfinding_2` (`0x00586990`) 结束于各个部分的单元格，其 Recalc 到达 RecalcZoneType 的建筑臂：火风暴爆发的房屋的一部分使其单元格无法通过（`0x00483D9E`、Ares `10014B70`、钩 `0x483D94`），因此区域层次结构不再通过供电墙连接；放下它可以使单元恢复其地形类别。恢复后的游戏在导航重建之前再次为供电部分的单元提供了类。
- 放置一个区域（由玩家或计算机）可以填补与同一房屋或联盟区域之间的空白，在每个直线方向上最多`GuardRange`单元格，并建立新的区域；放置光标标记了人类房屋的一部分的这些单元格。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_firestorm.rs`：RulesExt`+0xF0..+0x108`（`1002AAF0`，`1002A800`）； `rules/ares_building_type.rs`：`Firestorm.Wall` (`+0x5D`) 和 `IsTrench` (`+0x84`)； `rules/object_type.rs` 和`rules/ares_bullet_type.rs`：股票`IgnoresFirestorm=` (`0x005F92D0`)； `rules/superweapon_type.rs`：和SW_Firewall::LoadFromINI (`10071620`)一样。
- `sim/ares_firestorm.rs`：发生火灾的房屋（HouseClass+0x1FA，保存并散列）和每个部分的框架（Building+0x61C，保存并散列）； SetFirestormState `10022590`、UpdateFirewall `10013280`、UpdateFirewallLinks `10013630`、IsActiveFirestormWall `10012770`、ImmolateVictim、FindFirstFirestorm（`10014DF0`、钩子`0x5880A0`）、buildLines `100113D0`、放置阴影（钩子下的`0x006D59D0`） `0x6D5455`/`0x6D5A5C`) 和 SetFirestormState 对各部分单元格的区域批处理。
- `sim/superweapon/firewall.rs`：通过`superweapon/fire.rs` 和`superweapon/mod.rs` 中的电荷消耗所有者激活`100715C0`，停用`100715F0`。
- 挂钩站点：构建 Update `0x440378` (`techno_ai.rs`)、Put `0x440D01` 和 Remove `0x445DF4` (`lifecycle.rs`)、ReceiveDamage `0x4423E7` (`combat/world_receiver.rs`)、CanSell `0x449518` (`production_sell.rs`)、GetCurrentFrame `0x43EFB3` (`building_art.rs`)、脚部更新`0x4DA53E` 和 InfantryAI `0x51BD4C` (`object_turn.rs`)、Can_Enter_Cell `0x51C4C8` 和 `0x73F7B0` (`object_entry.rs`)、Fire `0x6FF008`/`0x6FF860` 和 `0x4688BD` (`combat/projectile_delivery.rs`) 的 Inviso 手臂，子弹更新 `0x467B94` (`projectile.rs`, `world/projectile_collision.rs`)、Place_Production `0x4FB257` 和 ExitObject `0x445355` (`production_placement.rs`、`ai_base_building.rs`)、低功耗挂钩 `0x4F8C97` (`house_eva.rs`，它还测试每个 `BuildConst=` 条目)、触发操作 92/93 (`trigger_runtime_ares.rs`) 和客户端运行状况栏 `0x6F64CB` （`app/presentation/ui_overlays.rs`）。

## 不包括在内 <a id="not-included"></a>

- RecalcZoneType 的构建臂仅在 SetFirestormState 的批处理中运行（`map::resolved_terrain::recalc_zone_type_with_buildings`，来自`Simulation::ares_firestorm_update_pathfinding`）。 VERA 的其他 Recalc 编写器（单元格上的覆盖更改、触发操作 40 的游戏场大小调整）单独获取地形输入，并且在风暴上升时放置或删除的部分将保持其单元格的类，直到下一次切换，其中原生的放置 Recalc 立即应用手臂。效果：区域通过该部分连接，直到下一个切换；无论哪种方式，路径网格都会阻止它。频率：在火灾期间建造一个区域。
- 沟渠线（`IsTrench`，`IsLinkable` 的另一半）通过相同的线路建筑和放置阴影连接起来，并且沟渠穿越使居住者在相邻沟渠之间移动（[ares-building-hooks.md](ares-building-hooks.md)）。
- `FirewallToggle` 网络事件 (`0x61`)：Ares 3.0 处理它（Networking_RespondToEvent `1006A540`，SetFirestormState 切换），但从不引发它（DLL 不包含引发者；恢复的 RaiseFirewallToggle 没有调用者），因此玩家操作也不会在那里产生它。
- 低功率掉落和点击运行的科技树重新检查，本身仅适用于本地玩家的房屋； VERA 为每个人类控制的 House 运行它们。
- 显式`FirestormWarhead=none`本身会传递空弹头； VERA 降低了该伤害并仍然显示烧伤动画。
