---
layout: default
title: "可选的Phobos空袭目标资格"
lang: zh-CN
---

# 可选的Phobos空袭目标资格 <a id="optional-phobos-airstrike-target-eligibility"></a>

[English](../phobos-airstrike-targets.md) · **简体中文** · [Deutsch](../de/phobos-airstrike-targets.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`进行构建，以选择`Airstrike=`弹头可以指定的类型，独立于`CanC4=`，并让飞机跟随非建筑目标而不是它所在的单元。

```ini
[SOMETECHNO]                  ; a TechnoType
AllowAirstrike=               ; boolean, unset keeps the vanilla rule

[SOMEWARHEAD]                 ; a WarheadType
AirstrikeTargets=buildings    ; none|infantry|units|buildings|aircraft|all
```

`AirstrikeTargets` 是一个逗号列表，读取时不区分大小写并进行修剪。未指定目标的标记会将整个密钥保留为默认值 `buildings`。 `aircraft`读取`units`位：Phobos的资格测试不单独考虑飞机。

`AllowAirstrike` unset 在每个站点都保持原版规则：建筑物遵循`CanC4`，所有其他类型都是有效目标。光标对建筑物保持 `InvisibleInGame` 拒绝。

武器选择臂应用了另一种普通默认设置：既是资源目的地又是资源收集者的建筑物将被拒绝，除非 `AllowAirstrike` 另有说明。游标不应用该子句，如 Phobos 中那样。

## 本地站点 <a id="native-sites"></a>

- `TechnoClass::What_Weapon_Should_I_Use` `0x006F3477` 处的arm I 仅针对既不是资源目的地又不是资源收集者的支持C4 的建筑物返回次要建筑物。 Phobos `TechnoClass_WhatWeaponShouldIUse_Airstrike` (`0x006F348F`) 返回主要类型，除非目标类型在 `AirstrikeTargets` 中并且目标类型允许攻击。
- `TechnoClass::What_Action` `0x0051EAE0` 测试悬停建筑物的`CanC4`。Phobos `TechnoClass_WhatAction_AllowAirstrike` 的每一种读作 `AllowAirstrike`。
- `TechnoClass::CanFire` 拒绝向弹头排除的类型或拒绝攻击的类型 (`src/Ext/Techno/Hooks.Firing.cpp`) 进行射击，无论武器槽位如何。
- `AirstrikeClass::Fire @ 0x0041D97B` 继续进入将目标转换为仅适用于建筑物 (`src/Ext/Techno/Hooks.Airstrike.cpp`) 的单元格的代码。所有其他目标都停留在该物体上，因此出击的飞机会追逐移动的单位。
- `TechnoClass::DrawAirstrikeFlare`仅当管理者的目标是建筑物时才划线。Phobos`DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)`（“允许空袭照明弹拉至英尺”）会跳过该门，因此该线也到达英尺目标。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/airstrike_targets.rs` — 位设置、其名称列表和飞机读取单位规则。
- `rules/warhead_type.rs` — `AirstrikeTargets=` 读取。
- `rules/object_type.rs` — `AllowAirstrike=` 读取及其两个解析助手（光标和武器选择）。
- `sim/combat/combat_weapon.rs` — 武器选择的分支 I。
- `sim/combat/fire_error.rs` — `CanFire` 门。
- `sim/world/airstrike_aircraft.rs` — 对象与单元的目标。
- `sim/airstrike.rs` — 指定线的大楼大门。
- `app/input/context_order.rs` — 光标答案。

攻击本身已经确定了目标 ID；只有飞机自己的攻击目标必须不再是一个单元，并且指定线必须不再需要建筑物。
