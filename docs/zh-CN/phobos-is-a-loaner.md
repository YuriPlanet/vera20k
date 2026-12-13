---
layout: default
title: "自定义飞机是否为运输机"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义飞机是否为运输机

原版飞机进入地图（`UnLimbo`）时，由游戏自行判定 `IsALoaner`（Techno
`+0x3D4`，VERA 的 `MissionOnly`）：飞机不可选、不可降落，或当前主武器带有
`Camera=yes` 时置位，否则保持清零。

Phobos 允许按 AircraftType 直接指定该标志。不写 `IsALoaner` 时保持原版判定。

```ini
[AircraftType]                 ; rulesmd.ini，或地图自带的类型数据
IsALoaner=yes                  ; yes/no，不写则沿用原版
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[AircraftType] IsALoaner` | 未设置（原版） | 飞机 UnLimbo 时写入 `IsALoaner` 标志的值 |

`IsALoaner=yes` 会让原本应保持清零的可选、可降落、无 Camera 武器的飞机也按
运输机处理；`IsALoaner=no` 会让原本会被置位的飞机不再按运输机处理。这个键
只从 `[AircraftType]` 读取；写在地面单位同名键会被忽略，也不会因此打开
Phobos。`[General] Phobos=no` 仍强制保持原版行为。

在 `0x4143A8`，`AircraftClass::UnLimbo` 读取 `Type +0x230` 的 `Selectable`、
`Type +0xE0A` 的 `Landable`，并检查 GetWeapon(0) 及武器的 `Camera` 字节
`+0x147`；`0x4143EB` 分支写入 `byte ptr [esi + 0x3D4] = 1`，`0x4143F2`
分支跳过这次写入。Phobos 的 `AircraftClass_UnLimbo_CargoPlane` 钩子写入
自定义值后跳到 `0x4143F2`，UnLimbo 的其余步骤继续执行。VERA 在
`GameEntity::retain_aircraft_unlimbo_control` 中拥有同一判定，
`MissionOnly::set` 让显式的 `no` 结果也能保留。
