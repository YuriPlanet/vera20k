---
layout: default
title: "可选的 Phobos AlternateFLH 空间选择"
lang: zh-CN
---

# 可选的 Phobos AlternateFLH 空间选择

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

> **支持状态：已实现，可选开启。** 标题里的“可选”指运行时可由 Phobos 开关关闭，不表示未移植。

该特性存在于每个构建中。只要规则或 Art 含有 `AlternateFLH.OnTurret=` 或 `AlternateFLH.ApplyVehicle=`，或 `[General] Phobos=yes` 打开 Phobos，本局就启用它；Phobos 关闭时保持原版开火原点。两个键分别决定备用开火偏移跟随炮塔还是车体，以及 Unit 乘客能否从开顶运输载具的端口开火。

```ini
[General]                         ; rulesmd.ini
AlternateFLH.OnTurret=yes         ; 布尔值，默认 yes
AlternateFLH.ApplyVehicle=no      ; 布尔值，默认 no

[SOMETECHNO]                      ; 一个 TechnoType 的 Art 段
AlternateFLH.OnTurret=            ; 可空布尔值，未设置时取 [General]
AlternateFLH.ApplyVehicle=        ; 可空布尔值，未设置时取 [General]
```

两个 ART 键都是可空值。未设置或留空时取 `[General]` 默认值；`yes`/`no` 为该类型单独设定。在任一层读到任一键都算 Phobos 输入，会为这一局打开 Phobos。`[General] Phobos=no` 会关闭本特性，启动设置是更外层的结果。存档、回放和在线对局中的每个玩家都会随规则携带相同的解析值。

## `AlternateFLH.OnTurret`

该键只作用于备用武器分支，即由负的开火索引选中的分支。`yes` 时，备用偏移使用炮塔朝向和 `TurretOffset=`；`no` 时保持相对于车体。车体空间变换会跳过 `TurretOffset=` 和炮塔的相对旋转，改用车身朝向。

类型满足“建筑，或 `Turret=yes`”时才进入炮塔空间。因此建筑在默认 `yes` 下仍走炮塔空间，键为 `no` 时改走车体空间。建筑没有 locomotor，所以它的车体空间点是不旋转的原始 FLH，落在世界 X 方向，而不是按作者写的车身朝向再旋转一次。

Phobos 开启时，常规武器（非负索引）在类型既不是建筑、也没有 `Turret=yes` 时同样走车体空间。这来自 Phobos 的 `TechnoClass_GetFLH` 钩子：常规分支始终传入 `allowOnTurret=true`，而 `GetFLHAbsoluteCoords` 仍会检查 `Turret || !isFoot`；没有第三个键控制它。Phobos 关闭时，VERA 保持原版变换。

## `AlternateFLH.ApplyVehicle`

该键只从**运输载具**的 Art 段读取，从不读取乘客自己的同名键。开顶运输载具中的 Unit 乘客在键为 `yes` 时，从载具的 `AlternateFLH[k-1]` 开火，`k` 是它从车头算起、从 1 开始的货舱位置；`no`（默认）则回退到乘客自己的武器 FLH。

Infantry 乘客无论 `AlternateFLH.ApplyVehicle` 如何都使用载具端口；载具的 `AlternateFLH.OnTurret` 仍决定该端口按炮塔空间还是车体空间变换。Aircraft 乘客保持自己的 FLH，因为 Phobos 只在 `UnitClass` 上安装这个覆盖。乘客自己的 `AlternateFLH.ApplyVehicle` 不参与判断。

载具的 `AlternateFLH.OnTurret` 还决定它的端口是在炮塔空间还是车体空间中变换。对于开顶端口，载具类型必须是建筑或 `Turret=yes`，才会进入炮塔空间。

## 连发奇偶

Phobos 开启时，备用分支和开顶载具端口会跳过原版的连发奇偶横向镜像，因此它们的横向偏移不会在交替射击时翻转。常规武器仍保留原版镜像。

## 范围

本链读取原版的五个备用端口，即 `AlternateFLH0` 到 `AlternateFLH4`。Phobos 可选的第六项 `AlternateFLH5` 是另一条读取，不属于本链。第五个之后的货舱位置使用零 FLH。

## 原生位置

- `Ext/Techno/Hooks.Firing.cpp:1004-1028` 安装 `UnitClass` 的 GetFLH 覆盖（vtable `0x7F5D20`）。第 1012 行读取载具的 `AlternateFLH.ApplyVehicle`，不查询乘客的扩展。
- `Ext/Techno/Hooks.Firing.cpp:1062-1071` 读取负索引的 `AlternateFLHs` 项、应用 `AlternateFLH.OnTurret`，并跳过连发奇偶。`TechnoClass_GetFLH` 的钩子位于 `0x6F3AEB`。
- `Ext/Techno/Body.Internal.cpp:48-66` 是 `GetFLHAbsoluteCoords`：只有 `allowOnTurret && (pType->Turret || !isFoot)` 成立时才应用炮塔矩阵。
- `Ext/TechnoType/Body.cpp:1365-1366` 把两个 ART 键读为 `Nullable<bool>`。
- `InfantryClass::GetFLH @ 0x00523250` 和 `CargoClass::IndexOf @ 0x00473500` 提供原版开顶端口和货舱位置。

## VERA20K 的归属

- `rules/weapon_offsets.rs` — 保留的可空 ART 字段、`phobos_read` 读取过程和 getter。
- `rules/object_type/queries.rs` — 两个 TechnoType 查询。
- `rules/ruleset/general.rs` — `[General]` 默认值和读取。
- `rules/ruleset/config_hash.rs` — Phobos 规则摘要中的全局值和逐类型值。
- `sim/combat/fire_coord.rs` — 备用分支选择、车体空间朝向、开顶载具端口、连发奇偶跳过，以及三个回归测试。
