---
layout: default
title: "可选的Phobos FlyNoWobbles"
lang: zh-CN
---

# 可选的Phobos FlyNoWobbles <a id="optional-phobos-flynowobbles"></a>

[English](../phobos-fly-no-wobbles.md) · **简体中文** · [Deutsch](../de/phobos-fly-no-wobbles.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos` 进行构建，以决定`Locomotor=Fly` 上的技术是否会独立于`IsDropship` 摆动。

```ini
[AudioVisual]
FlyNoWobbles=          ; boolean, unset keeps the retail rule

[SOMETECHNO]           ; TechnoType, aircraft only
FlyNoWobbles=          ; boolean, defaults to [AudioVisual] FlyNoWobbles
```

在原版中，摆动在`0x4CF8B1`、`FlyLocomotionClass::Draw_Point`内部的`TechnoType+C95` (`IsDropship`)上进行门控，因此模组只能通过采取所有其他`IsDropship`行为来停止摆动。 TechnoType 键获胜，然后是全局键，然后是零售规则：两者均未设置仍然意味着“除非该类型是 dropship，否则会摆动”，并且设置两者是 dropship 恢复摆动的方式。

来源：`0x4CF8B1` (`src/Ext/Techno/Hooks.cpp`) 中的`FlyLocomotionClass_Draw_Point_NoWobbles`、`src/Ext/AircraftType/Body.cpp` 中的`AircraftTypeExt` 字段以及从`src/Ext/Rules/Body.cpp` 中的`[AudioVisual]` 读取的`RulesExt`。Phobos仅持有飞机类型的密钥，因此地面类型的重复密钥在这里也被忽略。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_fly_wobble.rs` — 钩子执行的分辨率阶梯。
- `rules/object_type.rs` — 每个类型的值，读取`AircraftTypes`。
- `rules/ruleset.rs` — `[AudioVisual]` 值和`fly_no_wobbles_for`。
- `render/locomotor_visual.rs` — `fly_draw_point_y`，其第一个门就是该分支。
- `app/presentation/instances/units.rs` — 解析机身点加上 `Draw_Point` 增量的值。

## 残差 <a id="residuals"></a>

- 摆动算法保持零售`Draw_Point` 1；只有其上的门是可配置的。
