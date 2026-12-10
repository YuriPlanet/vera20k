---
layout: default
title: "Phobos 坠落伤害"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 坠落伤害

该 Phobos 功能存在于所有构建中，并随 Phobos 开关启用。它替换桥梁坠落触底时固定的“当前生命值”C4 伤害，使单位可以存活，按 `Strength=` 比例受伤，或在水面使用另一套数值。

```ini
[CombatDamage]
FallingDownDamage=1.0             ; 整数或百分比，默认 1.0
FallingDownDamage.Water=           ; 整数或百分比，默认未设置
FallingDownDamage.AllowEMP=true    ; 布尔值，默认 true

[SOMETECHNO]                       ; TechnoType
FallingDownDamage=                 ; 默认继承 [CombatDamage]
FallingDownDamage.Water=           ; 默认继承 [CombatDamage]，再回退到自身 FallingDownDamage
FallingDownDamage.AllowEMP=        ; 默认继承 [CombatDamage]
```

`FallingDownDamage` 在 0 到 1（含 1）之间时是类型 `Strength=` 的比例；负值按单位当前生命值的比例计算；大于 1 时直接作为绝对伤害值。触底伤害通过 C4 弹头结算，并带 `ignore_defenses=true`；自定义落地还会把第六个接收参数传为 `false`，与 Phobos 一致，因此无乘客容量的载具乘员可能在致命落地时逃生。

仅当落地格不是桥面，且其 `LandType` 为 `Water` 或 `Beach` 时使用水面数值。回退顺序为：类型 `FallingDownDamage.Water` → `[CombatDamage] FallingDownDamage.Water` → 类型 `FallingDownDamage` → 全局 `FallingDownDamage`。`FallingDownDamage.AllowEMP=no` 时，处于 EMP 锁定中的坠落单位改为扣除当前生命值，即原版死亡；类型值覆盖全局值。

单位无法进入的落地格（`IsClearToMove` 忽略步兵和载具，使用类型的 `SpeedType`、`MovementZone` 及该格桥面状态）始终先扣除当前生命值，然后才检查 EMP。计算出的伤害为 0 时跳过 `ReceiveDamage`；落地后仍存活的单位会清除 `IsABomb`，不再按坠落炸弹处理。

Phobos 开关关闭时，原版落地伤害不变：通过 C4 弹头扣除当前生命值。

## 原生位置

Phobos 的 `ObjectClass_Update_FallingDown_ToDead`（`0x5F4021`，`src/Ext/Techno/Hooks.cpp`）替换 `ObjectClass::AI` 下落更新中的落地段。类型键在 `src/Ext/TechnoType/Body.cpp` 读取，`[CombatDamage]` 键在 `src/Ext/Rules/Body.cpp` 读取；`Rules/Body.h` 将全局默认初始化为 1.0、`Nullable<double>{}` 和 true，类型值初始化为 null。

## VERA20K 中的归属

- `rules/combat_damage.rs` — 三个 `[CombatDamage]` 字段及默认值。
- `rules/object_type.rs`、`rules/object_type/reader.rs` — 每个 TechnoType 的 `Nullable` 值。
- `sim/movement/parachute_descent.rs` — `object_ai_fall` 的落地分支：桥面/水面判定、不可进入格检查、EMP 门、比例回退和自定义伤害值。
- `rules/ruleset/config_hash.rs` — Phobos 启用时，全局和每类型值进入多人规则摘要。

## 残留

- 未建模 Phobos 的 `onParachuted` 临时标志。VERA 只对自己的 `was_dropped_as_bomb` 对象应用该落地分支；普通伞降也不走原版落地 C4。
- 未移植 Phobos 存活落地后的表现：步兵存活者不会播放 `Swim`/`Ready`、清除 `ShouldDeploy` 或驱散落地格内容；单位存活者不会调用 `UpdatePosition(PCPType::During)`。生命值、水面/EMP 选择和 `IsABomb` 清除等落地状态已实现。
- 自定义比例用 binary64 计算，并按 Rust 的饱和浮点转整数规则向零截断。Phobos 使用 binary32 读取和原生 `static_cast<int>`；常见零售数值结果一致，超出整数范围时 VERA 饱和，而不是触发未定义的原生转换。
