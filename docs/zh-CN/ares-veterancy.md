---
layout: default
title: "可选的Ares经验、学院、构建时间和克隆"
lang: zh-CN
---

# 可选的Ares经验、学院、构建时间和克隆 <a id="optional-ares-veterancy-academies-build-time-and-cloning"></a>

[English](../ares-veterancy.md) · **简体中文** · [Deutsch](../de/ares-veterancy.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩Ares ([Ares](ares.md)) 时，每个构建都允许类型选择他们如何获得经验、升级的作用、构建所需的时间以及克隆的位置。其他游戏保留了库存击杀奖励 (`0x00702E9D`)、晋升探测器 (`0x006FA054`)、Time_To_Build (`0x006F47A0`)、FactoryPlant 因子 (`0x0050BEB0`) 和克隆缸循环。

```ini
[AudioVisual]
VeteranFlashTimer=0                ; a veteran's flash (elite: EliteFlashTimer)

[APC]                              ; any TechnoType
Promote.VeteranType=APC2           ; converted in place on promotion
Promote.VeteranExperience=0.5      ; added after a conversion, capped
Promote.IncludePassengers=yes      ; trainable passengers share the rank
Promote.VeteranFlash=10            ; also Promote.EliteType/Experience/Flash
EVA.VeteranPromoted=none           ; default EVA_UnitPromoted
Experience.PromotePassengers=yes   ; also FromPassengers, PassengerModifier,
Experience.SpawnModifier=1.0       ;   SpawnOwnerModifier, MindControl*Modifier,
Experience.FromAirstrike=no        ;   FromAirstrike, AirstrikeModifier
BuildTime.Speed=0.5                ; also Cost, LowPowerPenalty, MinLowPower,
FactoryPlant.Multiplier=1.0        ;   MaxLowPower, MultipleFactory
Cloneable=yes
ClonedAt=NACLON                    ; else vats (infantry) or CloningFacility
ClonedAs=INIT

[ACAD]                             ; BuildingType
Academy.InfantryVeterancy=1.0      ; also Aircraft/Vehicle/BuildingVeterancy
Academy.Types=E1                   ; empty: every type
Academy.Ignore=E2
CloningFacility=yes                ; clones vehicles of its Naval=
```

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_veterancy.rs`、`rules/ares_production.rs`：TechnoTypeExt 和 BuildingTypeExt 读取（Ares `1003DFB0`、`1000DD40`）、RulesExt `VeteranFlashTimer` (`1002AB60`) 和 ClonedAt/CloningFacility 验证 (`100677B0`)。 EVA 提示与其他 EVA 参考绑定。
- `sim/ares_veterancy.rs`：`UpdateVeterancy`（`10046AF0`，挂钩`0x006FA054`）以及学院列表和奖金（`10022760`，`10020750`；挂钩`0x00446366`，`0x00445905`，`0x00448AB2`，`0x004491D5`和InitFromType挂钩，应用于`world_spawn/construction.rs`）。
- `sim/combat/record_kill.rs`：谁获得击杀经验（`1004EEF0`，钩子`0x00702E9D`）和添加经验（`1004EE30`）。
- `sim/production/factory.rs`：GetBuildSpeed (`10041D40`) 和 GetBuildTime (`10041AB0`)； `rules/ruleset.rs` HouseCostFactors：GetCostMult (`10041780`)； `sim/production/production_queue.rs`：KickOutClones（`100127C0`、钩子`0x00444DBC`、`0x004445F6`、`0x0044441A`、`0x004449DF`）。

## 未涵盖 <a id="not-covered"></a>

- 逆向工程有自己的链条（[ares-reverse-engineering.md](ares-reverse-engineering.md)）。
- `IKnowWhatImDoing` 是 VERA 的放置范围：预先放置的地图对象会跳过学院，因为它们是在其中读取的。
