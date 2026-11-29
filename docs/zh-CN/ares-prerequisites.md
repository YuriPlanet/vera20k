---
layout: default
title: "可选的Ares一般先决条件"
lang: zh-CN
---

# 可选的Ares一般先决条件 <a id="optional-ares-generic-prerequisites"></a>

[English](../ares-prerequisites.md) · **简体中文** · [Deutsch](../de/ares-prerequisites.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


发行 `ares.mix` 的游戏在每个构建 ([Ares](ares.md)) 中都使用这个 Rust 原生先决条件子集。其他游戏保留零售先决条件，包括`PrerequisiteProcAlternate`，并忽略`[GenericPrerequisites]`和Ares的其他通用备用列表。此支持不提供模组的规则、地图或资源。

```ini
[GenericPrerequisites]
custom=A,B

[General]
PrerequisiteCustomAlternate=TANK,INF

[UNIT]
Prerequisite=custom
```

成员建筑和替代技术类型必须已在读取点注册；未知名称将被跳过而不分配类型。自有成员建筑或替代类型满足`custom`。正常的人类先决条件清单需要每项条目；人工智能计划建设检查会忽略替代方案。替代计数使用构造函数到析构函数的所有权，因此临时对象、工厂持有的产品和传输的单元仍然有效。

保留的规则目录以`POWER`、`FACTORY`、`BARRACKS`、`RADAR`、`TECH`和`PROC`开头；自定义组按照注册顺序排列，完整索引从 6 开始。 Ares 在名称冲突时先解析 BuildingTypes；零售首先解析其六个组名称。组查找是 ASCII 大小写不敏感的，并且成员引用不会递归扩展。

每一遍读取一般成员、通用成员，然后是一般候补成员。对于`custom`，这些键是`[General] PrerequisiteCustom`、`[GenericPrerequisites] custom` 和`[General] PrerequisiteCustomAlternate`。 General 后缀将名称小写，仅将首字母 ASCII 字母大写。部分/关键读数保持精确大小写；注册保留第一组拼写。列表使用共享的 2048 字节读取器和仅逗号标记。缺失/空读保留先前的值；非空读取会替换它们，包括仅逗号列表和所有未知列表。存储的组名称限制为 31 个字节。

特定的建筑要求接受正的活动计数。否则，已安装的升级可以通过其声明的 `PowersUpBuilding` 主机进行资格认证：该主机需要在其三个插槽中的任何一个中具有正的活动计数和匹配的安装类型。 Ares 后备扫描所有匹配的主机，不会过滤健康状况、边缘状态、在线、销售或单独的升级计数字段。这适用于直接要求和直接小组成员。

匹配备用生命周期回调请求现有的 House 技术树和侧边栏通过 Foot Put，到达非建筑发现尾部、移动销毁和所有权变更；所有权变更要求两院。在普通的切换和 Rust 保存/加载过程中，该目录仍然保留在规则注册表中。破坏性场景重置会重建六个默认值。定义输入模拟配置哈希；房屋数量和侧边栏会员资格仍归其现有所有者所有。

## 清单、底片、剧院和被盗技术 <a id="lists-negatives-theaters-and-stolen-technology"></a>

TechnoTypeExt `LoadFromINIFile` (`1003DFB0`) 在 `Survivor.*` 键后读取：`Prerequisite.Lists`（默认读取整数，默认当前计数减一，至少为 0，加一；向量增长或截断）、`Prerequisite.List0`..`Prerequisite.List<n>` 通过与 `Prerequisite=`、`Prerequisite.Negative` 相同的 Parse `100085F0`，然后 `Prerequisite.RequiredTheaters`（非空值替换all-theaters 构造函数掩码及其名称的 FindTheater 位），以及 CameoPalette 之后的 `Prerequisite.StolenTechs` （非空值将集合替换为低于 32 的每个标记的 `atoi`）。列表 0 是 `ObjectType::prerequisite`：Ares 使用股票读取已经使用的解析器将 `Prerequisite=` 解析到其中，并且一旦 CanBuild、规划器检查和发电厂选择被替换，股票列表的股票读取器就不再保留。列表 1.. 和其他密钥位于 `AresPrerequisiteRules` (`rules::ares_techno_type`) 中，与 Ares 类型数据一起保存，并在恢复时对照注册表进行检查。

`production::requirements_met` (`RequirementsMet @ 10021FF0`) 答案，按 DLL 顺序：对于面具之外的场景剧院无法构建；当房屋拥有任何`Prerequisite.Negative`条目时禁止（HouseOwnsAny `100081E0`）；对于逆向工程类型被覆盖；当房屋的 HouseExt StolenTech 缺少必需的位时，不完整；然后是现有的覆盖、实验室、技术级别、被盗端技术、房屋、工厂所有者、外壳和技术级别答案。 CanBuild (PrereqValidate `10021B00`) 拒绝完成以下的所有答案；实验室恩惠选择仍然只选择“禁止”和“不完整”。 `production::owns_prerequisites`（`PrerequisitesMet @ 10021CA0`，人类分支和AI发电厂过滤器）和规划者的`prerequisites_satisfied`（钩`0x505360` -> `10024520` -> `PrerequisitesListed @ 10021C50`）接受任何一个完全满足的列表。 `SpyEffect.StolenTechIndex` 提供位 (`docs/ares-infiltration.md`)。

残差：Ares 构造函数将列表向量留空，直到第一次读取规则部分（初始化 `1003DEC0` 将其大小调整为 1），因此，没有任何部分的列出类型本身就不会与列表匹配； VERA 始终具有列表 0（对于此类类型为空）。这样的类型保留`TechLevel=-1`，因此人类无法以任何方式构建它；只有计划者可以有所不同。解析器和剧院日志不会被写入。

## 证据和界限 <a id="evidence-and-bounds"></a>

[native control documentation](../tools/rules_oracle/ares_prerequisites.md)链接再现命令、[57-control corpus](../tools/rules_oracle/ares_prerequisites.json)和[binary identities and execution boundaries](../tools/rules_oracle/ares_prerequisites.meta.json)。原始 Ares 3.0 指令建立解析器/加载行为、拥有/计划检查、安装升级回退、清除/默认生命周期和 11 个备用刷新挂钩控件。这些控件提供注册表、计数器、已安装的插槽、ReadString 结果和选定的运行时服务。整个安装、放置、销毁、发现和所有权转换不是由这些组件控件执行的。调用者排序取决于指令读取。在检查的先决条件主体中没有发生 RNG 绘制、计时器写入或分离调用；支持构造函数和销毁保留它们自己的生命周期效果。

所选范围是新匹配，规则/类型加载在成员资格查询之前完成，并在游戏期间修复了备用成员资格。剩余：Ares 保存初始化标志并缓存每种类型的备用成员资格；恢复本机缓存或在填充 INI 后重新读取它超出了既定的范围。此类加载/重读可能会影响以后的刷新请求，并使侧边栏或生产资格失效。 Rust 目录持久性不演示本机缓存保存或实时重读奇偶校验。

物理 INI 解析、自定义密钥注册、完整 CanBuild、整个 DLL 启动和整个 mod 奇偶校验均未经过此语料库认证。非 ASCII 区域设置大小写折叠仍然是不常见自定义 ID 的残余，并且可以更改成员身份绑定。 Rust 解析器/加载、所有权、升级和生命周期回归是单独的检查； PR 验证记录了他们的实际运行情况。

格式错误的嵌套泛型成员将被视为未满足。本机拥有的检查可以使用其未检查的负组代码对 BuildingType 数组进行索引；这种安全的拒绝不会重现依赖记忆的路径。
