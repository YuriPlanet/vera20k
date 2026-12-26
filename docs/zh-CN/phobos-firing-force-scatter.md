---
layout: default
title: "可选 Phobos 战机攻击强制散开"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选 Phobos 战机攻击强制散开

原版战机打完第一轮连射后，会强制目标格内符合条件的地面单位散开。
后续射击和扫射时，每次开火也会触发散开。Phobos 允许对某种战机或所有战机
关闭此行为，默认保持开启。

```ini
[General]                              ; rulesmd.ini
AircraftFiringForceScatter=yes         ; 未单独设置键的战机使用的默认值

[AircraftType]                         ; rulesmd.ini，或地图自带的类型数据
FiringForceScatter=no                  ; 这架战机不再强制目标格散开
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[General] AircraftFiringForceScatter` | `yes` | 所有未单独设置该键的 AircraftType 的默认行为 |
| `[AircraftType] FiringForceScatter` | 跟随 `[General]` | 设为 `no` 时，这架战机攻击开火后不再强制目标格散开 |

AircraftType 自己的值优先于全局值，未设置时继承全局。这个键只从 `[AircraftType]`
读取；写在地面单位的同名键会被忽略，也不会借此打开 Phobos。即使两个键都写成
`no`，`[General] Phobos=no` 仍强制保持原版行为。

攻击任务在 state 4 的连发后、state 5 的补射后，以及扫射和最后一枚炸弹的每一发后，都会调用
`CellClass::Scatter_Objects @ 0x00481670`（源点是战机的 `Location`，并设置
强制散开）。Phobos 在这些调用附近的六个位置打补丁（`0x0041847E`、
`0x004186DD`、`0x0041882C`、`0x0041893B`、`0x00418A4A`、`0x00418B46`），
挂上 `AircraftClass_MissionAttack_ScatterCell1/2`；当
`AircraftTypeExt::FiringForceScatter.Get(RulesExt::Global()->
AircraftFiringForceScatter)` 为 false 时，钩子返回并跳过这些调用。VERA 在
`rules::phobos_firing_force_scatter` 中读取同样的“类型优先、再取全局”链，
结果为 false 时，`combat::aircraft_release` 中的攻击不会触碰目标格。

这个开关只控制战机攻击对目标格造成的强制散开。受伤、建造、出售建筑等来源的
散开不受影响；攻击本身仍会开火、消耗弹药，并按原来的任务状态继续推进。
