---
layout: default
title: "NPatch 功能与 NPExt 修复"
lang: zh-CN
---

# NPatch 功能与 NPExt 修复

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

本页介绍 NPatch 的功能路径（含无 Ares 时的额外阵营），并索引 NPExt 缺陷修复链。总开关、存档与联网行为、原始项目及跨扩展规则见 [NPatch 兼容性](npatch.md)。

## 功能路径

`[General] VehicleParachute=` 为空投的非步兵选择伞盖，未设置时回退到 `Parachute=`；步兵仍用 `Parachute=`。该名称沿用既有的动画引用与资产加载所有者，包括空层保留与 `none` 清除。依据是 NPSE 2.0 #359 的 ReadGeneral（`0xC31005..0xC31017`）与 ObjectClass::Paradrop（`0x5F5ADD`、`0xC2B0E4`、`0xC2FA75`、`0xC2F939`），来自[作者提供的发布网盘](https://zhytat.ysepan.com/)。伞降炸弹及其 `IsBomb=` 分支不在当前伞降下降实现之内。

SuperWeaponType 的 `Action=` 命名为 `NewIronCurtain`、`NewChronoSphere` 或 `NewChronoWarp` 时按原样保留。NPatch Extended ext173 在 `0x474F2E` 把 `ReadAction474EE0` 的尾部替换为跳到 `0xB93E00` 自有表的指令，并接受这些名称；释放查找匹配同一字符串，若按原版的 `None` 回退，会让图标在单元格 (0,0) 处发射并消耗充能。该名称同时是 NPatch 功能键，因此 `NPatch=Off` 与 `[General] NPatch=no` 会丢弃它，原版对局保持 `None`。光标使用原版 IronCurtain/Chronosphere 帧；NPatch 的动画光标帧不在 YR 的鼠标形状图集内，仍是残余。

逐建筑的 `AIPlanningCount=` 在种子选择前重复合适的基地计划候选（`0x5056C1 → 0xC2C331`）。读取器只存一个字节；原生有符号循环比较会重复 1–127 次，而零和高位计数只保留一项。既有规划器与 RNG 所有者负责产生的候选向量。

逐类型的 `AIBuildLimit=` 用既有的已追踪与已生产计数所有者限制 AI 生产（`Factory_AI`，`0xC335A0..0xC33726`）。正的限额计入 limbo 工厂对象；非正限额用绝对值比对两个计数器，零则封锁该类型。达到上限会清除当前选择，但不推进基地计划。因此被封顶的建筑可能拖住建造。

NPSE 的海军载具选择沿用既有的机动选择所有者。House Update 依次询问陆地和海上通道（`0xC33AB0`），共用采矿车判定与队伍选择器。Suggest_New_Object 读取生产者的通道（`0xC2F130`）；退出、放弃和建造上限拒绝会清除相应选择（`0xC33940`、`0xC33B50`、`0xC33570`）。这些路径在游戏数据开启 NPatch 时运行（`rules::npatch_switch`）。

旧的 `[General] EnableAIBuildLimitation=yes` 开关把同一比较用于 `BuildLimit=`（NPExt ext173 读取器 `0xC2D132`，闸门 `0xC2CF67`）。它默认为否。这是与[较早的 NPExt 发行版](https://ppmforums.com/topic-29537/npatch-extended-finally-released/)的兼容；NPSE #359 用 `AIBuildLimit=` 取代了该全局开关。若 VERA 规则集显式同时设置两者，两条限制都会在生产开始前生效。清除选择既不会跳过未满足的建筑计划节点，也不保证机动选择器会挑到未封顶的类型。

`[General] DisableParallelAIQueues=` 默认为否；该键会开启 NPatch。NPatch Extended（ext173）把同一全局开关写作 `DisableAIParallelProduction=`（「是否应阻止 AI 工厂『克隆』单位」）。ext173 的 `ReadGeneral` 钩子到达 `0xC2BDDA..0xC2BDE7` 处的读取器，写入 `Rules+0x640`，紧挨着 `Rules+0x641` 处的 `EnableAIBuildLimitation`；`0xC2D482` 管控同样的五个计数器。VERA 先读 NPSE 名称，缺失或无法解析时回落到 ext173 名称。[PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) 讨论的 2022 年前后修订版按类型设置该名称；这里只查 `[General]`，因此类型节里的键会保持未读，而不会驱动这个全局开关。NPSE 原生读取器保留当前字节（`0xC30303..0xC3031A`）；Rules 构造函数把它清零（`0x66569B`）。为「是」时，Factory_AI 在兼容、分配与建造之前（`0xC2F07C`）预留五个房屋生产计数器之一：飞机、陆地载具、海军载具、步兵和建筑。只有载具会按 `Naval=` 拆分。既有的房屋 AI 生产所有者会保存并哈希这些计数器。

机动出口在其原生类别准入前缀处释放，之后放置失败也不会留下残留；建筑在成功 Unlimbo 后释放（`0xC33940`、`0xC2F184`、`0xC2F1A3`）。放弃会在退款前释放被持有对象的房屋（`0xC2EFB4`）。失败的启动与 PointerExpired 保留其预留。释放与开关无关，并把有符号负数计数钳到零，与原始钩子一致。

## 无 Ares 时的额外阵营

`[Sides]` 已注册第四及之后的阵营；国家的 `Side=` 选择它。NPatch 开启而 Ares 关闭时，VERA 从 Side 3 开始读取同一个 Ares 每阵营节。节名就是 `[Sides]` 的键（`[Fourth]`、`[Fifth]`……），字段使用 Ares 原名：

```ini
[Sides]
...
Fourth=x
Fifth=y

[Fourth]
Crew=PLA
Engineer=PLAENG
Technician=PLATECH
DefaultDisguise=PLA
SurvivorDivisor=100
AI.BaseDefenses=FACAN,FASAM
AI.BaseDefenseCounts=25,22,6
ParaDrop.Types=PLA
ParaDrop.Num=8
EVA.Tag=...
Sidebar.MixFileIndex=4
CampaignScore.Background=...
CampaignScore.Name=...
CampaignScore.Transmission=...
CampaignScore.Score=...
MultiplayerScore.Background=...
MultiplayerScore.Name=...
MultiplayerScore.Sidebar=...
MultiplayerScore.Palette=...
ToolTipColor=...
MessageTextColor=...

[Fifth]
Crew=...
Sidebar.MixFileIndex=5
```

这些不是 NPatch 的别名：Ares 开启时按同样的键读取；两个扩展都关闭时一个也不读，保留原版路径。`Sidebar.MixFileIndex=4` 加载 `sidec04.mix`，`5` 加载 `sidec05.mix`，以此类推；未写时使用该阵营的初始化值（Side 3 及之后为尤里行）。不再有 NPatch 的 `Fourth*`、`FourthLoad`、`[Maximums] _StillUseYuriUI`、EVAMD `Fourth=`、S04/MP04 或 `sidec04` 默认回退；需要非原版文件或颜色时，在该阵营的 Ares 节里直接写对应键。

`NPatch=yes`、启动设置 **On**，或任意一个 NPatch 专属键会开启额外阵营读取器。仅有 Ares SideExt 键不会开启 NPatch，因此 Ares mod 不会被误判为 NPatch。

NPatch 只补 Ares 没有的选项：

```ini
[General]
; 第三及之后的 Side 使用按索引的列表（Side 0/1 保留原版门）
SideGateOne=,,YAGATE,FGATE,XGATE
SideGateTwo=,,YAGATE,FGATE,XGATE
OverlayWalls=2,26,243,250,6
PlayableCountries=9
```

`OverlayWalls` 按索引为各阵营指定墙体覆盖物。每项填写 0 到 65534 的十进制整数，即运行中的游戏可注册的覆盖物编号；`65535` 是无覆盖物哨兵值，和无效项一样会使整条设置被忽略。任一项为空或无效时，游戏会忽略整条设置，保留原有映射。有效列表末尾未列出的阵营沿用原版的 GAWALL、NAWALL、尤里墙和第四墙默认值。同一列表也回答普通墙体查询与火花碰撞。`SideGateOne/Two` 是按 Side 索引的门列表：空的逗号位保留索引，因此 `SideGateOne=,,YAGATE,FGATE,XGATE` 把 `YAGATE` 放在 Side 2、`FGATE` 放在 Side 3、`XGATE` 放在 Side 4。门的覆盖物等于该 Side 的 `OverlayWalls` 项时，门才能站在自己房屋的墙上；对应覆盖物的受损墙可以重建。`PlayableCountries` 是 Random 抽取可到达的最高 Country 索引；缺省保留原版 `9`。它同时限制原版抽取和 NPatch 开启时的 Ares 加权抽取。这些键只属于 NPatch，出现即开启 NPatch；上面的额外阵营 Ares 键不会。

没有 Ares 时，AIMD 的 `AITriggerTypes` 阵营标记沿用同一套 Ares 映射：标记 `N` 只接纳阵营索引 `N-1`，因此第四个标记接纳阵营 3；原版仍把 1-3 之外的标记视为不受限。存档会保留每个房屋的阵营索引；把第四及之后阵营的存档载入到分配阵营更少的规则时，会在房屋恢复前被拒绝，而不是越过重建的注册表去索引。

## 缺陷修复链（NPExt 变更日志）

NPatch 还承载了本实现采纳的 NPExt（NPatch Extended）缺陷修复：每条链修的都是原版游戏自带的缺陷，因此在开启 NPatch 数据时，它们是对原生行为有意、有记录的偏离，而不是对齐修复。清单及其策略见 [#3024](https://github.com/YuriPlanet/vera20k/issues/3024)。原版数据不会开启其中任何一条。[修复原版游戏性缺陷](../en/original-bug-fixes.md)不需要 NPatch 就会启用其中许多条，包括第 29 项：像夜鹰这样在地面被摧毁的 `Crashable=` 运输单位会让乘客出来，而不是把他们摔死（[#2958](https://github.com/YuriPlanet/vera20k/issues/2958)）。该选项还启用 VERA 对 [#2949](https://github.com/YuriPlanet/vera20k/issues/2949) 的较窄形式（只让左右两侧各有炮管的车辆的单发射击左右交替），以及一条 NPatch 没有的 VERA 修正：正在放出单位时被夺取的战争工厂仍会把单位放完（[#3593](https://github.com/YuriPlanet/vera20k/issues/3593)）。在有这个选项之前，这三条在每个构建中都生效。每项已实现的修复都在改动它的 Rust 代码旁记录其 issue、所采纳的 NPExt 变更条目，以及缺陷所在的原生位置。各条链按行为划分：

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
