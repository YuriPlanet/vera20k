---
layout: default
title: "可选的 Phobos 单位耗电"
lang: zh-CN
---

# Phobos 单位耗电

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

默认情况下只有建筑通过自身的 `[BuildingType] Power=` 产出或消耗电力。设置 `[General] UnitPowerDrain=yes` 后，步兵、载具和飞机在地图上时也会像 Phobos 的 `HouseExt::UpdateUnitPower` 那样，用各自的 `[TechnoType] Power=` 参与所属玩家的电力。该键存在于每个构建中：游戏规则、模式或地图含有它时，就会为该游戏开启 Phobos（[Phobos 开关](phobos.md#the-phobos-switch)）。没有该键或设为 `no` 时，单位的 `Power=` 不改变任何电力总量，保持原版行为。

```ini
[General]
UnitPowerDrain=false ; 布尔值，默认 false

[TechnoType]
Power=0              ; 整数，默认 0；正值为产出，负值为消耗
```

每个在场类型贡献 `Power × 数量`，数量取自原版按类型统计的在场计数器：载具 `+0x5564`、步兵 `+0x5578`、飞机 `+0x558C`，通过 `HouseClass::CountOwnedAndPresent`（`0x0049FAE0`）读取。单位进入 limbo 后会离开这些计数器，不再贡献；重新载入后恢复。正数总量计入产出，负数总量计入消耗，因此一种单位可以抵消另一种。单位数值在建筑的原生产出完成按生命值缩放、并在停电或抽电时归零之后加入，再参与低电力判断和 AI 备用电力计算；所以停电不会清掉单位自己的产出，单位的消耗也会计入低电力。

建筑继续走原有路径，不会重复计算。该扩展复用建筑已经读取的原生 `Power=` 字段，不涉及额外的 `[BuildingType]` 键。

## 单位上的电厂增强器

`PowerPlantEnhancer.AffectTypes` 同样作用于单位。当同阵营的一座活跃增强器命中在场的步兵、载具或飞机类型时，该类型每个存活实例都会用 `BuildingTypeExt::GetUnitPower` 替换原来的按数量基础贡献：

- 只增强正向产出：`max(Power, 0)` 先乘以所有命中增强器的 `Factor`，再加上各自的 `Amount`，最后钳制到 0；
- 消耗仍为 `max(-Power, 0)`，不会被增强器改变；
- `PowerPlantEnhancer.Range` 从单位位置开始计算，`MaxCount` 限制同类型增强器对单个实例的叠加数量；
- `PowerPlantEnhancer.PowerPlants` 是旧拼写；`AffectTypes` 在它之后读取，存在时替换整个列表。

只要有 `Range > 0` 的活跃增强器命中非建筑类型，VERA 每帧都会把该阵营电力标脏，对应 `HouseExt::RecheckUnitPower`：单位移入或移出范围时，即使没有新增、移除或换主，总量也可能变化。

来源：`src/Ext/House/Power.cpp` 的 `HouseExt::UpdateUnitPower`；`src/Ext/House/Hooks.cpp` 中 `HouseClass_UpdatePower_AfterBuildings` 的 `0x00508D8D` 钩子在原生建筑统计之后运行。`UnitPowerDrain` 开启时，Phobos 在 `RegisterGain`/`RegisterLoss` 跟踪钩子（`0x00502A80`、`0x005025F0`）中把所属 House 标记为需要重算电力；VERA 则在被统计单位的 Unlimbo、Limbo 和换主时使对应的电力状态失效。

## VERA20K 中的归属

- `rules/ruleset/general.rs` — `[General] UnitPowerDrain` 的读取与默认值。
- `rules/ruleset/config_hash.rs` — Phobos 配置块中的配置哈希。
- `rules/object_type.rs` — 单位共用的有符号 `Power=` 值，以及 `PowerPlantEnhancer.*` 字段。
- `rules/object_type/reader.rs` — 先读 `PowerPlantEnhancer.PowerPlants`，再读 `AffectTypes`；后者存在时替换前者。
- `sim/house_tracking.rs` — `HouseTracking::active_type_counts`，权威的在场按类型计数器。
- `sim/power_system.rs` — `unit_power_totals_for_house` 负责按数量基础值，`unit_power_totals_for_owner` 负责逐实例增强器替换，`unit_power_requires_recheck` 负责移动单位的重算标记。
- `sim/world/sim_house_ownership.rs` — 被统计单位加入、移除和换主时的电力失效，包括 limbo 中的换主，以及每帧增强器复核。

## 残留差异

- VERA 的共享技术类型读取器会为所有类别读取 `Power=`；这里只有在场的步兵、载具和飞机计数会使用它。其余非建筑类别上的 `Power=` 会被存储，但不产生电力效果；建筑仍走原生路径。
- 当原版按类型计数器大于该类型的存活实例数（例如某次移除尚未反映）时，Phobos 与 VERA 都只增强前 `count` 个实例；Phobos 按全局数组顺序取，VERA 按实体存储顺序取。存在正 `Range` 时被增强的单位可能不同，因此只在计数器滞后时产生电力差异。
- Phobos 可选的 `AI.Power` 与 `AI.Power.AffectedByEnhancers` 尚未移植。它们影响 AI 的 `PowerSurplus`，不影响本页描述的阵营产出/消耗总量；上文单位增强器修正已经移植。
