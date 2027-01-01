---
layout: default
title: "无炮塔载具在武器冷却时转向目标"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 无炮塔载具在武器冷却时转向目标

每个 VERA20K 构建都包含此项 Phobos 功能。无炮塔载具通常要等到武器冷却结束，才把车体转向目标。启用 `NoTurret.TrackTarget` 后，武器正在冷却时 `GetFireError` 会回答 `FACING`，于是 `Fire_At_Target` 在冷却期间就开始转动车体，而不是等到冷却结束。

```ini
[General]
NoTurret.TrackTarget=no    ; 布尔，默认 no

[VehicleTypes]
0=SOMEVEHICLE
[SOMEVEHICLE]
Turret=no
NoTurret.TrackTarget=      ; 可空布尔；未设置时继承 [General]
```

- `[General] NoTurret.TrackTarget=`（布尔，默认 `no`）：全局开关。
- `[VehicleType] NoTurret.TrackTarget=`（可空布尔）：类型自己的值；未设置时继承全局。类型上的 `no` 会覆盖全局的 `yes`。
- 只有 `Vehicle` 类型会读取类型键；Phobos 将其存放在 `UnitTypeExt`，因此步兵或飞机类型上的同名键会被忽略，也不会打开 Phobos 开关。
- 钩子只对没有炮塔的类型生效，且单位不能正在 warping in。`Turret=yes` 的载具保持正常的炮塔朝向。
- 车体已对齐时，原来的 `REARM` 仍然有效：`0x00741300` 的 `locomotor_can_fire` 在 locomotor 表示可以开火时返回先前保存的错误，因此 U13 不会把成功回答变成剩余 ROF 期间的射击。
- 冷却转向分支会越过 U4 的 cell 与 `DeployToFire` 查询：钩子继续到 `0x007410C3`，即这两项之后；而 `OK` 或 `FACING` 基础错误仍会在 `0x00741050` 询问 cell。
- 使用 `OmniFire=yes` 武器并设置 `OmniFire.TurnToTarget=yes` 的 Jumpjet，通过 `UnitClass_UpdateFiring_OmniFireTurnToTarget`（`0x00736E6E`）遵循同一设置。普通的 Jumpjet `FACING` 分支仍只在 `Cruising` 之外更新 locomotion 朝向。
- 当 `[General] Phobos=no` 或选项开关为 **Off** 时，键仍被保留但没有效果。

## 受 EMP 影响时的炮塔

开启 Phobos 后，受 EMP 影响的载具不再接受新的炮塔朝向。已经开始的转动会转完。原版仍会把炮塔转回车体方向；只是失去控制中心的遥控坦克，在 Phobos 下也照样转回（`UnitClass_UpdateRotation_TurretFacing_EMP`，hook `0x00736990`）。

## 原生位置

- `NoTurret.TrackTarget` 分别读入 `RulesExt::Global()->NoTurret_TrackTarget` 和 `UnitTypeExt::NoTurret_TrackTarget`；后者是 `Nullable<bool>`，未设置时回退到全局。
- `DEFINE_HOOK(0x7410BB, UnitClass_GetFireError_CheckFacingError, 0x8)`（`src/Ext/Techno/Hooks.Misc.cpp`）：`OK` 继续到 `0x7410C3`；否则返回 `REARM` 到 `0x74132B`，除非类型值为真、类型没有炮塔且单位不在 warping in。`REARM` 分支继续到 `0x7410C3`，越过 cell 查询。
- `UnitClass::GetFireError @ 0x00740FD0`：U11 检查 `Turret=`，U12 比较朝向（`OmniFire` 跳过），U13 在 `0x00741300` 询问 locomotor 的 `Can_Fire`；返回 0 时返回 `[esp+0x28]` 保存的错误（先前的 `REARM`），非 0 时返回该错误。
- `DEFINE_HOOK(0x736E6E, UnitClass_UpdateFiring_OmniFireTurnToTarget, 0x9)`（`src/Ext/Unit/Hooks.Jumpjet.cpp`）：对 `OK` 或 `REARM`，当所选武器具有 `OmniFire` 与 `OmniFire.TurnToTarget`、单位未移动且不在 warping in 时，Jumpjet 转动 `LocomotionFacing`，其他单位转动 `PrimaryFacing`。
- 来源：`src/Ext/Rules/Body.cpp`、`src/Ext/Rules/Body.h`、`src/Ext/UnitType/Body.cpp`、`src/Ext/UnitType/Body.h`、`src/Ext/Techno/Hooks.Misc.cpp` 和 `src/Ext/Unit/Hooks.Jumpjet.cpp`。

## VERA20K 的归属

- `rules/ruleset/general.rs`：全局键及其 `false` 默认值。
- `rules/object_type.rs` 与 `rules/object_type/reader.rs`：仅 `Vehicle` 的可空类型键。
- `rules/ruleset/country_side.rs`：`no_turret_track_target_for` 在 Phobos 开关后解析类型值对全局的回退。
- `sim/combat/fire_error.rs`：`tracking_rearm` 让无炮塔、未 warping 的单位跳过 U4 的 cell 查询与 `REARM` 返回；U13 尾段在 locomotor 回答 `OK` 时恢复先前的 `REARM`。
- `sim/combat/fire_error_world.rs`：从规则所有者填入 `FirerTypeFacts::no_turret_track_target`。
- `sim/combat/parallel_fire.rs` 与 `sim/combat/world_fire.rs`：`OmniFire` 转向使用同一个访问器，并保留固定载具的车体门禁。
- `rules/ruleset/config_hash.rs`：`phobos-no-turret-track-target-v1`，仅在 Phobos 打开且全局为真或至少一个载具类型设置了覆盖时参与摘要。
- 测试：`rules/phobos_fixed_vehicle_tests.rs` 和 `sim/combat/fire_error_tests.rs`。
