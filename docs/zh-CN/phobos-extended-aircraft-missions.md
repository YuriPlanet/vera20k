---
layout: default
title: "扩展的战机任务"
lang: zh-CN
---

# 扩展的战机任务

Phobos 的 `ExtendedAircraftMissions` 系列让 `AirportBound=yes` 的战机可以使用路径点、飞往水上目的地，并在目标消失后继续执行任务。所有构建都会读取这些键；`[General] ExtendedAircraftMissions=no`（默认）时，原版战机任务逐字节照常执行。

```ini
[General]                                      ; rulesmd.ini
ExtendedAircraftMissions=                      ; boolean，默认 false
ExtendedAircraftMissions.UnlandDamage=         ; integer，默认 -1

[AIRCRAFTTYPE]                                 ; [AircraftTypes] 的一项
ExtendedAircraftMissions=                      ; boolean，默认继承 General
ExtendedAircraftMissions.SmoothMoving=         ; boolean，默认继承类型有效值
ExtendedAircraftMissions.EarlyDescend=         ; boolean，默认继承类型有效值
ExtendedAircraftMissions.RearApproach=         ; boolean，默认继承类型有效值
ExtendedAircraftMissions.FastScramble=         ; boolean，默认继承类型有效值
ExtendedAircraftMissions.UnlandDamage=         ; integer，默认继承 General
```

`ExtendedAircraftMissions.UnlandDamage` 是空中 `AirportBound=yes` 战机在没有可用停机位时每 4 帧受到的伤害。`-1` 表示立即坠毁（只建议在扩展开启时使用）；`0` 表示不扣血、继续盘旋。

## 任务行为

- **路径点与水上目的地。** 开启后，战机的路径规划接受路径点，落点检查改用战机自身的 `SpeedType=`／`MovementZone=`，不再固定为 `Track`／`Normal`，因此 Winged 战机可以保留水上目的地。
- **Guard／AreaGuard。** `[G]` 与 `[Ctrl]+[Alt]` 会在当前位置周围搜索，目标被摧毁或弹药耗尽时立即返航（战机指令是一次性的）。Guard 把警戒目标写入 `ArchiveTarget`；AreaGuard 围绕该档案点侧向盘旋，用 Area 威胁掩码重新选目标，开始攻击时清掉档案点。
- **Attack Move。** `[Ctrl]+[Shift]` 朝目的地移动，并在航线上搜索目标；弹药耗尽或到达目的地即返航。自动选中的目标被摧毁但仍有弹药时，继续飞往目的地。
- **闭环路径。** 闭环让战机沿节点巡逻，搜索自身当前位置 `GuardRange` 内的目标；弹药耗尽后返航、补弹，再自动起飞继续巡逻。
- **紧急起飞。** `Helipad=yes` 建筑被摧毁时，停靠在该建筑且有效 `FastScramble` 为真的战机收到 `RUN_AWAY`，而不是原版的 `Strength*10` C4 伤害。
- **不坠机空闲。** 有效 `UnlandDamage` 非负时，本应在无停机位时进入空闲的战机改为在友方机场格上空以 AreaGuard 盘旋，而不是坠毁。
- **SmoothMoving。** 距目的地小于 `max(SlowdownDistance/2, 转弯半径)` 时先尝试下一个路径节点；没有下一节点且没有排队 AreaGuard 时进入空闲，不再飞过头。
- **EarlyDescend／RearApproach。** 返航战机可在 `SlowdownDistance` 内开始下降（EarlyDescend）；RearApproach 则从 `LandingDir` 的反方向进场，并且要先对齐着陆朝向才混合下降高度。

## 原生位置

| 行为 | 钩子 |
| --- | --- |
| 路径点准入与 `NoAircraft` 放行 | `AircraftClass::CanUseWaypoint`，`0x41CB50` |
| 水上落点 | `FootClass_IsLandZoneClear_ReplaceHardcode`，`0x4DDD66` |
| SmoothMoving | `0x4168C7`、`0x416A0A` |
| Guard -> AreaGuard | `0x41A5C7` |
| AreaGuard 盘旋／补弹 | `0x41A96C`、`0x41A982` |
| Attack 目标消失 | `0x418CD1` |
| 特殊降落（EarlyDescend／RearApproach） | `0x4CF190` |
| 无停机位伤害、不坠机空闲 | `0x414DA8`、`0x4179F7`、`0x417B82` |
| FastScramble | `0x4425B6`，跳至 `0x44259D` |

## VERA20K 的归属

- `rules/ruleset/general.rs` — 全局开关与 `UnlandDamage` 默认值。
- `rules/object_type.rs`、`rules/object_type/reader.rs`、`rules/object_type/queries.rs` — 六个可空类型字段、读取器与继承访问器。
- `sim/world/planning.rs` — 路径点准入、空弹不续路径、`Simulation::try_next_planning_node`。
- `sim/world/fly_landing.rs` — 使用战机自身的速度类型／移动区域。
- `sim/world/aircraft_move.rs`、`sim/aircraft/move_mission.rs` — SmoothMoving。
- `sim/aircraft/guard_mission.rs`、`sim/world/techno_ai/aircraft_guard.rs` — Guard／AreaGuard 与围绕档案点的侧向盘旋。
- `sim/aircraft/attack_mission.rs`、`sim/combat/aircraft_release.rs` — Attack 目标消失后的去向。
- `sim/world/fly_process.rs` — EarlyDescend／RearApproach。
- `sim/world/techno_ai/aircraft_guard.rs`、`sim/aircraft/idle_entry.rs` — UnlandDamage、返航朝向退出与不坠机空闲。
- `sim/world/lifecycle/detach.rs` — 机场被摧毁时的 FastScramble。
- `sim/docking/airfield_reload.rs` — 补弹后恢复路径。

## 残留

- 未建模原生 `TargetingTimer` 与 `IsLocked`；AreaGuard 每次更新都重新选目标，盘旋目的地也不受锁定标志影响。
- `DockNowHeadingTo` 用第一个停机坪无线电接触代替，未单独保存原生建筑指针。
- RearApproach 只调整进场朝向，未复制 Phobos 目的地侧向偏移形成的最后一段弧线；该偏移只影响可见转弯半径。
- 扩展任务没有每帧执行 `TryNearestDockBuilding`；停机位搜索仍由 `Enter` 任务与每 4 帧的原版 UnlandDamage 路径负责。
- 鼠标悬停替换 Guard 目标与 `GreatestThreat` 的允许威胁替换尚未移植。
- 侧向盘旋使用 `f64` 运算与 Fly 的直接 `Move_To`，不是 x87 精确复刻；偏移量在一帧移动分辨率内。
