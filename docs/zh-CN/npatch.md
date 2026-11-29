---
layout: default
title: "可选的 NPatch 兼容性"
lang: zh-CN
---

# 可选的 NPatch 兼容性 <a id="optional-npatch-compatibility"></a>

[English](../npatch.md) · **简体中文** · [Deutsch](../de/npatch.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


NPatch 是尤里的复仇 (Yuri's Revenge) 的一个长期存在的二进制补丁，早于基于 DLL 的 Ares 和 Phobos 扩展。 VERA20K 实现了 Rust 中支持的行为。显式启用它：

```sh
cargo run --release --bin vera20k --features npatch
```

该功能编译为`rules::NPATCH_ENABLED`。没有它的构建会忽略扩展键并保持常规行为，就像没有 `phobos` 的构建一样。

`[General] VehicleParachute=`为空投的非步兵选择座舱盖，未设置时回落到`Parachute=`。步兵保留`Parachute=`。该名称使用保留的动画引用和资产加载所有者，包括空层保留和`none`清除。这遵循来自 [author-linked release drive](https://zhytat.ysepan.com/) 的 NPSE 2.0 #359 的 ReadGeneral (`0xC31005..0xC31017`) 和 ObjectClass::Paradrop (`0x5F5ADD`、`0xC2B0E4`、`0xC2FA75`、`0xC2F939`)。降落伞炸弹及其 `IsBomb=` 分支仍处于当前下降实施之外。

每个建筑物 `AIPlanningCount=` 在种子选择 (`0x5056C1 → 0xC2C331`) 之前重复符合条件的基本计划候选者。读写器存储一个字节；本机有符号循环比较重复计数 1-127，而零和高位计数保留一个条目。现有的规划者和 RNG 所有者处理生成的候选向量。

每个类型`AIBuildLimit=`使用现有的跟踪和生产计数所有者（`Factory_AI`，`0xC335A0..0xC33726`）限制AI生产。积极的限制包括 Limbo 工厂对象；非正限制将大小与两个计数器进行比较，零阻止该类型。达到上限即可清除现有选择，而无需推进基本计划。因此，封顶的建筑物可能会阻碍施工。

NPSE 的海军车辆选择使用现有的移动选择所有者。众议院更新按顺序询问陆地和海军渠道（`0xC33AB0`），共享收割机决策和团队选择。 Suggest_New_Object读取制作者频道(`0xC2F130`)；退出、放弃和构建限制拒绝清除相应的选择（`0xC33940`、`0xC33B50`、`0xC33570`）。这些路径需要 `npatch` 构建功能。

旧版`[General] EnableAIBuildLimitation=yes` 开关与`BuildLimit=`（NPExt ext173 读卡器`0xC2D132`、门`0xC2CF67`）进行相同的比较。它默认为否。这是与[older NPExt release](https://ppmforums.com/topic-29537/npatch-extended-finally-released/)的兼容性； NPSE #359 用 `AIBuildLimit=` 替换了全局开关。如果 VERA 规则集显式设置两者，则这两个约束在生产开始之前适用。清除选择不会跳过不满意的建筑规划节点或保证移动选择器选择无上限类型。

`[General] DisableParallelAIQueues=` 默认为否，需要 `npatch`。 NPatch Extended (ext173) 拼写相同的全局开关`DisableAIParallelProduction=`（“我们是否应该阻止人工智能工厂‘克隆’单位”）。 ext173 的 `ReadGeneral` 钩子到达 `0xC2BDDA..0xC2BDE7` 处的读取器，它在 `Rules+0x641` 处的 `EnableAIBuildLimitation` 之前写入 `Rules+0x640`； `0xC2D482` 控制相同的五个柜台。 VERA 首先读取 NPSE 名称，当 ext173 名称不存在或无法解析时，会转至 ext173 名称。 [PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) 讨论的 2022 时代修订版设置了每种类型的名称；这里只咨询`[General]`，因此类型部分键保持未读状态，而不是驱动此全局开关。 NPSE 本机读取器保留当前字节 (`0xC30303..0xC3031A`)；规则构造函数将其归零 (`0x66569B`)。如果是，Factory_AI 在兼容性、分配和建造之前保留五个房屋生产计数器之一（`0xC2F07C`）：飞机、陆地车辆、海军车辆、步兵和建筑物。仅由 `Naval=` 分割的车辆。现有的 House AI 生产所有者保存并散列这些计数器。

移动设备在其本地班级入学前缀处退出释放，之后的安置可能会失败； Unlimbo 成功后释放建筑物（`0xC33940`、`0xC2F184`、`0xC2F1A3`）。放弃在退款前释放所持有对象的房屋（`0xC2EFB4`）。启动失败和 PointerExpired 保留其保留。释放独立于开关运行，并将带符号的负计数钳位为零，与原始挂钩相匹配。

## 原始项目和作者 <a id="original-project-and-authors"></a>

VERA20K 实现了 Rust 中记录的行为。它既不加载也不修补`gamemd.exe`，并且不重新分发 NPatch 二进制文件。

NPatch (NewPatch) 是一个基于 RockPatch 的 YR 平台，由前 RockPatch 开发人员 **CnCVK (VK)** 创建。该项目有多个版本：

- **NPatch 1.00** - 原始版本，由 CnCVK 发布。
- **NPatch Extended (NPExt)** - 由 **LH_Mouse** 发布；它的手册是 NPExt #169 (2011)，感谢 pd 和 CnCVK。 VERA 的遗留`EnableAIBuildLimitation` 路径引用了NPExt `ext173` 阅读器（`0xC2D132`，门`0xC2CF67`）。
- **NPatch 特别版 (NPSE)** - CnCVK 的 NPatch 下载页面上的安装程序 #0020。 **NPSE 2.0 #359** 手册和变更日志由 **lydjjlyd** 撰写。
- **NPatch 秋季版 (NPAE)** - 安装程序 #0011 在同一页面上。

NPSE 2.0手册将其测试人员归功于**我爱二次元**、**蓝天白云fd**、**好人先升**、**行少**和**凌敏SHOS**。该手册及其版本是上述 `0xC3xxxx` 地址的来源。

简体中文：[扩展支持与原作者](zh-CN/credits.md)。

## 跨扩展兼容性 <a id="cross-extension-compatibility"></a>

Ares、Phobos 和 NPatch 是正交且可混合的。 Ares 存在于每个版本中，并且游戏的数据会将其打开 ([Ares](ares.md))；另外两个是构建功能：

```sh
cargo run --release --bin vera20k --features phobos,npatch
```

当 Ares 运行或编译其他功能时，每个实现的功能都必须保持工作。一条链可能依赖于另一个**功能自己的**状态（例如，只有 Phobos 类型读取的 Phobos 密钥），但它不能假设其他功能不存在，并且它不能重新拥有另一个功能已经拥有的状态。当两个扩展接触同一个本地站点时，其中一个扩展会凭借本地优先级获胜，而另一个则保留自己的所有者 - Phobos 辐射激活取代零售扩展，而零售替代则保留用于缺乏功能的构建，这是遵循的模式。

构建功能是按组合记录的：一个组合的保存无法加载到另一个组合中，因此混合构建永远不会读取由单扩展构建写入的保存。
