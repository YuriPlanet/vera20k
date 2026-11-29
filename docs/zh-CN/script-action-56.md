---
layout: default
title: "团队脚本动作 56：时间转移到建筑物"
lang: zh-CN
---

# 团队脚本动作 56：时间转移到建筑物 <a id="team-script-action-56-chronoshift-to-a-building"></a>

[English](../script-action-56.md) · **简体中文** · [Deutsch](../de/script-action-56.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


行动`56,<argument>`使用选定领导者家族的超时空传送仪将源区域移动到选定的建筑物。建筑物是目的地，而不是被传送的物体。这是一个普通的尤里的复仇动作，而不是Ares专用的操作码。它不会授予超级武器或绕过普通的超时空传送仪效果。

该参数具有与操作 46 和 47 相同的打包 BuildingType 索引/选择模式。低 16 位选择注册的 BuildingType；高 16 位选择最小威胁 (0)、最高威胁 (1)、最近 (2) 或最远 (3)。例如，`0=56,131072` 选择注册表索引 0 (`131072 = 2 << 16`) 最近的允许建筑物。使用实际场景注册表中的索引，而不是硬编码的建筑物名称或坐标。

## 来源和改编 <a id="source-and-adaptation"></a>

此贡献改编了作者早期的 ra2-mono 作品，并根据 VERA 的 GPLv3 提交，没有单独的许可声明。尤其：

- `AIScriptActionWiring.cs::QueryTeamSuperweaponProgress`提供action-56建筑物特定分支：使用建筑物属性选择器，而不是一般的可见/武装采石场扫描，并保留确切的建筑物目标。
- `TryResolveTeamSuperweaponSource` 提供所选成员的众议院权威和来源观察。 `GameLogicManager.TriggerTargetCells.cs` 提供目标之前的就绪状态和源/目标对边界。
- `GameLogicManagerTriggerSuperweaponTests.cs::AiTeamChronosphereBuildingsAction_UsesOriginalBuildingSelectorAndPrimaryHouseLedger` 提供团队所有者、领导者所有者和另一个敌人不同的回归，并且只应选择领导者的当前敌人。

原始助手是`0x006EFE60` 处的`TeamClass` 行动56，在`0x006E9DAE` 处调度。它选择一个领导者，检查类型 3 和类型 4 的最后一个超级，检查准备情况/功率，调用 `Find_Best_Target_Building @ 0x006EEBD0`，通过 `HouseClass::Fire_SW @ 0x004FAE50` 启动两个阶段，指定确切的建筑物作为任务目标并完成。当源几乎准备就绪时，它会等待；没有合格的目标、缺少类型或尚未准备就绪的源在没有启动的情况下完成。

VERA 重用其现有的领导者查询、House-owned Supers、建筑选择器、团队中心 (`TeamClass+0x34`)、坐标转换和 Fire_SW。行动 56 和 57 共享配对火力/战备实施；只是他们的目标选择不同。行动 57 保持其采石场扫描。没有引入 C# 世界、备用超级武器状态、自定义计时器或保存字段。普通的 ScriptType 阅读器及其 50 个编号槽保持不变。

## 兼容边界 <a id="compatibility-boundary"></a>

- 共享建筑搜索保留了其房屋/敌人/联盟/被动规则、距离/威胁评分和施工顺序平局处理。它不会为动作 56 添加武器或雾门。
- Fire_SW 的原生类型值/列表索引耦合和现有的超级就绪/超时空限制仍然适用。特别是，当前的货币所有者拒绝在两阶段超时空传送层类型上使用非零`Money.Amount`；此操作不会绕过该策略。
- 失踪的团队中心在没有开火的情况下完成，而不是重现原始的空对象错误，如 VERA 现有的动作 57 中那样。
- 编写的 Rust 回归练习生产读取器、VM 调度、目标选择、充电和 Fire_SW。它们不是原生执行的黄金游戏、零售活动游戏测试或Ares模组中的游戏测试。
