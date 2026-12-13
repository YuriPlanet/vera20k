---
layout: default
title: "自定义着陆朝向"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义着陆朝向

`LandingDir` 与 `AircraftDockingDirN` 用于指定飞机着陆时面向的朝向。它们作用于飞行更新中的着陆查询；未开启 Phobos 时仍走原版 `AircraftClass::Landing_Direction`。

```ini
[AudioVisual]
PoseDir=0                          ; 兜底朝向，0-255

[AircraftTypes]
0=ORCA
[ORCA]
AirportBound=yes
LandingDir=64                      ; 0-255，默认 PoseDir

[BuildingTypes]
0=GAAIRC
[GAAIRC]
NumberOfDocks=2
AircraftDockingDir=32              ; 等同于 AircraftDockingDir0
AircraftDockingDir0=32             ; 第 0 个停靠位的朝向
AircraftDockingDir1=96             ; 第 1 个停靠位的朝向
```

## 行为

建筑的停靠位朝向优先于飞机的 `LandingDir`。VERA 通过飞机无线电 0 号槽的联络找到建筑，再用建筑上该飞机的联络槽确定停靠位序号；联络缺失或序号未知时读取建筑的 0 号位。

`AircraftDockingDir` 与 `AircraftDockingDir0` 是同一个设置。后续停靠位没有单独写 `AircraftDockingDirN` 时也回落到 0 号位。停靠位键仅在 `NumberOfDocks > 0` 时读取，超出该数量的停靠位会被忽略。

`LandingDir` 是 0-255 的方向字节。对 `AirportBound=false` 的飞机，负值表示“按当前朝向着陆”，其他值取低字节。即使 `LandingDir` 为负，建筑停靠位方向仍然优先。

开启 Phobos 且两个覆盖都没有设置时，停靠或带联络的着陆使用 `[AudioVisual] PoseDir=`，按 Phobos 的 `DirStruct(PoseDir).Raw` 作为 256 向字节处理。野外着陆（没有停靠或联络）使用 `PoseDir.Field`，其默认值为 32 × `PoseDir=`；这保持原版按八方向解释的野外着陆方向。未开启 Phobos 时原版路径不变：联络和乘客朝向按八方向左移 13，`PoseDir` 同样左移 13。

## 原生位置

- `AircraftClass::Landing_Direction @ 0x0041B760` 是原版查询（无线电联络 `0x0065AE30`/`0x0065AD40`、乘客，再到 Rules `PoseDir +0x44`）。
- Phobos `AircraftExt::GetLandingDir` 接入飞行更新钩子 `FlyLocomotionClass_FlightUpdate_LandingDir @ 0x4CF31C`。钩子保存 `DirStruct(dir).Raw`；`DirStruct` 把方向字节转换为 `byte << 8`。
- 原版调用把八方向值左移 13；Phobos 返回的已经是 16 位朝向，不能再左移。

## VERA20K 归属

- `src/rules/object_type.rs`、`src/rules/object_type/reader.rs` — 可空的 `LandingDir` 与每停靠位方向向量，经全局 `phobos_read` 探针读取，使单个键即可开启 Phobos。
- `src/rules/object_type/queries.rs` — `phobos_aircraft_docking_dir`，含 0 号位回落。
- `src/sim/aircraft/landing_base.rs` — `landing_direction` 的原版与 Phobos 分支，以及 `phobos_dock_direction`——飞行更新、生产出口和 Grand Opening 共用的建筑侧查询。
- `src/rules/ruleset/config_hash.rs` — `phobos-landing-direction-v1` 覆盖解析后的 `LandingDir` 与按建筑停靠位方向。
- `src/sim/production/production_queue.rs` — 工厂出口在 Unlimbo 与 `PoseDir.Production` 兜底前使用建筑方向。
- `src/sim/building_art.rs` — HoverPad 的 Grand Opening 在 `PoseDir.Production` 兜底前使用同一建筑方向。
- `src/sim/world/fly_process.rs` — 两个调用点直接使用返回的 16 位朝向。

回归测试：`phobos_reads_landing_and_docking_directions`、`nonpositive_docks_leave_no_docking_direction`、`aircraft_docking_dir_alone_is_slot_zero`、`building_slot_direction_overrides_the_aircraft_landing_dir`、`aircraft_landing_dir_is_a_256_way_heading`、`positive_landing_dir_applies_to_non_airport_bound_aircraft`、`negative_landing_dir_on_a_non_airport_bound_aircraft_keeps_current_heading`、`phobos_dock_default_is_pose_dir_as_a_256_way_byte`、`phobos_field_default_scales_pose_dir_by_32`、`stock_landing_direction_keeps_the_eight_way_pose_shift`、`an_airfield_puts_each_aircraft_it_builds_on_its_own_pad`、`a_hover_pad_grand_opening_spawns_its_pad_aircraft`。

## 残留

- 未读取 `AircraftDockingDir.DefaultToPoseDir`；实现采用其默认 `true`（回落到飞机或 PoseDir）的行为。
- 未移植 `AircraftExt::GetLandingDir` 的 spawner owner 分支。
- 生产出口与 Grand Opening 在 HELLO 建立联络之前执行，因此只看到 0 号位回落；飞机获得停靠位后才会应用每停靠位的 `AircraftDockingDirN`。
- 对有效停靠位但没有单独 `AircraftDockingDirN` 的情况，VERA 按需求回落到 0 号位；Phobos 源码在该情况下会继续走建筑/飞机默认值。此回落是有意的。
