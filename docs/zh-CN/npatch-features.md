---
layout: default
title: "NPatch 功能与 NPExt 修复"
lang: zh-CN
---

# NPatch 功能与 NPExt 修复

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

本页介绍 NPatch 的功能路径，并索引 NPExt 缺陷修复链。总开关、存档与联网行为、原始项目及跨扩展规则见 [NPatch 兼容性](npatch.md)。

## 功能路径

`[General] VehicleParachute=` 为空投的非步兵选择伞盖，未设置时回退到 `Parachute=`；步兵仍用 `Parachute=`。该名称沿用既有的动画引用与资产加载所有者，包括空层保留与 `none` 清除。依据是 NPSE 2.0 #359 的 ReadGeneral（`0xC31005..0xC31017`）与 ObjectClass::Paradrop（`0x5F5ADD`、`0xC2B0E4`、`0xC2FA75`、`0xC2F939`），来自[作者提供的发布网盘](https://zhytat.ysepan.com/)。伞降炸弹及其 `IsBomb=` 分支不在当前伞降下降实现之内。

逐建筑的 `AIPlanningCount=` 在种子选择前重复合适的基地计划候选（`0x5056C1 → 0xC2C331`）。读取器只存一个字节；原生有符号循环比较会重复 1–127 次，而零和高位计数只保留一项。既有规划器与 RNG 所有者负责产生的候选向量。

逐类型的 `AIBuildLimit=` 用既有的已追踪与已生产计数所有者限制 AI 生产（`Factory_AI`，`0xC335A0..0xC33726`）。正的限额计入 limbo 工厂对象；非正限额用绝对值比对两个计数器，零则封锁该类型。达到上限会清除当前选择，但不推进基地计划。因此被封顶的建筑可能拖住建造。

NPSE 的海军载具选择沿用既有的机动选择所有者。House Update 依次询问陆地和海上通道（`0xC33AB0`），共用采矿车判定与队伍选择器。Suggest_New_Object 读取生产者的通道（`0xC2F130`）；退出、放弃和建造上限拒绝会清除相应选择（`0xC33940`、`0xC33B50`、`0xC33570`）。这些路径在游戏数据开启 NPatch 时运行（`rules::npatch_switch`）。

旧的 `[General] EnableAIBuildLimitation=yes` 开关把同一比较用于 `BuildLimit=`（NPExt ext173 读取器 `0xC2D132`，闸门 `0xC2CF67`）。它默认为否。这是与[较早的 NPExt 发行版](https://ppmforums.com/topic-29537/npatch-extended-finally-released/)的兼容；NPSE #359 用 `AIBuildLimit=` 取代了该全局开关。若 VERA 规则集显式同时设置两者，两条限制都会在生产开始前生效。清除选择既不会跳过未满足的建筑计划节点，也不保证机动选择器会挑到未封顶的类型。

`[General] DisableParallelAIQueues=` 默认为否；该键会开启 NPatch。NPatch Extended（ext173）把同一全局开关写作 `DisableAIParallelProduction=`（「是否应阻止 AI 工厂『克隆』单位」）。ext173 的 `ReadGeneral` 钩子到达 `0xC2BDDA..0xC2BDE7` 处的读取器，写入 `Rules+0x640`，紧挨着 `Rules+0x641` 处的 `EnableAIBuildLimitation`；`0xC2D482` 管控同样的五个计数器。VERA 先读 NPSE 名称，缺失或无法解析时回落到 ext173 名称。[PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) 讨论的 2022 年前后修订版按类型设置该名称；这里只查 `[General]`，因此类型节里的键会保持未读，而不会驱动这个全局开关。NPSE 原生读取器保留当前字节（`0xC30303..0xC3031A`）；Rules 构造函数把它清零（`0x66569B`）。为「是」时，Factory_AI 在兼容、分配与建造之前（`0xC2F07C`）预留五个房屋生产计数器之一：飞机、陆地载具、海军载具、步兵和建筑。只有载具会按 `Naval=` 拆分。既有的房屋 AI 生产所有者会保存并哈希这些计数器。

机动出口在其原生类别准入前缀处释放，之后放置失败也不会留下残留；建筑在成功 Unlimbo 后释放（`0xC33940`、`0xC2F184`、`0xC2F1A3`）。放弃会在退款前释放被持有对象的房屋（`0xC2EFB4`）。失败的启动与 PointerExpired 保留其预留。释放与开关无关，并把有符号负数计数钳到零，与原始钩子一致。

## 缺陷修复链（NPExt 变更日志）

NPatch 还承载了本实现采纳的 NPExt（NPatch Extended）缺陷修复：每条链修的都是原版游戏自带的缺陷，因此在开启 NPatch 数据时，它们是对原生行为有意、有记录的偏离，而不是对齐修复。清单及其策略见 [#3024](https://github.com/YuriPlanet/vera20k/issues/3024)。原版数据不会开启其中任何一条。另有两条无关的修正存在于每个构建：正在放出单位时被夺取的战争工厂仍会把单位放完（[#3593](https://github.com/YuriPlanet/vera20k/issues/3593)）；像夜鹰这样在地面被摧毁的 `Crashable=` 运输单位会让乘客出来，而不是把他们摔死（[#2958](https://github.com/YuriPlanet/vera20k/issues/2958)）。每项已实现的修复都在改动它的 Rust 代码旁记录其 issue、所采纳的 NPExt 变更条目，以及缺陷所在的原生位置。各条链按行为划分：

<a id="rules-and-repeated-ini-reads"></a>
<a id="superweapon-and-ai-strategy"></a>

- [NPatch 规则与 AI 修复](npatch-fixes-rules-ai.md) — 规则读取、超武与 AI 策略。

<a id="combat-target-order-fire-and-damage-eligibility"></a>
<a id="weapon-wave-and-projectile-source-path-and-range"></a>

- [NPatch 战斗与武器修复](npatch-fixes-combat.md) — 目标、命令、开火与伤害资格；武器、波与抛射物。

<a id="building-placement-construction-economy-and-sensors"></a>

- [NPatch 建筑与经济修复](npatch-fixes-buildings.md) — 放置、建造、经济与传感器。

<a id="movement-crash-ejection-garrison-and-lifecycle"></a>
<a id="capture-mind-control-lift-and-retaliation"></a>

- [NPatch 移动与控制修复](npatch-fixes-movement-control.md) — 移动、坠毁、弹出与驻军；夺取与心灵控制。

<a id="ui-presentation-audio-and-scenario-lifetime"></a>

- [NPatch 界面与场景修复](npatch-fixes-ui.md) — 界面、呈现、音频与场景生命周期。
