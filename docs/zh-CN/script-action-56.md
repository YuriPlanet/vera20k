---
layout: default
title: "团队脚本动作 56：超时空传送到建筑"
lang: zh-CN
---

# 团队脚本动作 56：超时空传送到建筑

`56,<argument>` 使用所选队长的阵营的超时空传送仪，把源区域移送到选定建筑。建筑是目的地，不是被传送的对象。这是原版尤里的复仇动作，而非 Ares 专属操作码；它既不授予超级武器，也不绕过常规的超时空传送仪效果。

参数与动作 46、47 一样，是打包的 BuildingType 索引与选择模式：低 16 位选中已注册的 BuildingType，高 16 位选威胁最低 (0)、威胁最高 (1)、最近 (2) 或最远 (3)。例如 `0=56,131072` 会选中注册表索引 0 中最近的合格建筑（`131072 = 2 << 16`）。索引要按实际场景的注册表来写，不要硬编码建筑名或坐标。

## 来源与改编

本贡献改编自作者早前的 ra2-mono 工作，按 VERA 的 GPLv3 提交，未另附许可声明。具体来说：

- `AIScriptActionWiring.cs::QueryTeamSuperweaponProgress` 给出动作 56 的建筑专用分支：改用建筑属性选择器，而非通用的“可见/已武装目标”扫描，并保留确切的建筑目标。
- `TryResolveTeamSuperweaponSource` 提供所选成员的阵营归属与源观察。`GameLogicManager.TriggerTargetCells.cs` 给出“先判就绪、再取目标”以及源/目标成对的边界。
- `GameLogicManagerTriggerSuperweaponTests.cs::AiTeamChronosphereBuildingsAction_UsesOriginalBuildingSelectorAndPrimaryHouseLedger` 提供回归：团队所有者、队长所有者与另一个敌人各不相同时，只应选择队长当前的敌人。

原版实现在 `0x006EFE60` 的 `TeamClass` 动作 56，由 `0x006E9DAE` 分派。它先选队长，检查类型 3 与 4 的最后一个 Super，检查就绪与电力，调用 `Find_Best_Target_Building @ 0x006EEBD0`，经 `HouseClass::Fire_SW @ 0x004FAE50` 分两阶段发射，把确切建筑指定为任务目标后结束。源接近就绪时它会等待；没有合格目标、缺少类型或源未接近就绪，则直接结束而不发射。

VERA 复用现有的队长查询、阵营所有的 Super、建筑选择器、团队中心（`TeamClass+0x34`）、坐标转换与 `Fire_SW`。动作 56 与 57 共用配对发射/就绪实现，只在目标选择上不同；动作 57 仍用自己的目标扫描。不引入 C# 世界、替代的超级武器状态、自定义计时器或存档字段；普通 `ScriptType` 读取器及其 50 个编号槽保持不变。

## 兼容边界

- 共用的建筑搜索保留原有的阵营/敌对/结盟/被动规则、距离与威胁评分，以及建造顺序的并列处理。它不会给动作 56 额外加武器或黑幕门槛。
- `Fire_SW` 原生的类型值与列表索引耦合，以及现有的 Super 就绪/超时空限制仍然适用。特别是，当前的资金所有者会拒绝在两阶段的超时空传送类型上使用非零 `Money.Amount`；本动作不绕过该策略。
- 团队中心缺失时直接结束而不开火，而不是重现原版的空对象错误，与 VERA 现有的动作 57 一致。
- 手写的 Rust 回归测试跑通生产读取器、VM 调度、目标选择、充能与 `Fire_SW`。它们不是原生执行基准，也不是原版战役或 Ares 模组的实战测试。
