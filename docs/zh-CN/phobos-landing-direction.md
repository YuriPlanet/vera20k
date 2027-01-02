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

`LandingDir`、建筑的 `AircraftDockingDir*` 与 `AircraftDockingDir.DefaultToPoseDir` 用于指定飞机着陆时面向的朝向。它们作用于飞行更新中的着陆查询；未开启 Phobos 时仍走原版 `AircraftClass::Landing_Direction`。

```ini
[AudioVisual]                         ; rulesmd.ini
PoseDir=0                             ; 兜底朝向，0-255
AircraftDockingDir.DefaultToPoseDir=yes ; 默认 true

[AircraftTypes]
0=ORCA
[ORCA]
AirportBound=yes
LandingDir=64                         ; 0-255，默认 PoseDir

[BuildingTypes]                       ; rulesmd.ini
0=GAAIRC
[GAAIRC]
NumberOfDocks=2
AircraftDockingDir=32                 ; 等同于 AircraftDockingDir0
AircraftDockingDir0=32                ; 第 0 个停靠位的朝向
AircraftDockingDir1=96                ; 第 1 个停靠位的朝向

[GAAIRC]                              ; artmd.ini，可选的按建筑覆盖
AircraftDockingDir.DefaultToPoseDir=no
```

## 行为

属于生成者的飞机（如航母的大黄蜂、驱逐舰的鱼鹰）降落时朝向生成者当时的朝向，优先于本页所有键。

建筑的停靠位朝向优先于飞机的 `LandingDir`。VERA 通过飞机无线电 0 号槽的联络找到建筑，再用建筑上该飞机的联络槽确定停靠位序号；联络缺失或序号未知时读取建筑的 0 号位。

`AircraftDockingDir` 与 `AircraftDockingDir0` 是同一个设置。后续停靠位没有单独写 `AircraftDockingDirN` 时也回落到 0 号位。停靠位键仅在 `NumberOfDocks > 0` 时读取，超出该数量的停靠位会被忽略。

没有适用的显式 `AircraftDockingDir*` 时，由 `AircraftDockingDir.DefaultToPoseDir` 决定回退。全局键位于 rulesmd.ini 的 `[AudioVisual]`，默认 `true`；建筑 ART 中的同名键覆盖全局值。有效值为 `false` 且查询不是生产出口时，飞机改用建筑当前的 `PrimaryFacing`，而不是朝向默认值。该朝向跟随建筑的既定或动态朝向，例如地图编辑器方向、`StartFacing`，或游戏中转动的建筑。

有效值为 `true` 时，停靠查询继续检查飞机的 `LandingDir`，再落到原版朝向默认值：停靠或带联络的着陆使用 `[AudioVisual] PoseDir=`，按 256 向字节处理；野外着陆（没有停靠或联络）使用 Phobos `PoseDir.Field`，其默认值为 32 × `PoseDir=`，保持原版按八方向解释的野外朝向。生产查询会跳过 `false` 分支，但出厂出口和 Grand Opening 仍会在显式停靠朝向之后、`PoseDir.Production` 之前检查飞机的 `LandingDir`。

未开启 Phobos 时仍走原版路径：联络和乘客朝向按八方向左移 13，`PoseDir` 同样左移 13。开启 Phobos 但没有显式停靠或着陆朝向时，按上文的默认值处理。

## 原生位置

- `AircraftClass::Landing_Direction @ 0x0041B760` 是原版查询（无线电联络 `0x0065AE30`/`0x0065AD40`、乘客，再到 Rules `PoseDir +0x44`）。
- Phobos `AircraftExt::GetLandingDir`（`src/Ext/Aircraft/Body.cpp:128-193`）接入飞行更新钩子 `FlyLocomotionClass_FlightUpdate_LandingDir @ 0x4CF31C`。钩子保存 `DirStruct(dir).Raw`；`DirStruct` 把方向字节转换为 `byte << 8`。`AircraftDockingDir.DefaultToPoseDir` 关闭且查询不是生产出口时，返回建筑的 `PrimaryFacing.Current().GetDir()`。
- 全局键在 `src/Ext/Rules/Body.cpp:645` 从 `[AudioVisual]` 读取（`AircraftDockingDir_DefaultToPoseDir`，默认 `true`）；建筑 ART 键在 `src/Ext/BuildingType/Body.cpp:759-779` 读取。
- `BuildingClass::ExitObject` 会两次询问同一朝向：`0x443FC7` 的 Unlimbo 调用传 `isProduction=false`，因此 `false` 分支可以提供建筑朝向；`0x44402E` 传 `isProduction=true`，把 `PoseDir.Production` 写入 `SecondaryFacing`（启用 `ExtendedAircraftMissions` 时也写入 `PrimaryFacing`）。
- `BuildingClass_GrandOpening` 在 `0x446F67` 询问该朝向，`0x446F57` 先把建筑设为上下文，用于 `HoverPad=true` 建筑生成的第一架 `PadAircraft`；该调用同样是生产查询。
- 原版调用把八方向值左移 13；Phobos 返回的已经是 16 位朝向，不能再左移。

## VERA20K 归属

- `src/rules/ruleset/general.rs` — 全局 `aircraft_docking_dir_default_to_pose_dir`，经 `phobos_read` 读取。
- `src/rules/art_data.rs`、`src/rules/object_type.rs`、`src/rules/object_type/reader.rs` — 可空的建筑 ART 覆盖。
- `src/rules/object_type/queries.rs` — `phobos_aircraft_docking_dir`（含 0 号位回落）与有效默认值查询。
- `src/rules/ruleset/assets.rs` — 把 ART 覆盖投影到建筑类型。
- `src/sim/aircraft/landing_base.rs` — `landing_direction` 的原版与 Phobos 分支，`phobos_dock_direction`——飞行更新、生产出口和 Grand Opening 共用的建筑侧查询，以及对应机型步骤的 `phobos_type_landing_dir`。
- `src/sim/production/production_queue.rs` — 有效默认值为 `false` 时，`0x443FC7` 的 Unlimbo 朝向依次取建筑当前朝向、飞机 `LandingDir`、原版 `PoseDir`；`0x44402E` 的生产朝向依次取显式覆盖、`LandingDir` 或 `PoseDir.Production`。
- `src/sim/building_art.rs` — HoverPad 的 Grand Opening 依次取显式建筑朝向、`PadAircraft` 机型的 `LandingDir`、`PoseDir.Production`；`false` 默认值属于非生产查询，不改变它。
- `src/sim/world/fly_process.rs` — 两个调用点直接使用返回的 16 位朝向。
- `src/rules/ruleset/config_hash.rs` — `phobos-landing-direction-v1` 覆盖解析后的 `LandingDir` 与按建筑停靠位方向；`phobos-aircraft-docking-default-v1` 覆盖全局 `false` 和不同于全局值的建筑 ART 覆盖。
- `src/rules/phobos_switch.rs` — 把全局键与 ART 覆盖列入 Phobos 输入。

回归测试：`phobos_reads_landing_and_docking_directions`、`nonpositive_docks_leave_no_docking_direction`、`aircraft_docking_dir_alone_is_slot_zero`、`building_slot_direction_overrides_the_aircraft_landing_dir`、`a_spawned_aircraft_lands_facing_as_its_spawner_does`、`a_returning_hornet_lands_facing_as_its_carrier_does_with_phobos`、`aircraft_landing_dir_is_a_256_way_heading`、`positive_landing_dir_applies_to_non_airport_bound_aircraft`、`negative_landing_dir_on_a_non_airport_bound_aircraft_keeps_current_heading`、`phobos_dock_default_is_pose_dir_as_a_256_way_byte`、`phobos_field_default_scales_pose_dir_by_32`、`stock_landing_direction_keeps_the_eight_way_pose_shift`、`phobos_reads_docking_default_to_pose_dir`、`docking_default_false_uses_the_building_facing_before_landing_dir`、`building_art_docking_default_can_override_the_global_value`、`explicit_docking_dir_wins_over_default_false`、`a_false_docking_default_uses_the_factory_facing_on_unlimbo_only`、`simulation_config_hash_covers_phobos_landing_and_docking_directions`、`an_airfield_puts_each_aircraft_it_builds_on_its_own_pad`、`a_hover_pad_grand_opening_spawns_its_pad_aircraft`。

## 兼容说明

- `AircraftDockingDir.DefaultToPoseDir` 仅在 Phobos 开启时读取。只写 ART 覆盖不会单独开启 Phobos；与其他 ART-only Phobos 键一样，mod 需要全局键或 `[General] Phobos=yes`。
- 生产出口与 Grand Opening 在 HELLO 建立联络之前执行，因此只看到 0 号位回落；飞机获得停靠位后才会应用每停靠位的 `AircraftDockingDirN`。
- 对有效停靠位但没有单独 `AircraftDockingDirN` 的情况，VERA 按需求回落到 0 号位；Phobos 源码在该情况下会继续走建筑/飞机默认值。此回落是有意的。
