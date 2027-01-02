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

单位无法进入的落地格（`IsClearToMove` 忽略步兵和载具，使用类型的 `SpeedType`、`MovementZone` 及该格桥面状态）始终先扣除当前生命值，然后才检查 EMP。该碰撞死亡和 EMP 死亡都会在落地善后前返回，保留 `IsABomb`，与 Phobos 一致。计算出的伤害为 0 时跳过 `ReceiveDamage`；落地后仍存活的单位会清除 `IsABomb`，不再按坠落炸弹处理。

步兵存活者还会清除 `ShouldDeploy`；水面播放 `Swim`，陆地播放 `Ready`，除非当前序列已经是 Phobos 所比较的那个；若它不是落点格内容链的尾端，还会从落地格驱散。单位存活者调用 `UnitClass::UpdatePosition(PCPType::During)`。

当类型转换让空中对象的 Locomotor 变为既非 Fly、非 Hover、也非 Jumpjet 时，Phobos 还会给它设置 `OnParachuted`。它检查的是新类型的 Locomotor：Jumpjet 转为地面类型会坠落，地面类型转为 Jumpjet 则继续飞行。对于仍处于 `IsABomb` 状态的对象，下一次正常落地会消费该标志并跳过自定义比例伤害，使转换后的对象无坠落伤害地着陆；落地格不可进入时仍按碰撞死亡处理。

Phobos 开关关闭时，原版落地伤害不变：通过 C4 弹头扣除当前生命值。

## 高架桥的外侧车道

每座高架桥都有一条边缘车道只属于桥体，任何单位都开不上去。开启 Phobos 后，通行检查会拒绝这条车道的桥面（`CellClass_IsClearToMove_BridgeEdges`，hook `0x4834E5`）。桥上的单位散开时不再选它；坠落到上面的物体会坠毁，和落在其他无法进入的格子上一样，在它上方被转换成地面类型的飞行单位也是如此。

## 原生位置

Phobos 的 `ObjectClass_Update_FallingDown_ToDead`（`0x5F4021`，`src/Ext/Techno/Hooks.cpp`）替换 `ObjectClass::AI` 下落更新中的落地段。类型键在 `src/Ext/TechnoType/Body.cpp` 读取，`[CombatDamage]` 键在 `src/Ext/Rules/Body.cpp` 读取；`Rules/Body.h` 将全局默认初始化为 1.0、`Nullable<double>{}` 和 true，类型值初始化为 null。

## VERA20K 中的归属

- `rules/combat_damage.rs` — 三个 `[CombatDamage]` 字段及默认值。
- `rules/object_type.rs`、`rules/object_type/reader.rs` — 每个 TechnoType 的 `Nullable` 值。
- `sim/movement/parachute_descent.rs` — `object_ai_fall` 的落地分支：桥面/水面判定、不可进入格检查、EMP 门、比例回退、自定义伤害值以及存活后的步兵/单位善后。
- `sim/object_fall.rs`、`sim/game_entity.rs` — 临时的 `OnParachuted` 标志和自由落体启动。
- `sim/game_entity/type_conversion.rs` — 空中类型转换时启动自由落体并设置 `OnParachuted` 的分支。
- `sim/movement/per_cell.rs` — 单位存活者 `UpdatePosition` 使用的 reason 1（`During`），它跳过 reason 0 和 2 才有的 MCV 展开重试（`UnitClass::Per_Cell_Process @ 0x00739EC0`）。
- `rules/ruleset/config_hash.rs` — Phobos 启用时，全局和每类型值进入多人规则摘要。

## 兼容说明

- 自定义比例用 binary64 计算，并按 Rust 的饱和浮点转整数规则向零截断。Phobos 使用 binary32 读取和原生 `static_cast<int>`；常见零售数值结果一致，超出整数范围时 VERA 饱和，而不是触发未定义的原生转换。
