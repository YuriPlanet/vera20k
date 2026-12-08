---
layout: default
title: "NPatch 兼容性"
lang: zh-CN
---

# NPatch 兼容性

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

NPatch 是《尤里的复仇》上一款历史悠久的二进制补丁，比基于 DLL 的 Ares、Phobos 扩展更早。VERA20K 用 Rust 实现了它受支持的行为。NPatch 存在于每个构建中，由游戏数据开启，和 Ares 一样：在规则各层、所选模式或地图中加入 `NPatch=yes` 即可开启该扩展；单个功能键只开启那一项功能。全局缺陷修复链需要 `NPatch=yes`。

```ini
[General]
NPatch=yes
```

`[General] NPatch=` 是显式总开关。`yes` 开启所有 NPatch 路径，即使没有任何 NPatch 专属键；`no` 即使存在这类键也全部关闭；缺省时交由下面的键判断。该键只是普通读取，它的存在本身不会开启 NPatch。日志会写明是这个答案，还是某个起决定作用的 NPatch 专属键。

这里的「NPatch」指整个家族：CnCVK 的原始 NPatch 及其 SE/AE 版、LH_Mouse 2011 年在它们之上做的 NPExt 扩展，以及当前的 NPSE 2.0 延续版。NPExt 比原始 NPatch 新，但比 NPSE 2.0 #359（2026-07-07）旧；`NPatch=yes` 开启的是已实现的家族，并不表示后续每个 NPSE 构建都已移植。

缺陷修复链更严格：`RuleSet::npatch_fixes` 只在 `NPatch=yes` 时开启。单个 NPatch 键开启它自己的功能路径（它指定的伞盖、AI 队列或建造上限行为），而不是每一项 NPExt 修复。`NPatch=no` 或总开关缺省时，修复保持关闭，但它们的自动功能探测仍会运行。

玩家的启动设置 `[VERA] NPatch=Auto|On|Off`（选项 → 游戏选项 → 扩展）是更强的外层答案，并从一次启动保留到下一次。**On** 启用所有 NPatch 功能与 NPExt 修复，连 `[General] NPatch=no` 也一并覆盖；**Off** 忽略总开关和所有功能键；**Auto** 沿用上面的数据答案。处理后的规则携带该设置，因此存档、回放和每个对端都会得到同一答案，实际生效的开关也纳入联网约定（`settings.npatch` 与 `settings.npatch_fixes`）；载入对局开始时还会比对地图或模式可能改变的 NPatch 答案。

没有总开关时，`rules::npatch_switch` 按对局、依据任何一个只有 NPatch 读取器才会读到的键来判断（`VehicleParachute`、`DisableParallelAIQueues` 或其 ext173 名称 `DisableAIParallelProduction`、`EnableAIBuildLimitation`、某个 TechnoType 的 `AIBuildLimit=`、某个 BuildingType 的 `AIPlanningCount=`、某个 SuperWeaponType 的 `Action=` 命名为 `NewIronCurtain`、`NewChronoSphere` 或 `NewChronoWarp`、`OverlayWalls`、`PlayableCountries`、`SideGateOne/Two`）。原版数据一个都不含，因此原版对局按 gamemd 运行。这里没有构建特性：直接 `cargo run` 就带有这段代码，随包提供 `NPatch=yes` 或 NPatch 键的 mod 就会按 NPatch 运行。

较早的自动示例依然有效：

```ini
[General]
VehicleParachute=VEHCHUTE
DisableParallelAIQueues=no
```

处理各趟读取的键会随处理后的规则一起传递（`ProcessedRulesLayers::npatch_inputs`），因此存档、回放和每个对端都从同一批文件得出同一答案。在开关出现之前写下的存档会以空读取列表转换，并保持 NPatch 关闭，与当时这些对局的玩法一致（[存档兼容性](save-compatibility.md) 列出了每种布局）。

## 功能

功能路径见 [NPatch 功能与 NPExt 修复](npatch-features.md)，该页也按行为索引 NPExt 缺陷修复链。

- `VehicleParachute=` 为空投的非步兵选择伞盖。
- `AIPlanningCount=`、`AIBuildLimit=`、`EnableAIBuildLimitation=` 与
  `DisableParallelAIQueues=` 覆盖 AI 规划、生产上限与生产队列。
- `[Sides]`、`SideGateOne/Two`、`OverlayWalls` 与 `PlayableCountries` 覆盖无 Ares 时的额外阵营。
- NPExt 缺陷修复链按行为索引，涵盖规则读取到场景生命周期。

## 原始项目与作者

VERA20K 用 Rust 实现文档所述行为。它既不加载也不修补 `gamemd.exe`，也不重新分发 NPatch 二进制文件。

NPatch（NewPatch）是由前 RockPatch 开发者 **CnCVK（VK）** 创建的、基于 RockPatch 的 YR 平台。该项目有多个版本：

- **NPatch 1.00** —— 由 CnCVK 发布的原始版本。
- **NPatch Extended（NPExt）** —— 由 **LH_Mouse** 于 2011 年 1 月作为 NPatch SE/AE 的扩展发布；其手册为 NPExt #169（2011），并致谢 pd 与 CnCVK。它比原始 NPatch 新，但比 NPSE 2.0 旧。VERA 的旧版 `EnableAIBuildLimitation` 路径引用 NPExt 的 `ext173` 读取器（`0xC2D132`，闸门 `0xC2CF67`）。
- **NPatch Special Edition（NPSE）** —— CnCVK 的 NPatch 下载页上的安装包 #0020。**NPSE 2.0 #359** 的手册与变更日志由 **lydjjlyd** 撰写；其最新条目日期为 2026-07-07。
- **NPatch Autumn Edition（NPAE）** —— 同一页面上的安装包 #0011。

NPSE 2.0 手册致谢其测试者 **我爱二次元**、**蓝天白云fd**、**好人先昇**、**行少** 与 **凌敏SHOS**。该手册及其发行版是上文 `0xC3xxxx` 地址的来源。

简体中文：[扩展支持与原作者](credits.md)。

<a id="cross-extension-compatibility"></a>
## 跨扩展兼容性

Ares、Phobos 与 NPatch 彼此正交、可以混用。Ares 与 NPatch 存在于每个构建中，由游戏数据开启（[Ares](ares.md)、`rules::npatch_switch`），Phobos 已移植的部分也是如此；Phobos 的其余部分尚未移植，因此没有构建包含它（[Phobos](phobos.md)）。

无论 Ares 是否在运行、其他能力是否编译进来，每个已实现的功能都必须照常工作。一条链可以依赖另一个**能力自身**的状态（例如只有 Phobos 类型才会读取的 Phobos 键），但不得假设其他功能不存在，也不得重新占有另一个能力已经拥有的状态。当两个扩展触及同一处原生位置时，一方按原生优先级胜出，另一方保留自己的所有者——Phobos 的辐射激活取代原版激活、同时为缺少该能力的构建保留原版替代，就是要遵循的模式。

构建能力按组合记录：某个组合的存档无法在另一个组合中加载，所以混合构建永远不会读到单扩展构建写出的存档。NPatch 在成为逐局开关后离开了该矩阵：每个构建都携带它，带 NPatch 键的对局通过规则摘要而非构建标记与原版对局区分。仍带 `npatch` 特性的构建写出的存档会写明该能力，并被当前构建拒绝，同时指出不匹配之处。
