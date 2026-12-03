---
layout: default
title: "可选的 Phobos FlyNoWobbles"
lang: zh-CN
---

# 可选的 Phobos FlyNoWobbles

用 `--features phobos` 构建后，可决定 `Locomotor=Fly` 的科技对象是否摆动，而不必连带 `IsDropship`。

```ini
[AudioVisual]
FlyNoWobbles=          ; 布尔，未设置则保留原版规则

[SOMETECHNO]           ; TechnoType, aircraft only
FlyNoWobbles=          ; 布尔，默认取 [AudioVisual] FlyNoWobbles
```

在原版中，摆动由 `0x4CF8B1` 处 `FlyLocomotionClass::Draw_Point` 内的 `TechnoType+C95`（`IsDropship`）门控，因此模组想停掉摆动，就只能连同 `IsDropship` 的其他所有行为一起接受。取值顺序是：先看科技对象类型的键，再看全局键，最后回落到那条原版规则——两个键都不设，仍是“除运输机外都摆动”；两个键都设，则是让运输机重新摆起来的方式。

来源：`0x4CF8B1` 处的 `FlyLocomotionClass_Draw_Point_NoWobbles`（`src/Ext/Techno/Hooks.cpp`）、`src/Ext/AircraftType/Body.cpp` 中的 `AircraftTypeExt` 字段，以及 `src/Ext/Rules/Body.cpp` 从 `[AudioVisual]` 读取的 `RulesExt`。Phobos 只在飞行器类型上保留该键，因此地面类型上重复的键在这里同样被忽略。

## VERA20K 的归属

- `rules/phobos_fly_wobble.rs` — 钩子所执行的解析顺序。
- `rules/object_type.rs` — 按类型的取值，仅对 `AircraftTypes` 读取。
- `rules/ruleset.rs` — `[AudioVisual]` 的取值与 `fly_no_wobbles_for`。
- `render/locomotor_visual.rs` — `fly_draw_point_y`，其第一道门控就是这个分支。
- `app/presentation/instances/units.rs` — 在飞行器机身点叠加 `Draw_Point` 增量处解析该值。

## 残留

- 摆动算法仍是原版 `Draw_Point` 的那一套；可配置的只是它上面的门控。
