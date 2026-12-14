---
layout: default
title: "可选的 Phobos 建造期间禁用 AlphaImage"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 建造期间禁用 AlphaImage

建筑尚未建成、仍在播放建造动画时，原版会继续绘制它的 `AlphaImage`（通常是
光效或叠加层）。Phobos 允许在这段时间把它隐藏，并可按建筑类型覆盖全局值：

```ini
[AudioVisual]
NoAlphaImageOnBuildup=no      ; 布尔，全局默认 false

[GAPOWR]                      ; rulesmd.ini，BuildingType
NoAlphaImageOnBuildup=yes     ; 布尔，按类型覆盖全局
```

Phobos 在 `ObjectClass_AI_UpdateAlphaShape`（钩子 `0x5F3E78`）里把
`NoAlphaImageOnBuildup` 为真的建筑、在当前任务为 `Mission::Construction`
时视为 inactive：已有 `AlphaShapeClass` 被删除，且本帧不创建新的。离开
Construction 后恢复原有的电源/限流检查与绘制。`ObjectClass::Place` 的钩子
`0x5F5045` 还会在放置时跳过初始 AlphaShape 的创建。类型值未写时取
`RulesExt::Global()->NoAlphaImageOnBuildup`。

这个键是 Phobos 的规则读取，单独写它就会为该局选择 Phobos；`[General]
Phobos=no`、Phobos 设置为 Off 或总开关关闭时，原版行为保持不变
（见 [Phobos 总览](phobos.md)）。它作用于 Ares 的 `AlphaShape`；未启用
Ares 时没有该叠加层可隐藏。与 Phobos 的 `BuildingTypeExt` 一样，它只对
`BuildingType` 读取；写在单位或步兵节里的同名键既不生效，也不会选择 Phobos。

## VERA20K 的归属

- `rules/ruleset/general.rs` — `[AudioVisual]` 全局键，默认 false。
- `rules/object_type` — BuildingType 的 `Nullable<bool>` 覆盖，只在建筑节读取。
- `sim/world/alpha_shape.rs` — `alpha_shape_withheld` 在任务为 Construction 且按
  类型/全局开启时返回 withheld，`update_alpha_shape` 随即删除已有形状并在本帧
  不创建；`unlimbo_alpha_shape` 在放置时跳过初始创建。判定同时要求
  `RuleSet::phobos()`。
- `sim/world/no_alpha_buildup_tests.rs` — 放置跳过、建造期删除、Guard 后重建、
  类型覆盖 false 与 `Phobos=no` 保持形状的测试。
