---
layout: default
title: "可选的 Phobos 维修费用精度"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 维修费用精度

本移植在按键开启时，把维修每一步的费用摊在 `Strength / RepairStep` 的小数步数
上，而不是原版截断后的整数步数，使收费与实际修复的血量对齐。

```ini
[General]
FixRepairStepCost=          ; 布尔，默认 false（钩子的整数份额）
```

原版 `TechnoTypeClass::GetRepairStepCost @ 0x007120D0` 在 `0x007120EC` 用
IDIV 求 `Strength / RepairStep`，截断步数后用它除 `GetCost()`，再在
`0x00712101` 乘 `RepairPercent=`。因此强度不是 RepairStep 整数倍的建筑会为
根本修不到的整步付费：29 点血量、`RepairStep=10` 时按两步收费。Phobos 的
`0x007120DD` 钩子改用浮点除法（`cost / max(Strength / (double)RepairStep,
1.0)`），再乘百分比并像原版一样截断；`RepairStep=0` 与强度低于 RepairStep
时仍按一步的底价。

即使按键关闭，钩子也会接管函数体：它的整数分支保留原版步数，但按 Phobos 的
binary64 构建乘 `RepairPercent=`，因此落在舍入边界的份额可能与原版的 x87 字
不同。`[General] Phobos=no` 仍走原版代码。

来源：`0x007120DD` 的 `TechnoTypeClass_GetRepairStepCost`（
`src/Misc/Hooks.BugFixes.cpp`，钩子长度 6，跳到 `0x71210C`），以及
`src/Ext/Rules/Body.cpp` 中 `RulesExt` 读取的 `[General] FixRepairStepCost`。
单独这个键就会为该局开启 Phobos；`[General] Phobos=no` 仍保留原版读取。

## VERA20K 的归属

- `rules/ruleset/general.rs` — `[General]` 键，默认 false。
- `rules/ruleset/country_side.rs` — `fix_repair_step_cost`，在
  `[General] Phobos=`（或该键本身）开启 Phobos 前保持关闭。
- `sim/production/production_repair.rs` — `repair_step_cost`，含原版 x87 份额、
  钩子的 binary64 整数回退与 binary64 的修正份额。

## 兼容说明

- 只有费用可配置；维修一次增加的血量仍由 `RepairStep`（vt+0xB4，
  `0x00712120`）决定。
- 原版代码和未启用 SSE2 的 Phobos 构建使用 x87 字；Phobos 的 SSE2 构建（以及
  本移植）使用 binary64。因此落在舍入边界的份额可能相差 1 信用点：20 × 15%
  在这里是 3，原版是 2；强度低于 RepairStep 时，100 × 15% 在这里是 15，原版
  是 14。Phobos 开启时，打开的修正会进入配置摘要；开关取值不同的对局会被拒绝。
