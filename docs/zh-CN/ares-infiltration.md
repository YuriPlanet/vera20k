---
layout: default
title: "可选的 Ares 建筑渗透与破坏"
lang: zh-CN
---

# 可选的 Ares 建筑渗透与破坏

当对局按 Ares 运行（[Ares](ares.md)）时，每个构建都允许 BuildingType 自行决定间谍对它做什么，并允许步兵进入建筑时将其炸毁。其他对局保留原版的单分支渗透（`BuildingClass::Infiltrate @ 0x004571E0`）。

```ini
[BANK]                                  ; rulesmd.ini BuildingType
SpyEffect.Custom=yes                    ; Ares 各分支替换原版那一条
SpyEffect.StolenMoneyPercentage=25%     ; 浮点数；StolenMoneyAmount 为其封顶
SpyEffect.StolenMoneyAmount=2000
SpyEffect.PowerOutageDuration=900       ; 帧
SpyEffect.SabotageDelay=-1              ; 负值：[General] C4Delay
SpyEffect.SuperWeapon=NukeSpecial       ; 授予间谍；除非设为永久，只给一次
SpyEffect.SuperWeaponPermanent=no       ;   永久
SpyEffect.NavalVeterancy=yes            ; 另有 Unit/Infantry/Vehicle/Aircraft/Building
SpyEffect.RevealProduction=yes
ImmuneToSaboteurs=no                    ; 未设置：除可装 C4 且非平民外都免疫

[DEMO]                                  ; InfantryType
Infiltrate=yes
Saboteur=yes                            ; 放置 C4Delay 炸弹并消耗自身
```

## VERA20K 的归属

- `rules/ares_infiltration.rs`：每个 `SpyEffect.*` 键与 `ImmuneToSaboteurs`，按 DLL 的顺序逐趟规则读取（Ares `1000DD40`），以及 `IsSabotagable`（`1000D790`）。`Saboteur=` 与 `rules/object_type.rs` 中其他 TechnoType 扩展键一起读取。
- `sim/spy_infiltration.rs`：`InfiltratedBy`（`10012000`，钩子 `0x004571E0`）：盟军阵营的间谍不改变任何东西；自定义类型按各键开启对应的 Ares 分支（重设黑幕、断电、超级武器重置与授予、C4 引信、金钱、老兵等级、公开生产），应用层按分支挑选 EVA 台词。阵营的海军、飞行器与建筑老兵等级存放在 `HouseState`，建造与侧边栏的精英图标都会读取（Ares `100237C0`、`10023600`、`100236D0`、`1003D800`）。
- `sim/world/world_orders.rs`：`GetInfiltrateAction`（`100252D0`）决定点击（`0x0051EE6B`）、走向目标（`0x0051B2CB`）、攻击档位（`0x007004AD`）与到达（`0x00519FF8`）；`sim/c4_plant.rs` 放置破坏者的炸弹。

## 未涵盖

- `SpyEffect.RevealRadar`/`KeepRadar` 只把间谍加进建筑的 DisplayProductionTo：VERA 不维护 RadarVisibleTo，因此间谍看不到所有者的视野。
- `Cursor.Spy` 中默认 `Enter` 之外的取值。
- 被公开工厂的生产图标、`EnemyUIName`，以及状态文本的观战者分支。

`SpyEffect.StolenTechIndex`（BuildingTypeExt +0xBC，在 `SpyEffect.SuperWeaponPermanent` 之后由 `1000DD40` 读取）已移植：非空列表会用其中低于 32 的索引位替换该类型的 32 位集合。`10012000` 把该集合或进间谍阵营的 HouseExt StolenTech（+0x40，`HouseState::steal_ares_tech`，非零后参与存档与哈希），请求重新检查科技，并在断电分支之后，向所有者播放 `EVA_TechnologyStolen`、向间谍播放 `EVA_BuildingInfiltrated` 与 `EVA_NewTechnologyAcquired`。`Prerequisite.StolenTechs` 会消费它（`docs/en/ares-prerequisites.md`）。`Fake=`（BuildingTypeExt +0x5F）让 `DrawExtraInfo` `10015F10`（钩子 `0x70AA60`，`ui_overlays::build_building_status_render_instances`）把选中的建筑标为 `TXT_FAKE`，取代其电力、金钱与 PRIMARY 文本；Ares 3.0 中再无别处读取它。
