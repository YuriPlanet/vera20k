---
layout: default
title: "可选的Ares超级武器建筑大门"
lang: zh-CN
---

# 可选的Ares超级武器建筑大门 <a id="optional-ares-superweapon-building-gates"></a>

[English](../ares-superweapon-building-gates.md) · **简体中文** · [Deutsch](../de/ares-superweapon-building-gates.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


发布 `ares.mix` 的游戏会在每个版本中读取并播放这些键 ([Ares](ares.md))；其他游戏保留原来的超级武器。

最初由 **baixiong443** 实现，他将可用性逻辑和回归场景归因于他们早期的 ra2-mono 工作，并在 VERA 的 GPLv3 下贡献了这一更改。该捐助者储存库在审查期间不可用；它的来源和历史尚未得到独立证实。这些大门由现有的超级武器类型组成，包括通用弹头。

```ini
[BlackWidowSpecial]
Type=SpyPlane
SW.AuxBuildings=GASCEA,GASCPF
SW.NegBuildings=GAMERC

[BlackWidowAlphaSpecial]
Type=SpyPlane
SW.AuxBuildings=GAMERC
```

普通武器需要 GASCEA 或 GASCPF，并且当其拥有者拥有 GAMERC 时不可用。替代方案需要GAMERC。两人仍然需要一座建筑物来提供他们的`SuperWeapon=` / `SuperWeapon2=` 补助金。 Native `AuxBuilding=` 仍然是一个单独的 AND 要求。省略的扩展列表保留其先前的规则层值； `none` 清除它。每个非空创作列表都会替换先前的列表，并仅绑定在该读取点注册的 BuildingType。未知名称将被跳过，并且永远不会创建类型。较晚的类型注册不会追溯解决较早的未命中问题。

## 端口起源和适应 <a id="port-provenance-and-adaptation"></a>

贡献者报告的源文件（不可用于独立检查）：

- `src/Ra2.Logic/GameLogicManager.SuperweaponAvailability.cs`：`IsSuperweaponBlockedByMissingAuxBuildings` 和 `IsSuperweaponBlockedByNegativeBuildings`。
- `src/Ra2.Tests/GameLogicManagerTriggerSuperweaponTests.cs`：`UnitDeliverySuperweapon_AuxBuildings_BlockUseBeforeCostAndCharge` 和 `BlackWidowStructureBoundSuperweapons_FilterMutualExclusiveUpgradeState`。

测试的原始 UnitDelivery 有效负载和扩展构建 `SuperWeapons` 列表未移植到此处：合成的 PsychicReveal 类型和两个现有的提供者插槽执行相同的可用性/费用交易和互斥机制，而无需那些未实现的依赖项。

贡献者将 C# 源描述为枚举现成/实时拥有的结构。此改编使用 VERA 现有的权威`HouseTracking::active_count`（与本地 `AuxBuilding` 相同的所有者），匹配 Ares 的owned-and-present 查询。没有引入新的建筑索引、定期世界扫描、持久可用性缓存或电源/在线要求。建造的 Limbo 物体不算在内；地图上的普通建筑物都可以，包括那些没有电源的建筑物。建筑升级不是独立的先决建筑。

兼容性参考：[Ares availability documentation](https://ares-developers.github.io/Ares-docs/new/superweapons/availability.html) 和[`SWTypeExt::ExtData::IsAvailable`](https://github.com/Ares-Developers/Ares/blob/master/src/Ext/SWType/Body.cpp) 中的辅助/否定谓词。这些确定了标签的含义。 Ares 指针向量读取器使用`Find`，而不是`FindOrAllocate`（Ares 提交`4f1d929920aca31924c6cd4d3dfa849daa65252a` 处的`Utilities/TemplateDef.h` 和`Utilities/Parser.h`）。没有导入 C++ 实现。

## 整合与边界 <a id="integration-and-boundaries"></a>

共享构建谓词提供现有提供商授予/撤销/保留通行证和检测 EVA 资格。建筑物安置、过渡/拆除和所有权变更将通过其现有的 House dirty-tail 所有者继续进行。该扩展还拒绝配对超级突变、电荷消耗、发射效果或防御警报之前的最终射击命令，并拒绝任何目标搜索 RNG 之前的 AI 目标搜索。此命令预检是一个明确的 ra2-mono 安全调整，包括针对授予触发的实例；这并不是强制/脚本启动的可执行Ares奇偶校验。触发授权保留 VERA 现有的不可丢失/一次性标志和侧边栏生命周期。

当扩展不存在时，将跳过这些新命令/AI 检查，并且不添加扩展哈希输入。原生股票的发射、充电、电力和供应商行为在其他方面没有变化。解析的扩展列表参与模拟配置哈希并持久化处理规则；可用性本身是根据恢复的房屋数量重新计算的。快照格式从 438 进步到 439，因为持久化处理类型记录有一个新的可选字段；旧的二进制记录必须被拒绝，而不是用新的位置布局默默地解码。

不包括：`SW.RequiredHouses`、`SW.ForbiddenHouses`、`SW.AllowPlayer`、`SW.AllowAI`、`SW.AlwaysGranted`、镜头限制、提供商升级、UnitDelivery 或对现有有效负载实现和构建动画的更改。

重点回归位于`sim::superweapon::building_requirements_tests`。它们不需要零售资产并执行生产规则处理、众议院授予/撤销、所有权/过渡、指挥调度、人工智能预检和保存/加载。他们没有在 Ares mod 中建立本机可执行奇偶校验、全套通行证或实时游戏测试。
