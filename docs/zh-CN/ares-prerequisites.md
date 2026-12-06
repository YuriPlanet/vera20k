---
layout: default
title: "Ares 通用先决条件"
lang: zh-CN
---

# Ares 通用先决条件

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

随游戏附带 `ares.mix` 的游戏，在每个构建里都使用这套 Rust 原生先决条件子集（[Ares](ares.md)）。其他游戏保留原版先决条件（包括 `PrerequisiteProcAlternate`），并忽略 `[GenericPrerequisites]` 与 Ares 的其他通用备用列表。本支持不附带任何 mod 的规则、地图或资源。

```ini
[GenericPrerequisites]
custom=A,B

[General]
PrerequisiteCustomAlternate=TANK,INF

[UNIT]
Prerequisite=custom
```

成员建筑与备用 TechnoType 必须在读取点之前注册；未知名字会被跳过，不会分配类型。拥有成员建筑或备用类型即可满足 `custom`。正常的人类先决条件列表要求每一项都满足；AI 的计划建造检查忽略备用项。备用计数按构造函数到析构函数的所有权计算，因此处于 limbo 的对象、工厂持有的产品与被运输的单位仍然计入。

保留下来的 Rules 目录以 `POWER`、`FACTORY`、`BARRACKS`、`RADAR`、`TECH` 与 `PROC` 开头；自定义组按注册顺序排在后面，完整索引从 6 开始。名字冲突时 Ares 先解析 BuildingTypes，再解析组；原版则先解析它的六个组名。组查找对 ASCII 大小写不敏感，成员引用不会递归展开。

每一遍依次读取 General 成员、通用成员，最后是 General 备用项。对 `custom` 来说，这些键是 `[General] PrerequisiteCustom`、`[GenericPrerequisites] custom` 与 `[General] PrerequisiteCustomAlternate`。General 后缀会把名字小写，只把开头的一个 ASCII 字母大写。节/键读取仍区分大小写；注册保留第一次出现的组拼写。列表使用共享的 2048 字节读取器与仅以逗号分隔的记号。缺失或留空的读取保留先前的值；非空读取替换它们，包括只有逗号与全部未知的列表。保存的组名限制在 31 字节。

具体建筑要求接受正的活动计数。否则，已安装的升级可以经由它声明的 `PowersUpBuilding` 宿主来满足：宿主需要正的活动计数，且其三个槽位中任一装有匹配的升级类型。Ares 的后备路径会扫描所有匹配的宿主，不过滤生命值、limbo、在线、Selling 或单独的升级计数字段。这适用于直接要求与直接组成员。

匹配的备用生命周期回调会在以下时机请求现有的 House 科技树与侧边栏刷新：Foot 的 Put、到达非建筑的发现尾部、机动单位被摧毁与所有权变更；所有权变更会请求双方阵营。目录在普通交接以及 Rust 存档/读档之间留在 Rules 注册表里。破坏性的场景重置会重建六个默认项。定义进入模拟配置哈希；阵营计数与侧边栏成员关系仍归各自现有的所有者。

## 列表、负项、地形与被盗科技

TechnoTypeExt 的 `LoadFromINIFile`（`1003DFB0`）在 `Survivor.*` 键之后读取：`Prerequisite.Lists`（原版 ReadInteger，默认当前计数减一，至少为 0，再加一；向量随之增长或截断）、`Prerequisite.List0`..`Prerequisite.List<n>`（用与 `Prerequisite=` 相同的 Parse `100085F0`）、`Prerequisite.Negative`，然后是 `Prerequisite.RequiredTheaters`（非空值用各名字的 FindTheater 位替换“全地形”构造函数掩码），以及 CameoPalette 之后的 `Prerequisite.StolenTechs`（非空值用每个记号的 `atoi`（小于 32）替换集合）。列表 0 就是 `ObjectType::prerequisite`：Ares 用原版读取本来就用的那个解析器把 `Prerequisite=` 解析进去；一旦 CanBuild、计划器检查与电厂选择被替换，原版列表就不再有原版读取器。列表 1 及其余键存放在 `AresPrerequisiteRules`（`rules::ares_techno_type`），随 Ares 类型数据一起保存，并在恢复时对照注册表检查。

`production::requirements_met`（`RequirementsMet @ 10021FF0`）按 DLL 顺序回答：场景地形不在掩码内时 Unbuildable；阵营拥有任何 `Prerequisite.Negative` 条目时 Forbidden（HouseOwnsAny `100081E0`）；逆向工程类型为 Overridden；阵营的 HouseExt StolenTech 缺少必需位时为 Incomplete；然后是现有的覆盖、实验室、TechLevel、被盗方科技、阵营、FactoryOwners、外壳与科技等级答案。CanBuild（PrereqValidate `10021B00`）拒绝一切低于 Complete 的答案；实验室奖励抽取仍只取 Forbidden 与 Incomplete。`production::owns_prerequisites`（`PrerequisitesMet @ 10021CA0`，人类分支与 AI 电厂过滤）与计划器的 `prerequisites_satisfied`（钩子 `0x505360` -> `10024520` -> `PrerequisitesListed @ 10021C50`）接受任意一个完全满足的列表。`SpyEffect.StolenTechIndex` 提供这些位（`docs/en/ares-infiltration.md`）。

残留：Ares 的构造函数让列表向量保持为空，直到第一次读取规则节（Initialize `1003DEC0` 把它调成大小 1），所以原生下，一个被列出却没有任何节的类型不会匹配任何列表；VERA 始终有列表 0（对这种类型为空）。这类类型保持 `TechLevel=-1`，因此人类两种情况下都造不出；只有计划器可能不同。解析器与地形日志不写入。

## 证据与边界

[原生对照文档](../../tools/rules_oracle/ares_prerequisites.md)链接了复现命令、[57 个对照用例的语料](../../tools/rules_oracle/ares_prerequisites.json)与[二进制标识与执行边界](../../tools/rules_oracle/ares_prerequisites.meta.json)。原始 Ares 3.0 指令确立了解析器/加载行为、拥有/计划检查、已安装升级的后备、清除/默认生命周期，以及 11 个备用刷新钩子对照项。这些对照项提供注册表、计数器、已安装槽位、ReadString 结果与选定的运行时服务。完整的安装、Put、摧毁、发现与所有权转换并不由这些组件对照项执行。调用方顺序依据指令阅读。在被检查的先决条件函数体中没有 RNG 抽取、计时器写入或分离调用；支撑用的构造函数与析构保留各自的生命周期效果。

选定范围是规则/类型加载在成员查询之前完成的新对局，且游戏过程中备用成员关系固定。残留：Ares 会保存一个初始化标志与按类型缓存的备用成员关系；恢复那份原生缓存，或在它被填充后重读 INI，都超出已确立的覆盖范围。这类加载/重读会影响后续的刷新请求，并让侧边栏或生产资格变得陈旧。Rust 的目录持久化并不证明与原生的缓存存档或实时重读对等。

物理 INI 解析、自定义键注册、完整的 CanBuild、整个 DLL 的启动与整个 mod 的对等，都未被这套语料认证。非 ASCII 区域设置的大小写折叠仍是不常见自定义 ID 的残留，并可能改变成员绑定。Rust 的解析器/加载、所有权、升级与生命周期回归是分开的检查；PR 验证记录它们的实际运行。

格式错误的嵌套通用成员按未满足处理。原生的拥有检查会用未检查的负组代号去索引 BuildingType 数组；这里的安全拒绝不复现那条依赖内存内容的路径。
