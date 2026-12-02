---
layout: default
title: "可选的 NPatch 兼容性"
lang: zh-CN
---

# 可选的 NPatch 兼容性

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

NPatch 是《尤里的复仇》上一款历史悠久的二进制补丁，比基于 DLL 的 Ares、Phobos 扩展更早。VERA20K 用 Rust 实现了它受支持的行为。需要显式启用：

```sh
cargo run --release --bin vera20k --features npatch
```

该特性编译为 `rules::NPATCH_ENABLED`。不带它的构建会忽略这些扩展键、保持原版行为，与不带 `phobos` 的构建相同。

`[General] VehicleParachute=` 为空投的非步兵选择伞盖，未设置时回退到 `Parachute=`；步兵仍用 `Parachute=`。该名称沿用既有的动画引用与资产加载所有者，包括空层保留与 `none` 清除。依据是 NPSE 2.0 #359 的 ReadGeneral（`0xC31005..0xC31017`）与 ObjectClass::Paradrop（`0x5F5ADD`、`0xC2B0E4`、`0xC2FA75`、`0xC2F939`），来自[作者提供的发布网盘](https://zhytat.ysepan.com/)。伞降炸弹及其 `IsBomb=` 分支不在当前伞降下降实现之内。

逐建筑的 `AIPlanningCount=` 会在种子选取之前重复符合条件的基地计划候选（`0x5056C1 → 0xC2C331`）。读取器只存一个字节；原生的有符号循环比较会重复 1–127 的计数，而 0 与最高位为 1 的计数只保留一项。生成的候选向量仍交给既有的规划器与 RNG 所有者处理。

逐类型的 `AIBuildLimit=` 借助既有的跟踪计数与已生产计数所有者限制 AI 生产（`Factory_AI`，`0xC335A0..0xC33726`）。正数上限会把 Limbo 中的工厂对象计入；非正上限则拿绝对值与两个计数器比较，0 直接禁止该类型。达到上限会清除当前选择，但不会推进基地计划，因此被限量的建筑可能拖住建造。

NPSE 的海军载具选择沿用既有的机动单位选择所有者。House 更新按顺序询问陆地与海军两条通道（`0xC33AB0`），共用收割机决策与队伍选择器。Suggest_New_Object 读取生产者的通道（`0xC2F130`）；离场、放弃与建造上限否决会清除对应的选择（`0xC33940`、`0xC33B50`、`0xC33570`）。这些路径都要求构建带 `npatch` 能力。

旧版的 `[General] EnableAIBuildLimitation=yes` 开关对 `BuildLimit=` 施加同一套比较（NPExt ext173 读取器 `0xC2D132`，门控 `0xC2CF67`），默认关闭。这是对[较早的 NPExt 版本](https://ppmforums.com/topic-29537/npatch-extended-finally-released/)的兼容；NPSE #359 已用 `AIBuildLimit=` 取代这个全局开关。若 VERA 的规则集显式同时设置两者，两条约束都会在生产开始前生效。清除选择既不会跳过未满足的建筑计划节点，也不保证机动单位选择器会挑到未达上限的类型。

`[General] DisableParallelAIQueues=` 默认关闭，且要求 `npatch`。NPatch Extended（ext173）把同一个全局开关写作 `DisableAIParallelProduction=`（“是否应阻止 AI 工厂‘克隆’单位”）。ext173 的 `ReadGeneral` 钩子在 `0xC2BDDA..0xC2BDE7` 处接到读取器，写入 `Rules+0x640`，紧挨着 `Rules+0x641` 的 `EnableAIBuildLimitation`；`0xC2D482` 门控同样的五个计数器。VERA 先读 NPSE 的名字，缺失或无法解析时再落到 ext173 的名字。[PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) 讨论的 2022 年修订版把该名字设为逐类型；这里只查 `[General]`，所以写在类型节里的键不会被读取，也不会驱动这个全局开关。NPSE 的原生读取器保留当前字节（`0xC30303..0xC3031A`），Rules 构造函数把它清零（`0x66569B`）。打开后，Factory_AI 会在兼容性、分配与建造之前先占用五个阵营生产计数器之一（`0xC2F07C`）：飞机、陆地载具、海军载具、步兵与建筑。只有载具按 `Naval=` 区分。既有的 House AI 生产所有者负责存档并哈希这些计数器。

机动单位在原生类准入前缀处就释放预留，此时后续放置还可能失败；建筑则在 Unlimbo 成功之后释放（`0xC33940`、`0xC2F184`、`0xC2F1A3`）。放弃会在退款之前释放所持对象的阵营（`0xC2EFB4`）。启动失败与 PointerExpired 会保留各自的预留。释放逻辑与开关无关，都会把有符号的负计数钳到零，与原版钩子一致。

## 原始项目与作者

VERA20K 用 Rust 实现文档记录的行为。它既不加载也不修补 `gamemd.exe`，也不再分发 NPatch 的二进制文件。

NPatch（NewPatch）是 **CnCVK（VK）** 基于 RockPatch 打造的 YR 平台，作者是前 RockPatch 开发者。该项目有多个版本：

- **NPatch 1.00** —— 最初的版本，由 CnCVK 发布。
- **NPatch Extended（NPExt）** —— 由 **LH_Mouse** 发布；手册为 NPExt #169（2011），其中致谢 pd 与 CnCVK。VERA 的旧版 `EnableAIBuildLimitation` 路径引用 NPExt `ext173` 读取器（`0xC2D132`，门控 `0xC2CF67`）。
- **NPatch Special Edition（NPSE）** —— CnCVK 的 NPatch 下载页上的安装包 #0020。**NPSE 2.0 #359** 的手册与变更日志由 **lydjjlyd** 撰写。
- **NPatch Autumn Edition（NPAE）** —— 同一页面上的安装包 #0011。

NPSE 2.0 手册致谢其测试者 **我爱二次元**、**蓝天白云fd**、**好人先昇**、**行少** 与 **凌敏SHOS**。该手册及其发布版本就是上文 `0xC3xxxx` 地址的来源。

简体中文：[扩展支持与原作者](../zh-CN/credits.md)。

<a id="cross-extension-compatibility"></a>
## 跨扩展兼容性

Ares、Phobos 与 NPatch 彼此正交、可以混用。Ares 存在于每个构建中，由游戏数据开启（[Ares](ares.md)）；另外两个是构建特性：

```sh
cargo run --release --bin vera20k --features phobos,npatch
```

无论 Ares 是否在运行、其他能力是否编译进来，每个已实现的功能都必须照常工作。一条链可以依赖另一个**能力自身**的状态（例如只有 Phobos 类型才会读取的 Phobos 键），但不得假设其他功能不存在，也不得重新占有另一个能力已经拥有的状态。当两个扩展触及同一处原生位置时，一方按原生优先级胜出，另一方保留自己的所有者——Phobos 的辐射激活取代原版激活、同时为缺少该能力的构建保留原版替代，就是要遵循的模式。

构建能力按组合记录：某个组合的存档无法在另一个组合中加载，所以混合构建永远不会读到单扩展构建写出的存档。
