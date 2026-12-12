---
layout: default
title: "可选的 Phobos 增援飞机生成设置"
lang: zh-CN
---

# 可选的 Phobos 增援飞机生成设置

本移植让 `AircraftType` 把侦察机、伞兵运输机或 Boris 空袭机生成在距目标固定距离的位置，使用指定高度，并面向目标。它在所有构建中都在，由下面的键开启；`[General] Phobos=` 与玩家的设置仍是总开关，因此没有这些键的游戏保持原版边缘生成与朝北朝向。

```ini
[AircraftType]
SpawnDistanceFromTarget=   ; 双精度，单位为格，负数反转方向
SpawnHeight=               ; 整数 leptons，覆盖 FlightLevel
```

`SpawnDistanceFromTarget` 从 `PickEdgeCell` 的结果穿过目标量取：正值落在目标与所选边缘之间，负值落到目标另一侧。没有该键时飞机仍在所选边缘格生成。`SpawnHeight` 在 Unlimbo 之后替换类型的 `FlightLevel`；没有该键时保留生效的飞行高度。两个键都是可空值，且只属于飞行器类型；单独一个键就会打开 Phobos。

Phobos 在 `AircraftExt::PlaceReinforcementAircraft`（`src/Ext/Aircraft/Body.cpp`）中实现：用 `GeneralUtils::CalculateCoordsFromDistance` 替换边缘坐标，把 Unlimbo 朝向设为目标方向，调用 `SetHeight`，再把 `PrimaryFacing` 朝向目标。它的 House 钩子从侦察机（`0x65EB8D`）、空袭（`0x65E997`）和伞兵（`0x65E73A`）放置路径调用它；`src/Misc/Hooks.Ares.cpp` 中的 Ares 伞兵钩子共用同一个辅助函数。

## VERA20K 的归属

- `rules/object_type.rs` — 两个可空字段，仅对 `AircraftTypes` 读取。
- `rules/object_type/reader.rs` — 距离用 `read_phobos_nullable_leptons`，高度用 `read_phobos_nullable_int`。
- `sim/aircraft/reinforcement_spawn.rs` — `phobos_reinforcement_spawn`：解析目标，经零售正弦/余弦表计算距离坐标，并返回 Unlimbo 朝向与 Unlimbo 后的期望朝向。
- `sim/superweapon/paradrop.rs` 与 `sim/world/airstrike_aircraft.rs` — 侦察机、伞兵和空袭共用的调用方。
- `rules/ruleset/config_hash.rs` — Phobos 对局中由 `phobos-reinforcement-aircraft-spawn-v1` 哈希已写入的取值。

## 残留

- 距离使用零售正弦/余弦表与 x87 截断，而不是 Phobos 的 C++ `Math::cos`/`Math::sin`；两种舍入路径不一致时，坐标可能相差一个 lepton。
- 高度与目标朝向在 Unlimbo 成功之后应用。被拒绝的 Ares 飞机仍留在 limbo，与原版路径一致。
- 两个键都不改变所选边缘本身；既有的边缘抽取，以及无目标飞机上 Ares 的背向边缘朝向，都保持不变。
