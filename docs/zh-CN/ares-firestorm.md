---
layout: default
title: "可选的 Ares 火焰风暴墙"
lang: zh-CN
---

# 可选的 Ares 火焰风暴墙

Ares 3.0 把泰伯利亚之日的火焰风暴墙作为超级武器带回来（`Type=Firestorm`，SW_Firewall）：它耗电期间，为己方阵营的 `Firestorm.Wall=` 建筑段供电。随包提供 `ares.mix` 的对局在每个构建里都会读取下面的键（[Ares](ares.md)）；其他对局保留原版的 `FirestormWall=` 路径。

```ini
[SuperWeaponTypes]
0=FirestormSpecial

[FirestormSpecial]
Type=Firestorm                  ; 强制 Action=None、UseChargeDrain=yes 与
RechargeTime=2                  ;   SW.CreateRadarEvent=no
SW.ChargeToDrainRatio=1.0       ; 通用“充能→耗电”键生效

[GAFWLL]                        ; BuildingType
Firestorm.Wall=yes              ; 火焰风暴墙的一段
GuardRange=8                    ; 已放置段向各方向连接多远（格）
IgnoresFirestorm=no             ; 任意 ObjectType：火焰风暴放过它

[AudioVisual]
FirestormActiveAnim=GAFSDF_A    ; 默认：在 rulesmd.ini 那一趟按名查找
FirestormIdleAnim=FSIDLE        ;   这四个名字
FirestormGroundAnim=FSGRND      ; 受击者低于 100 lepton 时用地面
FirestormAirAnim=FSAIR          ;   更高时用空中

[CombatDamage]
FirestormWarhead=               ; 未设置：C4Warhead=

[General]
DamageToFirestormDamageCoefficient=0.0 ; 每点伤害扣掉的耗电帧数
```

## 它的作用

阵营的火焰风暴在它的 Firestorm 超级武器耗电期间处于开启状态；或者从触发动作 92（Activate Firestorm）起，直到动作 93、耗电结束、它丢失或被保持、再次点击，或电力不足（阵营更新会在电力短缺时把它撤下）。每次状态变化都会更新该阵营的每一段：

- 一段在自身帧里显示四个同阵营邻段（北、东、南、西），通电时再加 32。通电且不是直段的段显示 `FirestormActiveAnim`，并以 `FirestormIdleAnim` 闪烁（每次 Update 抽一次 Scenario 随机，帧号不能被 8 整除时抽，1/16 的概率启动闪烁）。
- 通电的段会灼烧所在格内的每个步兵（以 `FirestormWarhead` 结算其生命，无攻击者，无视防御）；站在其中的步兵会在下次更新时被灼烧。敞篷运输载具里的步兵与 `IgnoresFirestorm=yes` 的类型不受影响。灼烧会播放地面或空中的动画。
- 路径穿过他方通电段的射击会改为瞄准该段，发射者可能在下次扫描时丢掉目标。进入该类格子的子弹会在原地燃烧而不引爆；`Inviso=` 的子弹在放置前就会燃烧（无论其 `IgnoresFirestorm=` 如何），其发射记为失败。
- 通电段不受伤害：改为从该阵营第一个 Firestorm 超级武器的充能计时器上扣掉 `F2I(damage * DamageToFirestormDamageCoefficient)` 帧。
- 步兵与载具不能进入通电段，但可以穿过未通电段；通电段不能出售，也不显示生命条。
- 每次变化最后都会对这些段所在的格子运行 `Update_Pathfinding_1`（RebuildZoneConnectivity `0x0056C510`，来自保留的类）与 `Update_Pathfinding_2`（`0x00586990`）；其 Recalc 会走到 RecalcZoneType 的建筑分支：阵营的火焰风暴开启时，其段所在的格子变为不可通行（`0x00483D9E`，Ares `10014B70`，钩子 `0x483D94`），因此区域层级不再穿过通电墙连通；撤下后，格子恢复其地形类别。读档后的对局会在重建导航之前，先给通电段的格子恢复类别。
- 放置一段时（玩家或电脑），会沿每个直线方向、最多 `GuardRange` 格，向同阵营或盟友的段补上缺口，生成会逐段建起的新段；人类阵营放置时，光标会标出这些格子。

## VERA20K 的归属

- `rules/ares_firestorm.rs`：RulesExt `+0xF0..+0x108`（`1002AAF0`、`1002A800`）；`rules/ares_building_type.rs`：`Firestorm.Wall`（`+0x5D`）与 `IsTrench`（`+0x84`）；`rules/object_type.rs` 与 `rules/ares_bullet_type.rs`：原版 `IgnoresFirestorm=`（`0x005F92D0`）；`rules/superweapon_type.rs`：该类型与 `SW_Firewall::LoadFromINI`（`10071620`）。
- `sim/ares_firestorm.rs`：火焰风暴开启的阵营集合（HouseClass+0x1FA，参与存档与哈希）与每段的帧（Building+0x61C，参与存档与哈希）；`SetFirestormState` `10022590`、`UpdateFirewall` `10013280`、`UpdateFirewallLinks` `10013630`、`IsActiveFirestormWall` `10012770`、`ImmolateVictim`、`FindFirstFirestorm`（`10014DF0`，钩子 `0x5880A0`）、`buildLines` `100113D0`、放置阴影（`0x006D59D0`，钩子 `0x6D5455`/`0x6D5A5C`），以及 `SetFirestormState` 对段所在格子的区域批处理。
- `sim/superweapon/firewall.rs`：`Activate` `100715C0`、`Deactivate` `100715F0`，经由 `superweapon/fire.rs` 与 `superweapon/mod.rs` 中的充能耗电所有者。
- 钩子位置：建筑 Update `0x440378`（`techno_ai.rs`），Put `0x440D01` 与 Remove `0x445DF4`（`lifecycle.rs`），ReceiveDamage `0x4423E7`（`combat/world_receiver.rs`），CanSell `0x449518`（`production_sell.rs`），GetCurrentFrame `0x43EFB3`（`building_art.rs`），步兵 Update `0x4DA53E` 与 InfantryAI `0x51BD4C`（`object_turn.rs`），Can_Enter_Cell `0x51C4C8` 与 `0x73F7B0`（`object_entry.rs`），Fire `0x6FF008`/`0x6FF860` 及 `0x4688BD` 的 Inviso 分支（`combat/projectile_delivery.rs`），子弹 Update `0x467B94`（`projectile.rs`、`world/projectile_collision.rs`），Place_Production `0x4FB257` 与 ExitObject `0x445355`（`production_placement.rs`、`ai_base_building.rs`），低电力钩子 `0x4F8C97`（`house_eva.rs`，它还检查每个 `BuildConst=` 条目），触发动作 92/93（`trigger_runtime_ares.rs`），以及客户端生命条 `0x6F64CB`（`app/presentation/ui_overlays.rs`）。

## 未包含

- RecalcZoneType 的建筑分支只在 `SetFirestormState` 的批处理里运行（`map::resolved_terrain::recalc_zone_type_with_buildings`，由 `Simulation::ares_firestorm_update_pathfinding` 调用）。VERA 其他 Recalc 写入点（格子上的覆盖物变化、触发动作 40 的战场缩放）只传地形输入，因此火焰风暴开启时放置或移除的段，其格子类别会保留到下一次切换；而原生在放置时就会立刻应用该分支。影响：区域会穿过那一段连通，直到下一次切换；路径网格两种情况下都会挡住它。频率：火焰风暴期间建造一段。
- 战壕线（`IsTrench`，`IsLinkable` 的另一半）经由同一套连线建造与放置阴影连接，战壕穿越会把乘员在相邻战壕间移动（[ares-building-hooks.md](ares-building-hooks.md)）。
- `FirewallToggle` 网络事件（`0x61`）：Ares 3.0 会处理它（`Networking_RespondToEvent` `1006A540`，切换 `SetFirestormState`），但从不发出它（DLL 里没有发出者；恢复出来的 `RaiseFirewallToggle` 也没有调用者），因此在 Ares 下也没有任何玩家操作会产生它。
- 低电力撤下与点击时的科技树复查，原生只对本地玩家的阵营运行；VERA 对每个由人类控制的阵营都运行。
- 显式写 `FirestormWarhead=none` 时，原生传的是空弹头；VERA 丢弃该伤害，但仍播放灼烧动画。
