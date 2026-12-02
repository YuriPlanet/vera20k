---
layout: default
title: "可选的 Ares 超级武器建筑门控"
lang: zh-CN
---

# 可选的 Ares 超级武器建筑门控

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

随游戏提供 `ares.mix` 时，每个构建都会读取并执行下面这些键（[Ares](ares.md)）；其他游戏保留原来的超级武器。

原始实现由 **baixiong443** 完成。他把可用性逻辑与回归场景归功于自己早前的 ra2-mono 工作，并按 VERA 的 GPLv3 贡献了这次改动。审查期间该来源仓库已不可访问，其源码与历史未经独立核实。这些门控与既有的超级武器类型组合使用，GenericWarhead 也包括在内。

```ini
[BlackWidowSpecial]
Type=SpyPlane
SW.AuxBuildings=GASCEA,GASCPF
SW.NegBuildings=GAMERC

[BlackWidowAlphaSpecial]
Type=SpyPlane
SW.AuxBuildings=GAMERC
```

常规那一件需要 GASCEA 或 GASCPF，且拥有者一旦拥有 GAMERC 就不可用；替代的那件需要 GAMERC。两者仍都需要一座提供 `SuperWeapon=` / `SuperWeapon2=` 授予的建筑。原生的 `AuxBuilding=` 依旧是一条独立的“与”条件。扩展列表若省略，保留更早规则层的值；`none` 则清除它。每次写入的非空列表都会替换先前的列表，并且只绑定在该读取点已注册的 BuildingType。未知名称会被跳过，永远不会凭空创建类型。更晚注册的类型也不会回头补上早前的落空。

## 移植来源与改动

贡献者报告的源文件（无法独立查验）：

- `src/Ra2.Logic/GameLogicManager.SuperweaponAvailability.cs`：`IsSuperweaponBlockedByMissingAuxBuildings` 与 `IsSuperweaponBlockedByNegativeBuildings`。
- `src/Ra2.Tests/GameLogicManagerTriggerSuperweaponTests.cs`：`UnitDeliverySuperweapon_AuxBuildings_BlockUseBeforeCostAndCharge` 与 `BlackWidowStructureBoundSuperweapons_FilterMutualExclusiveUpgradeState`。

测试里原有的 UnitDelivery 载荷与扩展建筑 `SuperWeapons` 列表未移植过来：用合成的 PsychicReveal 类型和两个现成的提供者槽位，同样能验证可用性/充能这套事务与互斥机制，而不必依赖那些尚未实现的功能。

贡献者把 C# 源码描述为枚举“已就绪、仍在场”的自有建筑。本次改动改用 VERA 既有的权威 `HouseTracking::active_count`（与原生 `AuxBuilding` 是同一个所有者），对应 Ares 的“owned and present”查询。没有引入新的建筑索引、周期性世界扫描、持久可用性缓存，也不要求电力或在线状态。处于 Limbo 的已建造对象不计入；地图上的普通建筑则计入，包括没电的。建筑升级不算独立的先决建筑。

兼容性参考：[Ares 可用性文档](https://ares-developers.github.io/Ares-docs/new/superweapons/availability.html)，以及 [`SWTypeExt::ExtData::IsAvailable`](https://github.com/Ares-Developers/Ares/blob/master/src/Ext/SWType/Body.cpp) 中的辅助/否定判断。这两处确立了标签含义。Ares 的指针向量读取器用的是 `Find` 而非 `FindOrAllocate`（Ares commit `4f1d929920aca31924c6cd4d3dfa849daa65252a` 中的 `Utilities/TemplateDef.h` 与 `Utilities/Parser.h`）。没有引入任何 C++ 实现。

## 集成与边界

共用的建筑判断供既有的提供者授予/撤销/保留流程与侦测 EVA 资格使用。建筑放置、Limbo/移除与所有权变更仍走各自既有的 House dirty-tail 所有者。该扩展还会在成对超级武器状态变更、充能消耗、发射效果或防御警报之前拦下最终的发射命令，并在任何索敌随机数之前拦下 AI 索敌。这套命令前置检查是显式的 ra2-mono 安全改动，对触发器授予的实例同样生效；它并不声称对强制/脚本发起的发射具有可执行 Ares 一致性。触发器授予仍保留 VERA 既有的不可丢失/一次性标志与侧边栏生命周期。

扩展不存在时，这些新增的命令/AI 检查会被跳过，也不加入任何扩展哈希输入。原版的发射、充能、电力与提供者行为其余不变。解析出的扩展列表参与模拟配置哈希，并随处理后的规则一起持久化；可用性本身则根据恢复后的阵营计数重新计算。快照格式由 438 升到 439，因为持久化的处理后类型记录多了一个可选字段；旧的二进制记录必须被拒绝，而不能按新的位置布局默默解码。

未包含：`SW.RequiredHouses`、`SW.ForbiddenHouses`、`SW.AllowPlayer`、`SW.AllowAI`、`SW.AlwaysGranted`、发射次数上限、提供者升级、UnitDelivery，以及对现有载荷实现与建筑动画的改动。

针对性回归测试在 `sim::superweapon::building_requirements_tests`。它们不需要原版资源，覆盖生产规则处理、阵营授予/撤销、所有权/Limbo、命令派发、AI 前置检查与存档/读档。它们并不等于原生可执行一致性、全量测试通过，或在 Ares mod 中的实机试玩。
