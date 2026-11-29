---
layout: default
title: "可选的Ares建筑渗透和破坏"
lang: zh-CN
---

# 可选的Ares建筑渗透和破坏 <a id="optional-ares-building-infiltration-and-sabotage"></a>

[English](../ares-infiltration.md) · **简体中文** · [Deutsch](../de/ares-infiltration.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩Ares ([Ares](ares.md)) 时，每个构建都会让 BuildingType 选择间谍对其执行的操作，并让步兵在进入时炸毁建筑物。其他游戏保留了原来的单臂潜入（`BuildingClass::Infiltrate @ 0x004571E0`）。

```ini
[BANK]                                  ; rulesmd.ini BuildingType
SpyEffect.Custom=yes                    ; the Ares arms replace the original one
SpyEffect.StolenMoneyPercentage=25%     ; a float; StolenMoneyAmount caps it
SpyEffect.StolenMoneyAmount=2000
SpyEffect.PowerOutageDuration=900       ; frames
SpyEffect.SabotageDelay=-1              ; negative: [General] C4Delay
SpyEffect.SuperWeapon=NukeSpecial       ; granted to the spy, one time unless
SpyEffect.SuperWeaponPermanent=no       ;   permanent
SpyEffect.NavalVeterancy=yes            ; also Unit/Infantry/Vehicle/Aircraft/Building
SpyEffect.RevealProduction=yes
ImmuneToSaboteurs=no                    ; unset: immune unless CanC4 and not civilian

[DEMO]                                  ; InfantryType
Infiltrate=yes
Saboteur=yes                            ; plants a C4Delay charge and is spent
```

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_infiltration.rs`：每个`SpyEffect.*` 键和`ImmuneToSaboteurs`，按照DLL 的顺序传递的规则进行读取(Ares `1000DD40`) 和`IsSabotagable` (`1000D790`)。 `Saboteur=` 与 `rules/object_type.rs` 中的其他 TechnoType 扩展键一起读取。
- `sim/spy_infiltration.rs`：`InfiltratedBy`（`10012000`，钩`0x004571E0`）：盟军的间谍没有任何改变，自定义类型采用每个Ares手臂的按键名称（重新裹尸布，断电，超级重置和授予，C4保险丝，金钱，退伍军人，透露生产），并且应用程序选择每个手臂的EVA线。房子的海军、飞机和建筑老兵住在`HouseState`；结构和侧边栏的精英客串读取它们（Ares`100237C0`，`10023600`，`100236D0`，`1003D800`）。
- `sim/world/world_orders.rs`：`GetInfiltrateAction`（`100252D0`）决定点击（`0x0051EE6B`），步行到目标（`0x0051B2CB`），攻击梯级（`0x007004AD`）和到达（`0x00519FF8`）； `sim/c4_plant.rs` 植入破坏者指控。

## 未涵盖 <a id="not-covered"></a>

- `SpyEffect.RevealRadar`/`KeepRadar` 仅将间谍添加到建筑物的 DisplayProductionTo 中：VERA 不保留 RadarVisibleTo，因此间谍看不到所有者的视线。
- `Cursor.Spy` 而非其默认 `Enter`。
- 所展示的工厂生产客串 `EnemyUIName` 和状态文本的观察者手臂。

`SpyEffect.StolenTechIndex`（BuildingTypeExt +0xBC，在`SpyEffect.SuperWeaponPermanent`之后读取`1000DD40`）被移植：非空列表用其索引低于32的位替换类型的32位集。`10012000`将该集或到间谍房子的HouseExt StolenTech（+0x40，`HouseState::steal_ares_tech`，保存并散列一次非零），请求断电后，技术人员重新检查并向所有者播放`EVA_TechnologyStolen`，向间谍播放`EVA_BuildingInfiltrated` 和`EVA_NewTechnologyAcquired`。 `Prerequisite.StolenTechs` 消耗它 (`docs/ares-prerequisites.md`)。 `Fake=` (BuildingTypeExt +0x5F) 在 DrawExtraInfo `10015F10` 中标记选定的建筑物 `TXT_FAKE` (钩 `0x70AA60`, `ui_overlays::build_building_status_render_instances`) 代替其权力、金钱和主要文本； Ares 3.0 中没有其他内容可以读取它。
