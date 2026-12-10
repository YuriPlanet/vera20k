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

来源：`src/Ext/House/Power.cpp` 的 `HouseExt::UpdateUnitPower`；`src/Ext/House/Hooks.cpp` 中 `HouseClass_UpdatePower_AfterBuildings` 的 `0x00508D8D` 钩子在原生建筑统计之后运行。`UnitPowerDrain` 开启时，Phobos 在 `RegisterGain`/`RegisterLoss` 跟踪钩子（`0x00502A80`、`0x005025F0`）中把所属 House 标记为需要重算电力；VERA 则在被统计单位的 Unlimbo、Limbo 和换主时使对应的电力状态失效。

## VERA20K 中的归属

- `rules/ruleset/general.rs` — `[General] UnitPowerDrain` 的读取与默认值。
- `rules/ruleset/config_hash.rs` — Phobos 配置块中的配置哈希。
- `rules/object_type.rs` — 单位共用的有符号 `Power=` 值。
- `sim/house_tracking.rs` — `HouseTracking::active_type_counts`，权威的在场按类型计数器。
- `sim/power_system.rs` — `unit_power_totals_for_house` 以及建筑总量之后的合并。
- `sim/world/sim_house_ownership.rs` — 被统计单位加入、移除和换主时的电力失效，包括 limbo 中的换主。

## 残留差异

- Phobos 在 `i64` 中合并建筑与单位贡献，最后把每个总量钳制到 `i32`；VERA 先把单位小计钳制到 `i32`，再加到已经是 32 位的建筑总量。只有异常总量超出 `i32` 范围时才会出现差异。
- VERA 的共享技术类型读取器会为所有类别读取 `Power=`；这里只有在场的步兵、载具和飞机计数会使用它。其余非建筑类别上的 `Power=` 会被存储，但不产生电力效果；建筑仍走原生路径。
- Phobos 的 `PowerPlantEnhancer.AffectTypes` 修正和 `AI.Power` 尚未移植；总量只使用每个类型的基础 `Power`。
