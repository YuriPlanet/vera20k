---
layout: default
title: "可选配Phobos AI备用电源"
lang: zh-CN
---

# 可选配Phobos AI备用电源

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

这些键使电脑阵营在规划其基地时保留一些备用电源。它们在每个版本中都可以工作：在规则、模式或地图中键入 Phobos 即可打开游戏中的 Phobos ([the Phobos switch](phobos.md#the-phobos-switch))，并且电脑阵营中没有 Phobos 时就没有备用电源，就像原始版本一样。

```ini
[AI]
EnablePowerSurplus=false          ; boolean
PowerSurplus=50                   ; integer, the original's own key
PowerSurplus.ScaleToDrainAmount=0 ; integer
```

在电脑阵营建造消耗电力的东西之前，它会检查其输出是否覆盖其消耗加上新建筑的消耗；如果没有，它首先建造一座发电厂。原始版本在该检查中从输出中扣除了备用金额，但将其保留为零，并且从不使用自己的 `[AI] PowerSurplus=`（原版集 50）。有了`EnablePowerSurplus=yes`，多余的电量就是`PowerSurplus`，因此阵营可以更快地建造工厂，并且更少出现电力不足的情况。

当`PowerSurplus.ScaleToDrainAmount`大于零时，备用量是`PowerSurplus`乘以阵营排水量超过该量，以双精度计算并削减为整数：阵营排水量是该量的两倍，则备用量是`PowerSurplus`的两倍。排水沟是阵营最后从其建筑物中计算出来的排水沟，而新阵营的排水沟为零。

来源：`RulesExt` 读取 `src/Ext/Rules/Body.cpp`（`LoadBeforeTypeData`，钩子 0x679A15）和 `src/Ext/House/Body.cpp` 中的 `HouseExt::CalculatePowerSurplus`，House 构造函数钩子（0x4F6532，同一文件）和 `HouseClass_UpdatePower_AfterBuildings`（0x508D8D，`src/Ext/House/Hooks.cpp`）运行。它写入原始`AI_Choose_Building`在0x4FE6FC..0x4FE71D处取下输出的House字段（+0x160B4）。

## VERA20K 拥有它的地方

- `rules/ruleset.rs` — 三个 `[AI]` 读取及其配置哈希。
- `rules/phobos_switch.rs` — Phobos是否播放 (`RuleSet::phobos`)。
- `sim/power_system.rs` — `PowerState::power_surplus` (House+0x160B4) 和它的排水沟，保存在阵营建筑的每个计数中。
- `sim/ai_base_building.rs` — 发电厂检查。

## 残差

- Phobos 的 `AI.Power` 键及其单位功耗 (`UnitPowerDrain`) 未移植。如果没有它们，Phobos 会计算原件的消耗量并进行原件的检查，就像 VERA 所做的那样。
- `HouseClass::ComputerTakeover` (0x50A5C0) 也读取备用量。只有原始的空调制解调器断开连接才调用它（0x5F031A），而 VERA 没有它的端口。
