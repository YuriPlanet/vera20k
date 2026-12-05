---
layout: default
title: "可选的 Phobos 空袭目标资格"
lang: zh-CN
---

# 可选的 Phobos 空袭目标资格

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

> **支持状态：已实现，可选开启。** 标题里的“可选”指运行时可由 Phobos 开关关闭，不表示未移植。

该特性存在于每个构建中。只要游戏规则、模式或地图含有 `AllowAirstrike=` 或 `AirstrikeTargets=`，或 `[General] Phobos=yes` 打开 Phobos，本局就启用它；Phobos 关闭时仍按原版目标规则。启用后可以独立于 `CanC4=` 来选择 `Airstrike=` 弹头可以指定哪些类型，并让飞机跟踪非建筑目标，而不是跟踪它原来所在的那一格。

```ini
[SOMETECHNO]                  ; a TechnoType
AllowAirstrike=               ; boolean，未设置时沿用原版规则

[SOMEWARHEAD]                 ; a WarheadType
AirstrikeTargets=buildings    ; none|infantry|units|buildings|all
```

两个键都是 Phobos 输入：读到任意一个就会为这一局打开 Phobos。`[General] Phobos=no` 会关闭本特性并保留原版规则，尽管解析后的值仍留在规则里。启动设置是更外层的结果，存档或录像会随规则携带这一决定。

`AirstrikeTargets` 是按逗号分隔的列表，读取时不区分大小写并去掉空白。未知词元会让整个键保持默认值 `buildings`。`aircraft` 能被 Phobos 的共享读取器接受，但不会单独选中任何技术类别；要让飞机可用，请写 `units`。`land` 或 `water` 单独使用、不含内容位时，任意 Techno 都会通过，对应 Phobos 对这类列表的兜底判断。`empty` 是 Phobos 的 `NoContent` 位，单独使用时不会让任何 Techno 通过。列表只要含有内容位（`infantry`、`units`、`buildings`、`aircraft` 或 `empty`），就只按这些位判断，因此 `land,infantry` 只接受步兵，不接受其他类别。

`AllowAirstrike` 未设置时，各处都沿用原版规则：建筑看 `CanC4`，其他任何类别都是有效目标。光标对建筑仍保留 `InvisibleInGame` 的拒绝。地基尺寸为 1x1 且带 `UndeploysInto=` 的建筑就是 Phobos 的 `IsStrange` 建筑，它读 `units` 位而不是 `buildings` 位。

选武器的那条分支还多一条原版默认：既是资源卸载点又是资源采集点的建筑会被拒绝，除非 `AllowAirstrike` 另有说明。光标不套用这一条，与 Phobos 相同。

## 原生位置

- `TechnoClass::What_Weapon_Should_I_Use` 的 I 分支在 `0x006F3477`，只对可 C4 的建筑返回副武器——而且该建筑不能同时是资源卸载点与资源采集点。Phobos 的 `TechnoClass_WhatWeaponShouldIUse_Airstrike`（`0x006F348F`）改为：除非目标类别在 `AirstrikeTargets` 中且目标类型允许被空袭，否则返回主武器。
- `TechnoClass::What_Action` `0x0051EAE0` 检测悬停建筑的 `CanC4`。Phobos 的 `TechnoClass_WhatAction_AllowAirstrike` 对每个类别都读 `AllowAirstrike`。
- `TechnoClass::CanFire` 会拒绝朝弹头排除的类别、或拒绝被空袭的类型开火（`src/Ext/Techno/Hooks.Firing.cpp`），与武器槽位无关。
- `AirstrikeClass::Fire @ 0x0041D97B` 只有目标为建筑时，才继续走把目标换算成其所在格的代码（`src/Ext/Techno/Hooks.Airstrike.cpp`）。其他目标一律保持为对象，因此出击的飞机会追击移动中的单位。
- `AirstrikeClass_Fire_SetAirstrike` 还会给目标写入 `AirstrikeTargetingMe`，并启动 100000 帧计时器。这个标记对每个 Techno 只有一个指针：后一次 `Fire` 覆盖它，`ResetTarget` 先清空旧目标再标记新目标，`Stop_ResetForTarget` 恢复最后一个仍指向该目标的其它管理者，`PointerGotInvalid` 清空它。Phobos 的 `TechnoClass_DrawShape_GetTintColor` 让每个带标记的 Techno 获得出击拥有者的 `TintColorAirstrike`；只有建筑会进入原版 `UpdateAirstrikeTint` 的阶段更新。
- `TechnoClass::DrawAirstrikeFlare` 只在管理者的目标是建筑时才画线。Phobos 的 `DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)`（“Allow airstrike flare draw to foot”）跳过了这道门控，于是线也能画到 Foot 目标上。

## VERA20K 的归属

- `rules/airstrike_targets.rs` — 位集合、名称列表，以及建筑与飞机的映射。
- `rules/warhead_type.rs` — `AirstrikeTargets=` 的读取。
- `rules/object_type.rs` — `AllowAirstrike=` 的读取及其两个解析辅助函数（光标与选武器各一个）。
- `sim/combat/combat_weapon.rs` — 选武器的 I 分支。
- `sim/combat/fire_error.rs` — `CanFire` 门控。
- `sim/world/airstrike_aircraft.rs` — 目标取对象还是取格。
- `sim/airstrike.rs` — 序列化的单指针 `AirstrikeTargetingMe` 拥有者及其 Fire、ResetTarget、Stop、PointerGotInvalid 更新，外加指示线的建筑门控和目标过期清理。
- `app/presentation/frame.rs` — 直接读取存下来的标记；不再从 manager 目标派生。
- `app/presentation/lighting.rs` — 目标的空袭颜色字。
- `app/input/context_order/infantry.rs` — 光标的回答。

打击本身早已按目标 ID 寻址；这次只需让飞机自己的攻击目标不再是格子，让指示线不再要求目标必须是建筑，并让带标记的非建筑目标继续接收拥有者的颜色字，而不进入只属于建筑的 tint 阶段更新。标记随 Techno 一起存档，因此读档后仍保持同一个拥有者，包括覆盖过更早 manager 标记的拥有者。
