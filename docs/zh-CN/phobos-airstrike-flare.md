---
layout: default
title: "可选的Phobos空袭照明弹"
lang: zh-CN
---

# 可选的Phobos空袭照明弹 <a id="optional-phobos-airstrike-flare"></a>

[English](../phobos-airstrike-flare.md) · **简体中文** · [Deutsch](../de/phobos-airstrike-flare.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 构建，为空袭的目标线、点和目标的每个 TechnoType 色调着色。该线路还获得了Phobos的深度修复。

```ini
[AudioVisual]                 ; rulesmd.ini
AirstrikeLineColor=255,0,0    ; R,G,B, default 255,0,0
AirstrikeLineZAdjust=0        ; integer, default 0

[SOMETECHNO]                  ; a TechnoType
LaserTargetColor=             ; [ColorAdd] index, defaults to [AudioVisual] LaserTargetColor
AirstrikeLineColor=           ; R,G,B, defaults to [AudioVisual]
```

颜色需要从 0 到 255 的三个逗号分隔通道；任何其他文本都会保留先前的值。 TechnoType 键是 Phobos `Nullable`s：空、`<default>` 或`none` 值将它们留给`[AudioVisual]`。

## 本地站点 <a id="native-sites"></a>

- `TechnoClass::DrawAirstrikeFlare @ 0x00705860` 从`0x00705905` 处的主`RandomRanged(190,270)` 获取其红色到橙色的色调。Phobos `TechnoClass_DrawAirstrikeFlare_LineColor` (`0x007058F6`) 在 `0x00705976` 继续比赛，过了那个抽签。相反，它从同一流中绘制`RandomRanged(745,1000)`，通过它缩放线条的绘图技术类型的`AirstrikeLineColor`，并保留点的未缩放颜色。它还为整条线提供其两端深度中较小的一个加上`AirstrikeLineZAdjust`，因此到较低目标的线不再被剪辑。
- 只有当目标端是较高端时（`0x0070597E`），零售业才会画点。Phobos `TechnoClass_DrawAirstrikeFlare_DotColor` (`0x0070597A`) 总是画它。
- 建筑物空袭目标或将罢工所有者的`TintColorAirstrike` 键入其颜色词（`BuildingClass_Draw_TintColor`、`0x0043D386`）。 Phobos 将解析后的 `LaserTargetColor` 转换为 `GeneralUtils::GetColorFromColorAdd`，这仅保留零售的落入开关的 RGB565 情况：`31,0,0` 给出 `0xF800`，而不是零售的 `0xFC00`。

来源：`src/Ext/Techno/Hooks.Airstrike.cpp`、`src/Ext/TechnoType/Body.cpp`、`src/Ext/Rules/Body.cpp` 和 `src/Utilities/GeneralUtils.cpp`，作者：Starkku。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs` 和 `rules/ruleset.rs`：按键。
- `sim/airstrike.rs`：`Simulation::airstrike_line_color` 和`Simulation::airstrike_laser_target_color`，从类型回退到`[AudioVisual]`。
- `app/presentation/airstrike_lines.rs`：线和点。
- `app/presentation/lighting.rs`：目标的色调字，通过`ColorAddTable::phobos_word` (`rules/color_add.rs`)。

## 残差 <a id="residuals"></a>

- Phobos的建筑色调挂钩（`src/Ext/Techno/Hooks.Tint.cpp`，来自`0x0043D386`）重建了整个颜色词，包括其铁幕和力盾部件。 VERA20K 遵守零售业的承诺，仅移植空袭部分。
- 不读取`[AudioVisual] ColorAddUse8BitRGB=`（默认否），这使得`GetColorFromColorAdd`读取8位RGB。
