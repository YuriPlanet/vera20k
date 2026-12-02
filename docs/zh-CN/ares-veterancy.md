---
layout: default
title: "可选的 Ares 经验、学院、建造时间与克隆"
lang: zh-CN
---

# 可选的 Ares 经验、学院、建造时间与克隆

当对局按 Ares 运行（[Ares](ares.md)）时，每个构建都允许类型自行决定：如何获得经验、晋升带来什么、建造要多长时间、在哪里克隆。其他对局保留原版的击杀奖励（`0x00702E9D`）、晋升判定（`0x006FA054`）、`Time_To_Build`（`0x006F47A0`）、FactoryPlant 系数（`0x0050BEB0`）与克隆缸循环。

```ini
[AudioVisual]
VeteranFlashTimer=0                ; 老兵的闪示（精英：EliteFlashTimer）

[APC]                              ; 任意 TechnoType
Promote.VeteranType=APC2           ; 晋升时原地转换
Promote.VeteranExperience=0.5      ; 转换后追加，有上限
Promote.IncludePassengers=yes      ; 可训练的乘客共享该等级
Promote.VeteranFlash=10            ; 另有 Promote.EliteType/Experience/Flash
EVA.VeteranPromoted=none           ; 默认 EVA_UnitPromoted
Experience.PromotePassengers=yes   ; 另有 FromPassengers、PassengerModifier、
Experience.SpawnModifier=1.0       ;   SpawnOwnerModifier、MindControl*Modifier、
Experience.FromAirstrike=no        ;   FromAirstrike、AirstrikeModifier
BuildTime.Speed=0.5                ; 另有 Cost、LowPowerPenalty、MinLowPower、
FactoryPlant.Multiplier=1.0        ;   MaxLowPower、MultipleFactory
Cloneable=yes
ClonedAt=NACLON                    ; 否则为培养槽（步兵）或克隆设施
ClonedAs=INIT

[ACAD]                             ; BuildingType
Academy.InfantryVeterancy=1.0      ; 另有 Aircraft/Vehicle/BuildingVeterancy
Academy.Types=E1                   ; 留空表示所有类型
Academy.Ignore=E2
CloningFacility=yes                ; 克隆其 Naval= 指定的载具
```

## VERA20K 的归属

- `rules/ares_veterancy.rs`、`rules/ares_production.rs`：TechnoTypeExt 与 BuildingTypeExt 的读取（Ares `1003DFB0`、`1000DD40`）、RulesExt 的 `VeteranFlashTimer`（`1002AB60`）与 ClonedAt/CloningFacility 校验（`100677B0`）。EVA 提示与其他 EVA 引用一起绑定。
- `sim/ares_veterancy.rs`：`UpdateVeterancy`（`10046AF0`，钩子 `0x006FA054`）以及学院列表与加成（`10022760`、`10020750`；钩子 `0x00446366`、`0x00445905`、`0x00448AB2`、`0x004491D5` 及 InitFromType 钩子，作用于 `world_spawn/construction.rs`）。
- `sim/combat/record_kill.rs`：谁获得击杀经验（`1004EEF0`，钩子 `0x00702E9D`）与 `AddExperience`（`1004EE30`）。
- `sim/production/factory.rs`：`GetBuildSpeed`（`10041D40`）与 `GetBuildTime`（`10041AB0`）；`rules/ruleset.rs` 的 HouseCostFactors：`GetCostMult`（`10041780`）；`sim/production/production_queue.rs`：`KickOutClones`（`100127C0`，钩子 `0x00444DBC`、`0x004445F6`、`0x0044441A`、`0x004449DF`）。

## 未涵盖

- 逆向工程自成一条链（[ares-reverse-engineering.md](ares-reverse-engineering.md)）。
- `IKnowWhatImDoing` 是 VERA 的放置范围：预置的地图对象会跳过学院，因为学院加成是在该范围内读取的。
