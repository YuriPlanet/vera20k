---
layout: default
title: "Ares 国家 AI 电厂"
lang: zh-CN
---

# Ares 国家 AI 电厂

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当电脑阵营电力不足、需要往基地计划里拼接一座电厂时，Ares 替换了它的挑选方式，`[Country] AI.PowerPlants=` 则列出该阵营的候选。随游戏提供 `ares.mix` 时，每个构建都这样做（[Ares](ares.md)）；其他游戏保留原版的挑法。

| 键 | 取值方式 |
| --- | --- |
| `AI.PowerPlants=` | 列表非空时由 `HouseTypeExt::GetPowerplants @ 0x1001BD20` 返回该国家的列表，否则用该阵营的 `[General]` 电厂：阵营 0 取 `GDIPowerPlant=`，阵营 1 先取 `NodRegularPower=` 再取 `NodAdvancedPower=`，阵营 2 取 `ThirdPowerPlant=`，更靠后的阵营没有。通用国家读取器 `0x1001C5D0` 在每一趟读取中都读它（`0x1001C60C`），紧跟在一次性的 `ParentCountry=` 拷贝（`0x1001BDC0`）之后，因此子国自己的列表会替换继承来的列表，地图也能设置它。 |

使用它的是 `AI_Choose_Building` 的电源拼接：安装的 DLL 为每个阵营在 `0x4FE782` 处改写六个字节（主体 `0x1001DDC0`），原版的阵营索引分支也一并覆盖。替换后的逻辑保留 Ares CanBuild（`0x10021B00`）回答 1、且阵营已拥有其先决条件（`0x10021CA0`）的候选，在 Scenario+`0x218` 上抽取一次 `Randomizer(0, count-1)` 并拼接该条；若只剩一个候选，这次抽取不从随机流里取任何东西。一个都不剩时，它拼接第一个候选并记录 “Fall back to the first one”。这个选择会移动模拟器的 RNG 流，因此该列表以 `ares-country-powerplants-v1` 的名义进入状态哈希。

在原版数据里没有任何国家设置该键，因此拥有战斗实验室（NANRCT 的 `Prerequisite=NATECH,NACNST`）的苏联电脑阵营会随机拼接核反应堆或特斯拉反应堆，而原版 gamemd 总是拼接 NAPOWR。

## 使用方

- `sim::ai_base_building::power_plant_to_splice`：经过原版的电力不足门控（`0x4FE74D..0x4FE77C`）后，它向 `RuleSet::ares_power_plants` 取候选，用 `production::can_build` 与 `production::owns_prerequisites` 过滤，再按上面的规则抽取或回落。

## 残留

- 完全没有候选的阵营（阵营号超过 2，或 `[General]` 电厂未设置）在原生代码里是致命错误（`0x1001DEF6`）；VERA 则不拼接任何东西。
- 回落时的调试日志行不会写出。
