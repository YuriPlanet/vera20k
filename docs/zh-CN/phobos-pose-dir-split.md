---
layout: default
title: "飞机出厂与野外降落朝向"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 飞机出厂与野外降落朝向

所有构建都包含此 Phobos 功能，并通过 Phobos 开关启用：飞机出厂时的默认朝向与野外降落时的默认朝向可以分别设置。原版对两者都读取同一个 `[AudioVisual] PoseDir`，但出厂按 256 等分圆处理，野外降落按 8 等分圆处理。

```ini
[AudioVisual]                         ; rulesmd.ini
PoseDir.Production=                   ; 整数，256 等分圆，默认取 PoseDir
PoseDir.Field=                        ; 整数，256 等分圆，默认取 32 * PoseDir
```

两者都是 Phobos 的 `Nullable` 整数，在 stock `PoseDir` 之后读取：空值、`none` 或无效值继承上面的默认值；设置了的值按 Phobos 的 `static_cast<DirType>` 截断为一个字节。只要出现任一键，本局就会打开 Phobos 开关（`rules::phobos_switch`）；`[General] Phobos=no` 会让两个朝向都保持原版，即使段里写着这些键。

`PoseDir.Production` 写入飞机的 `SecondaryFacing`，也就是 Fly 移动方式绘制和转向所用的朝向。飞机的 `PrimaryFacing` 默认保留 Unlimbo 朝向；只有该飞机实际启用了 `ExtendedAircraftMissions` 时，Phobos 才会把 `PoseDir.Production` 也写入这里。Phobos 的出厂出口会两次调用 `GetLandingDir`：第一次（`0x443FC7`，`isProduction=false`）决定 Unlimbo，因此显式 `AircraftDockingDir*` 优先；否则有效 `AircraftDockingDir.DefaultToPoseDir=false` 使用建筑当前的 `PrimaryFacing`；再否则落到原版 `PoseDir`。第二次（`0x44402E`，`isProduction=true`）决定生产朝向：显式停靠朝向优先，否则使用 `PoseDir.Production`。原版会把同一个 `PoseDir` 写入两个朝向。

`HoverPad=true` 且 `[General] SeparateAircraft=false` 的建筑，也会在 Grand Opening 时于停机位生成第一架 `[General] PadAircraft`，用显式 `AircraftDockingDir*` 或 `PoseDir.Production` 设定朝向、排入 Guard，并回应 HELLO 与 TETHER。原生代码检查的是捕获参数而不是 ScenarioInit，因此地图上预先放置的 HoverPad 建筑也会生成一架。

`PoseDir.Field` 在没有无线电接触或其它降落覆盖时提供野外降落的回退。它的默认值 `32 * PoseDir` 正好等价于原版的 8 等分读取：`PoseDir * 32` 的低字节左移 8 位，与对任意 `PoseDir` 执行原版 `Landing_Direction() << 13` 得到的 16 位朝向相同。原版 `PoseDir=2` 因此仍指向正东（`0x4000`）。

## 原生位置

- `RulesExt` 以 `Nullable<int>` 保存 `PoseDir_Production` 与 `PoseDir_Field`（`src/Ext/Rules/Body.h:545-546`），在 stock `PoseDir` 之后从 `[AudioVisual]` 读取两者（`src/Ext/Rules/Body.cpp:646-647`），并与其他全局规则一起 Process（`1176-1177`）。
- `AircraftExt::GetLandingDir`（`src/Ext/Aircraft/Body.cpp:128-193`）返回 `DirType`：没有飞机时返回 stock `PoseDir`；是 spawnee 时返回 SpawnOwner 的 `GetDir()`；有停机位时返回 `AircraftDockingDirs` 条目，或在 `AircraftDockingDir.DefaultToPoseDir` 关闭时返回建筑的 `GetDir()`；其次返回类型的 `LandingDir`；`isProduction` 为真时返回 `PoseDir_Production.Get(poseDir)`；仍有停机位或链接时返回 stock `PoseDir`；否则返回 `PoseDir_Field.Get(poseDir * 32)`，每一项都以 `& 0xFF` 截断。
- `BuildingClass::ExitObject` 调用 `AircraftClass::PoseDir`（`0x00417FD0`，即 stock `PoseDir`）取得 Unlimbo 朝向。Phobos 的 `BuildingClass_ExitObject_PoseDir1`（`0x443FC7`）把该调用换成 `GetLandingDir(pAircraft, pThis)`；第二个 hook `BuildingClass_ExitObject_PoseDir2`（`0x44402E`）以 `isProduction=true` 调用它，对 `ExtendedAircraftMissions` 才写入 `PrimaryFacing`，但总会写入 `SecondaryFacing`。
- `FlyLocomotionClass::FlightUpdate` 在 `0x4CF31C` 用 `Landing_Direction() << 13` 计算降落朝向；Phobos 的 `FlyLocomotionClass_FlightUpdate_LandingDir` 换成 `DirStruct(GetLandingDir(pAircraft)).Raw`，并从 `0x4CF351` 继续。`DirType` 转 `DirStruct` 就是把该字节左移 8 位。
- `FlyLocomotionClass_FlightUpdate_SetPrimaryFacing`（`0x4CF190`，后向进场）与 `FlyLocomotionClass_FlightUpdate_SetFlightLevel`（`0x4CF3D0`，提前下降）也向 `GetLandingDir` 询问同一朝向。
- `BuildingClass_GrandOpening` 在 `0x446F67` 询问它，`0x446F57` 先把建筑设为上下文，用于 `HoverPad=true` 建筑在 `[General] SeparateAircraft=false` 时生成的飞机。

来源：`src/Ext/Rules/Body.h`、`src/Ext/Rules/Body.cpp`、`src/Ext/Aircraft/Body.cpp` 与 `src/Ext/Aircraft/Hooks.cpp`。

## VERA20K 的归属

- `rules/ruleset/general.rs`：两个可空覆盖，经 `phobos_switch::phobos_read` 读取。
- `rules/ruleset/lookup.rs`：`pose_dir_production` 与 `pose_dir_field` 应用回退并截断为一个字节；`[General] Phobos=no` 时返回原版的字节。
- `sim/production/production_queue.rs`：`exit_aircraft` 的 Unlimbo 朝向按显式停靠覆盖、有效 `AircraftDockingDir.DefaultToPoseDir=false` 时的建筑当前朝向、否则原版 `PoseDir` 依次选择；生产朝向取显式覆盖或 `pose_dir_production`。随后把 `barrel_facing`（SecondaryFacing，Fly 绘制所用）对齐到生产朝向；启用 `ExtendedAircraftMissions` 时也把 `body_facing` 对齐过去。
- `sim/building_art.rs`：`grand_opening` 的 HoverPad 块在停机位构造第一架 `[General] PadAircraft`，用显式 `AircraftDockingDir*` 或 `pose_dir_production` 设定朝向、排入 Guard，并发送 HELLO/TETHER。该生产查询不读取有效 `DefaultToPoseDir=false`。
- `sim/aircraft/landing_base.rs`：`landing_direction` 的野外回退返回 `rules.pose_dir_field() << 8`；stock 路径保留接触或乘客的 8 等分取整，接触、链接与 `LandingDir` 的覆盖由自定义降落朝向功能负责。
- `sim/world/fly_process.rs`：Secondary 降落朝向与降落对齐把 stock `PoseDir` 连同 rules、interner 传给 `landing_direction`，野外回退在函数内部读取 `pose_dir_field`。
- `rules/ruleset/config_hash.rs`：Phobos 开启时，任一覆盖都会进入多人规则摘要。

## 残留

VERA20K 仍未覆盖 spawnee 的 `SpawnOwner` 朝向。`LandingDir`、`AircraftDockingDir*` 以及接触、停机位分支由飞行更新中的自定义降落朝向功能负责；本功能补上它们的 `PoseDir.Field` 回退。

出厂出口与 GrandOpening 不读取飞机的 `LandingDir`：显式停靠朝向与 `PoseDir.Production` 已覆盖，但类型若应让 `LandingDir` 先于生产默认值生效，仍会使用姿态默认值。`AircraftDockingDir.DefaultToPoseDir=false` 已覆盖第一次出厂查询（`0x443FC7`，非生产），用于 Unlimbo；GrandOpening 属于生产查询，因此该 `false` 默认值不会改变它。
