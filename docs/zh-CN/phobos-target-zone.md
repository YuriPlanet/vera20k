---
layout: default
title: "可选的 Phobos 目标区域扫描"
lang: zh-CN
---

# 可选的 Phobos 目标区域扫描 <a id="optional-phobos-target-zone-scan"></a>

[English](../phobos-target-zone.md) · **简体中文** · [Deutsch](../de/phobos-target-zone.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


这个关键决定了寻找攻击目标的单位是否可以选择一个它无法到达的目标：穿过水面、爬上悬崖或在一个封闭的口袋里。它适用于每个版本：规则、模式或地图中的按键可在游戏中打开 Phobos ([the Phobos switch](phobos.md#the-phobos-switch))。

```ini
[SOMETECHNO]             ; TechnoType
TargetZoneScanType=same  ; same, any or inrange
```

狩猎单位或脚本攻击某种目标的团队成员（脚本操作 0 和 57）会检查地图上的每个对象，并跳过其自身移动区域之外的对象，该区域是其 `MovementZone` 让它从其所在位置到达的区域。

- `same`（默认值）：它会跳过它们，如原始版本所示。
- `any`：它可能会选择它们。
- `inrange`：当它要用来对付它的武器从最近的可通过单元到达它时，它可能会选择一个，就像它的`SpeedType`和`MovementZone`的一个单位一样。

飞机和建筑物没有移动区域并且永远不受限制，并且守卫单元的环扫描也不会改变。一旦 Phobos 开始播放，`same` 就会在其左上角单元格中查找建筑物目标的区域，而不是像 Phobos 那样在其中心。

来源：`TechnoTypeExt`读取密钥（`src/Ext/TechnoType/Body.cpp`），`TechnoExt::AllowedTargetByZone`（`src/Ext/Techno/Body.cpp`）从`src/Ext/Techno/Hooks.TargetEvaluation.cpp`中的钩子`TechnoClass_GreatestThreat_MapZoneSetContext`（0x6F9C67）和`TechnoClass_EvaluateObject_MapZone`（0x6F7E47）进行测试，替换了原来在0x6F7E47..0x6F7EA1处的测试`TechnoClass::Evaluate_Candidate`。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs` — 每个类型的读取 (`TargetZoneScanType`)。
- `rules/phobos_switch.rs` — Phobos是否播放 (`RuleSet::phobos`)。
- `sim/combat/greatest_threat.rs` — 扫描每个对象时的区域测试 (`zone_admits`)。

## 残差 <a id="residuals"></a>

- Phobos 自己的攻击脚本操作进行了相同的测试，但未移植。
- 对于`inrange`，没有武器的武器槽（没有武器的类型）会使单位跳过目标；Phobos会读取丢失的武器。
