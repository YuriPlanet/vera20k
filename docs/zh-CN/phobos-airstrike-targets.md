---
layout: default
title: "可选的 Phobos 空袭目标资格"
lang: zh-CN
---

# 可选的 Phobos 空袭目标资格

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建后，就能独立于 `CanC4=` 来选择 `Airstrike=` 弹头可以指定哪些类型，并让飞机跟踪非建筑目标，而不是跟踪它原来所在的那一格。

```ini
[SOMETECHNO]                  ; a TechnoType
AllowAirstrike=               ; boolean，未设置时沿用原版规则

[SOMEWARHEAD]                 ; a WarheadType
AirstrikeTargets=buildings    ; none|infantry|units|buildings|aircraft|all
```

`AirstrikeTargets` 是按逗号分隔的列表，读取时不区分大小写并去掉空白。若某个词元不对应任何目标类型，整个键就保持默认值 `buildings`。`aircraft` 读的是 `units` 那一位：Phobos 的资格判断不单独区分飞机。

`AllowAirstrike` 未设置时，各处都沿用原版规则：建筑看 `CanC4`，其他任何类别都是有效目标。光标对建筑仍保留 `InvisibleInGame` 的拒绝。

选武器的那条分支还多一条原版默认：既是资源卸载点又是资源采集点的建筑会被拒绝，除非 `AllowAirstrike` 另有说明。光标不套用这一条，与 Phobos 相同。

## 原生位置

- `TechnoClass::What_Weapon_Should_I_Use` 的 I 分支在 `0x006F3477`，只对可 C4 的建筑返回副武器——而且该建筑不能同时是资源卸载点与资源采集点。Phobos 的 `TechnoClass_WhatWeaponShouldIUse_Airstrike`（`0x006F348F`）改为：除非目标类别在 `AirstrikeTargets` 中且目标类型允许被空袭，否则返回主武器。
- `TechnoClass::What_Action` `0x0051EAE0` 检测悬停建筑的 `CanC4`。Phobos 的 `TechnoClass_WhatAction_AllowAirstrike` 对每个类别都读 `AllowAirstrike`。
- `TechnoClass::CanFire` 会拒绝朝弹头排除的类别、或拒绝被空袭的类型开火（`src/Ext/Techno/Hooks.Firing.cpp`），与武器槽位无关。
- `AirstrikeClass::Fire @ 0x0041D97B` 只有目标为建筑时，才继续走把目标换算成其所在格的代码（`src/Ext/Techno/Hooks.Airstrike.cpp`）。其他目标一律保持为对象，因此出击的飞机会追击移动中的单位。
- `TechnoClass::DrawAirstrikeFlare` 只在管理者的目标是建筑时才画线。Phobos 的 `DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)`（“Allow airstrike flare draw to foot”）跳过了这道门控，于是线也能画到 Foot 目标上。

## VERA20K 的归属

- `rules/airstrike_targets.rs` — 位集合、其名称列表，以及“飞机读 units 位”的规则。
- `rules/warhead_type.rs` — `AirstrikeTargets=` 的读取。
- `rules/object_type.rs` — `AllowAirstrike=` 的读取及其两个解析辅助函数（光标与选武器各一个）。
- `sim/combat/combat_weapon.rs` — 选武器的 I 分支。
- `sim/combat/fire_error.rs` — `CanFire` 门控。
- `sim/world/airstrike_aircraft.rs` — 目标取对象还是取格。
- `sim/airstrike.rs` — 指示线的建筑门控。
- `app/input/context_order.rs` — 光标的回答。

打击本身早已按目标 ID 寻址；这次只需让飞机自己的攻击目标不再是格子，并让指示线不再要求目标必须是建筑。
