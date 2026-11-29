---
layout: default
title: "Ares之国AI发电厂"
lang: zh-CN
---

# Ares之国AI发电厂 <a id="ares-country-ai-power-plants"></a>

[English](../ares-country-powerplants.md) · **简体中文** · [Deutsch](../de/ares-country-powerplants.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


Ares 取代了计算机房屋在电力不足时选择其拼接的发电厂的方式并将其纳入其基本计划，并 `[Country] AI.PowerPlants=` 列出了该房屋的候选者。每个构建都会在发布 `ares.mix` ([Ares](ares.md)) 的游戏中执行此操作；其他游戏保留选股权。

|关键|分辨率|
| --- | --- |
| `AI.PowerPlants=` | `HouseTypeExt::GetPowerplants @ 0x1001BD20` 在国家列表非空时回答该国的列表，否则该方的 `[General]` 植物：第 0 方 `GDIPowerPlant=`、第 1 方 `NodRegularPower=` 然后 `NodAdvancedPower=`、第 2 方 `ThirdPowerPlant=`，后面的方均无。普通国家阅读器`0x1001C5D0`在一次性`ParentCountry=`复制(`0x1001BDC0`)之后的每一遍(`0x1001C60C`)上读取它，因此孩子自己的列表取代了继承的列表，并且地图可以设置它。 |

消费者是`AI_Choose_Building`的电源接头：安装的DLL为每个房屋在`0x4FE782`（主体`0x1001DDC0`）处修补了六个字节，包括股票侧索引分支。替换保留 Ares CanBuild (`0x10021B00`) 回答 1 且房子拥有先决条件 (`0x10021CA0`) 的候选人，在 Scenario+`0x218` 上绘制一次 `Randomizer(0, count-1)` 并拼接该条目；对于一名幸存者，抽签不会从流中获取任何内容。当没有幸存下来时，它会拼接第一个候选者并记录“回落到第一个”。该选择会移动模拟器的 RNG 流，因此列表会在 `ares-country-powerplants-v1` 下输入状态哈希。

在零售数据上，没有国家设定密钥，因此拥有战斗实验室（NANRCT 的 `Prerequisite=NATECH,NACNST`）的苏联计算机公司随机拼接核反应堆或特斯拉反应堆，而股票 gamemd 总是拼接 NAPOWR。

## 消费者 <a id="consumers"></a>

- `sim::ai_base_building::power_plant_to_splice`：在股票短功率门（`0x4FE74D..0x4FE77C`）之后，它向`RuleSet::ares_power_plants`询问候选者，并通过`production::can_build`和`production::owns_prerequisites`过滤它们，然后如上所述进行抽选或回落。

## 残差 <a id="residuals"></a>

- 根本没有候选者的房子（一侧超过 2，或未设置 `[General]` 植物）本身就是一个致命错误（`0x1001DEF6`）； VERA 不拼接任何东西。
- 后备的调试日志行不会被写入。
