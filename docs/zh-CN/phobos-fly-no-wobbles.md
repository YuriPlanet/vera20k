---
layout: default
title: "可选的 Phobos FlyNoWobbles"
lang: zh-CN
---

# 可选的 Phobos FlyNoWobbles

本移植决定 `Locomotor=Fly` 的科技对象是否摆动，替代原版只读 `IsDropship` 的规则。它在所有构建中都在，由下面的键开启；`[General] Phobos=` 与玩家的设置仍是总开关，因此没有这些键的游戏保持原版读取。

```ini
[AudioVisual]
FlyNoWobbles=          ; 布尔，未设置则保留原版规则

[SOMETECHNO]           ; TechnoType, aircraft only
FlyNoWobbles=          ; 布尔，默认取 [AudioVisual] FlyNoWobbles
```

在原版中，摆动由 `0x4CF8B1` 处 `FlyLocomotionClass::Draw_Point` 内的 `TechnoType+C95`（`IsDropship`）门控（`mov cl, byte ptr [eax+0xC95]`，六字节），因此模组想停掉摆动，就只能连同 `IsDropship` 的其他所有行为一起接受；`0x4CF8B7` 测试该字节，`0x4CF8B9` 跳向 `0x4CF914` 的出口。取值顺序是：先看科技对象类型的键，再看全局键，最后回落到那条原版规则——两个键都不设，仍是“除运输机外都摆动”；两个键都设，则是让运输机重新摆起来的方式。

来源：`0x4CF8B1` 处的 `FlyLocomotionClass_Draw_Point_NoWobbles`（`src/Ext/Techno/Hooks.cpp`，钩子长度 6，恢复点 `0x4CF8B7`）、`src/Ext/AircraftType/Body.cpp` 中的 `AircraftTypeExt` 字段，以及 `src/Ext/Rules/Body.cpp` 从 `[AudioVisual]` 读取的 `RulesExt`。Phobos 只在飞行器类型上保留该键，因此地面类型上重复的键在这里同样被忽略。

## VERA20K 的归属

- `rules/phobos_fly_wobble.rs` — 钩子所执行的解析顺序。
- `rules/object_type.rs` — 按类型的取值，仅对 `AircraftTypes` 读取。
- `rules/ruleset.rs` — `[AudioVisual]` 的取值。
- `rules/ruleset/country_side.rs` — `fly_no_wobbles_for`；Phobos 开关关闭时它保留原版对 `IsDropship` 的读取。
- `render/locomotor_visual.rs` — `fly_draw_point_y`，其第一道门控就是这个分支。
- `app/presentation/instances/units.rs` — 在飞行器机身点叠加 `Draw_Point` 增量处解析该值。

## 兼容说明

- 摆动算法仍是原版 `Draw_Point` 的那一套；可配置的只是它上面的门控。
- 这些键只影响绘制，因此不会给配置哈希增加自己的标记。联机对局仍然对整个规则文件取得一致，所以取值不同的玩家不会被分到同一局。和任何 Phobos 键一样，单独一个就会为该局打开 Phobos。
