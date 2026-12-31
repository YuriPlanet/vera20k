---
layout: default
title: "可选的 Phobos AI 备用电力"
lang: zh-CN
---

# 可选的 Phobos AI 备用电力

这些键让电脑阵营在规划基地时留出一些备用电力。它们在每个构建里都生效：规则、模式或地图中出现任一 Phobos 键，就会为这局打开 Phobos（[Phobos 开关](phobos.md#the-phobos-switch)）；没有打开 Phobos 时，电脑阵营不留备用电力，与原版一致。

```ini
[AI]
EnablePowerSurplus=false          ; 布尔值
PowerSurplus=50                   ; 整数，原版自身的键
PowerSurplus.ScaleToDrainAmount=0 ; 整数
```

电脑阵营在建造耗电建筑之前，会检查自己的输出能否覆盖现有耗电加上新建筑的耗电；覆盖不了就先造一座电厂。原版在这次检查里会从输出中扣掉一个备用额度，但该额度恒为零，也从不使用自己的 `[AI] PowerSurplus=`（原版设为 50）。开启 `EnablePowerSurplus=yes` 后，备用额度取 `PowerSurplus`，阵营因此更早造电厂，缺电也更少。

当 `PowerSurplus.ScaleToDrainAmount` 大于零时，备用额度改为 `PowerSurplus` 乘以“阵营耗电 ÷ 该值”，以双精度计算后取整：耗电是该值两倍的阵营，保留两倍 `PowerSurplus` 的备用。耗电取阵营最近一次统计建筑得到的结果，新阵营为零。

来源：`src/Ext/Rules/Body.cpp` 中的 `RulesExt` 读取（`LoadBeforeTypeData`，钩子 0x679A15），以及 `src/Ext/House/Body.cpp` 中的 `HouseExt::CalculatePowerSurplus`——由 House 构造函数钩子（0x4F6532，同一文件）与 `HouseClass_UpdatePower_AfterBuildings`（0x508D8D，`src/Ext/House/Hooks.cpp`）调用。它写入 House 字段（+0x160B4），原版 `AI_Choose_Building` 会在 0x4FE6FC..0x4FE71D 处从输出中扣掉该值。

## VERA20K 的归属

- `rules/ruleset.rs` — 三处 `[AI]` 读取及其配置哈希。
- `rules/phobos_switch.rs` — Phobos 是否生效（`RuleSet::phobos`）。
- `sim/power_system.rs` — `PowerState::power_surplus`（House+0x160B4），以及它所缩放的耗电，在每次统计阵营建筑时更新。
- `sim/ai_base_building.rs` — 电厂检查。

## 残留

- Phobos 的 `AI.Power` 键尚未移植。没有它们时，Phobos 统计原版的耗电、执行原版的检查，VERA 也是如此。单位耗电是独立功能，见[单位耗电](phobos-unit-power.md)。
- 玩家离开调制解调器对战时，原版电脑会接管其基地，并再读取一次备用额度。这一步寻找耗电为负的建筑，因此永远找不到；VERA 自己的接管功能（[Computer Takeover](../en/computer-takeover.md)）省略了它。
