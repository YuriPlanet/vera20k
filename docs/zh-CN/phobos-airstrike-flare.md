---
layout: default
title: "可选的 Phobos 空袭目标线配色"
lang: zh-CN
---

# 可选的 Phobos 空袭目标线配色

该 Phobos 功能存在于每个构建中（发布构建也不例外），当游戏规则、模式或地图含有它的键时参与。它可按科技对象类型为空袭的目标线、目标点以及目标着色；目标线还会应用 Phobos 的深度修复。

当 `[General] Phobos=yes`、选项界面中的设置为“开”，或存在这些键且没有被上述设置关闭时，Phobos 参与；`[General] Phobos=no` 或选项界面设为“关”会保持关闭。游戏日志会像其他 Phobos 功能一样写明决定来源（[Phobos](phobos.md)、[Networking](Networking.md)）。`[AudioVisual] LaserTargetColor` 是原版键，本身不会开启 Phobos。

```ini
[AudioVisual]                 ; rulesmd.ini
AirstrikeLineColor=255,0,0    ; R,G,B, default 255,0,0
AirstrikeLineZAdjust=0        ; integer, default 0

[SOMETECHNO]                  ; a TechnoType
LaserTargetColor=             ; [ColorAdd] 索引，默认取 [AudioVisual] LaserTargetColor
AirstrikeLineColor=           ; R,G,B, 默认取 [AudioVisual]
```

颜色需要三段以逗号分隔的 0–255 通道值；其他任何文本都会保留原值。科技对象上的键是 Phobos 的 `Nullable`：空值、`<default>` 或 `none` 都回落到 `[AudioVisual]`。

## 测试地图

已提交的回归夹具是 `tests/maps/airstrike.map`；布局、失败记录和启动命令见 `tests/maps/airstrike.md`。快速运行：

```powershell
python -m tools.run_test_map airstrike --interactive
```

`python -m tools.run_test_map list` 会把它和其他测试地图一起列出。地图保留简短的场景名 `airstrike`；本页的 `phobos-airstrike-flare` 是文档 URL，不是测试地图名。

## 原生位置

- `TechnoClass::DrawAirstrikeFlare @ 0x00705860` 的红—橙色调取自 `0x00705905` 处主随机流的 `RandomRanged(190,270)`。Phobos 的 `TechnoClass_DrawAirstrikeFlare_LineColor`（`0x007058F6`）在 `0x00705976` 续接，绕过那次绘制：改用同一随机流的 `RandomRanged(745,1000)`，用它缩放绘制方科技对象类型的 `AirstrikeLineColor` 作为线条颜色，目标点则保留未缩放的颜色。它还给整条线取两端深度中较小者再加 `AirstrikeLineZAdjust`，因此指向较低目标的线不再被裁掉。
- 原版只在目标端为较高一端时才画目标点（`0x0070597E`）；Phobos 的 `TechnoClass_DrawAirstrikeFlare_DotColor`（`0x0070597A`）总是画。
- 被空袭瞄准的建筑会把空袭发起者类型的 `TintColorAirstrike` 或进自己的颜色字（`BuildingClass_Draw_TintColor`，`0x0043D386`）。Phobos 用 `GeneralUtils::GetColorFromColorAdd` 解析 `LaserTargetColor`，该函数只保留原版 fall-through 分支里的 RGB565 情形：`31,0,0` 得到 `0xF800`，而不是原版的 `0xFC00`。

来源：`src/Ext/Techno/Hooks.Airstrike.cpp`、`src/Ext/TechnoType/Body.cpp`、`src/Ext/Rules/Body.cpp` 与 `src/Utilities/GeneralUtils.cpp`，作者 Starkku。

## VERA20K 的归属

- `rules/object_type.rs` 与 `rules/ruleset.rs`：这些键。
- `sim/airstrike.rs`：`Simulation::airstrike_line_color` 与 `Simulation::airstrike_laser_target_color`，负责从类型回落到 `[AudioVisual]`。
- `app/presentation/airstrike_lines.rs`：目标线与目标点。
- `app/presentation/lighting.rs`：目标的颜色字，经由 `ColorAddTable::phobos_word`（`rules/color_add.rs`）。

## 残留

- Phobos 的建筑着色钩子（`src/Ext/Techno/Hooks.Tint.cpp`，自 `0x0043D386`）会重建整个颜色字，包括铁幕与力场护盾部分。VERA20K 在这些部分沿用原版的字，只移植空袭那一段。
- `[AudioVisual] ColorAddUse8BitRGB=`（默认 no）未读取；该键会让 `GetColorFromColorAdd` 改读 8 位 RGB。
