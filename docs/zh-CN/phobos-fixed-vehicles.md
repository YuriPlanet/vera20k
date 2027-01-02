---
layout: default
title: "固定载具（`Speed=0`）"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 固定载具（`Speed=0`）

每个 VERA20K 构建都包含此项 Phobos 功能。Phobos 开关打开时，`Speed` 为 0 的 `VehicleType` 永久固定。原版数据没有这样的类型；Phobos 关闭时，`Speed=0` 仍按原版行为处理。

```ini
[General]
Phobos=yes                 ; 打开开关；速度 0 没有自己的键

[VehicleTypes]
0=TEST
[TEST]
Speed=0                    ; 该载具类型固定
```

- 只对 `VehicleTypes` 条目生效。步兵、飞机或建筑类型即使 `Speed=0` 也不会固定。
- 固定载具拒绝任何新目的地：请求在到达 locomotor 之前被拒绝，已有目的地会被清除。若请求与当前持有的目的地相同，则按原版 `AssignDestination` 在固定检查之前提前返回。
- 待执行的 `Move` 或 `Hunt` 任务会改为 `Guard`；已有的已部署载具 `Move` 路径给出相同结果。
- 车体与 locomotor 朝向保持不动。若类型带炮塔，炮塔仍可独立瞄准。
- 超出射程时按 `0x0074132B` 返回 `ILLEGAL` 而不是 `RANGE`：固定载具不会保留或追击射程外的目标。
- **不要用于可建造载具。** 工厂生产出的载具无法驶出工厂；此警告与 Phobos 相同。
- 此功能没有自己的 ini 键。必须由 `[General] Phobos=yes`，或规则、模式、地图中的其他 Phobos 键打开开关。
- Phobos 的 `MovementRestrictedTo` 也会参与 `FootExt::CannotMove`；这里 `TurretResponse` 的复位判定使用了该地形分支，包括 `LocomotorSource`、`Tunnel` 以及水面/海滩桥面分支。其他 `CannotMove` 钩子仍只把 `Speed=0` 的载具视为固定。

## 原生位置

- Phobos `FootExt::CannotMove`（`src/Ext/Foot/Body.cpp`）对 `pType->Speed == 0` 返回真；原生字段位于 `TechnoTypeClass+0x678`。
- 目的地：`DEFINE_HOOK(0x741AA7, UnitClass_AssignDestination_DisallowMoving, 0x6)` 跳到 `0x743173`。相同目的地检查位于 `0x741A80..0x741A96`，在钩子之前执行；VERA20K 因此把该提前返回放在拒绝之前。
- 车体旋转：`DEFINE_HOOK(0x736B60, UnitClass_RotationAI_DisallowMoving, 0x6)` 在类型固定时跳到 `0x736AFB`；VERA20K 在 `sim/movement/turret.rs` 实现了 Phobos 的 `TurretResponse` 覆盖及其 `FootExt::CannotMove` 输入。
- 射程：`DEFINE_HOOK(0x74132B, UnitClass_GetFireError_DisallowMoving, 0x6)` 在 `FootExt::CannotMove` 为真时把 `RANGE` 改为 `ILLEGAL`。
- 移动任务：`DEFINE_HOOK(0x73EFC4, UnitClass_Mission_Hunt_DisallowMoving, 0x6)` 调用 `HandleHunt`，排队 `Guard`；`DEFINE_HOOK(0x4D4203, FootClass_Mission_Move_DisallowMoving, 0x6)` 进入 idle。VERA20K 通过共用的任务处理器排队 `Guard` 来回答两者。
- 来源：`src/Ext/Foot/Body.cpp`、`src/Ext/Foot/Hooks.DisallowMoving.cpp` 和 `src/Ext/UnitType/Body.h`。

## VERA20K 的归属

- `rules/object_type.rs`：现有的 `Speed` 字段，读取自 `TechnoTypeClass+0x678`。
- `rules/ruleset/country_side.rs`：`fixed_vehicle_for` 要求 Phobos 开关、`Vehicle` 类别和 `speed == 0`。
- `sim/movement/track_path.rs`：`set_unit_destination` 在相同目的地检查之后拒绝固定载具，并清除其 NavCom。
- `sim/movement/parallel_pass.rs`：`compute_one_mover` 返回 `PureMove::NoOp`，即使存在旧路径也不会移动或转动车体。
- `sim/world/techno_ai/mission_handlers.rs`：固定载具的 `Unit` `Move` 与 `Hunt` 排队 `Guard`。
- `sim/world/unit_post.rs`、`sim/combat/parallel_fire.rs` 与 `sim/combat/world_fire.rs`：车体、Jumpjet locomotion 与 OmniFire 的转向写入查询 `fixed_vehicle_for`；炮塔写入不查询。
- `rules/ruleset/config_hash.rs`：`phobos-fixed-vehicles-v1`，仅在 Phobos 打开且至少有一个 `Speed=0` 的载具类型时参与摘要。
- 测试：`rules/phobos_fixed_vehicle_tests.rs`、`sim/movement/track_fresh.rs`、`sim/world/techno_ai/tests.rs` 和 `sim/combat/fire_error_tests.rs`。
