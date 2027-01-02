---
layout: default
title: "可选的 Phobos 增援飞机生成设置"
lang: zh-CN
---

# 可选的 Phobos 增援飞机生成设置

本移植让 `AircraftType` 把侦察机、伞兵运输机或 Boris 空袭机生成在距目标固定距离的位置，使用指定高度，并面向目标；增援飞机还可以选择从哪一侧地图边缘进入、向哪一侧撤离。它在所有构建中都在，由下面的键开启；`[General] Phobos=` 与玩家的设置仍是总开关，因此没有这些键的游戏保持原版边缘生成与朝北朝向。

```ini
[General]
AircraftSpawnFromEdge=owner   ; owner|closest|random
AircraftRetreatToEdge=owner   ; owner|closest|random

[AircraftType]
SpawnFromEdge=                ; owner|closest|random，缺省取全局
RetreatToEdge=                ; owner|closest|random，缺省取全局
SpawnDistanceFromTarget=      ; 双精度，单位为格，负数反转方向
SpawnHeight=                  ; 整数 leptons，覆盖 FlightLevel
```

`owner` 使用所属方的 `Edge=`（没有则用路径点边缘），`closest` 取离目标最近的一侧，`random` 在四条边中随机。`closest` 会先把目标格按 `[-5, 5]` 的 X、Y 偏移散开，避免同一目标的几架飞机重叠；`random` 先抽边，再执行原版边缘扫描。两个全局键缺省都是 `owner`，按 `Valueable<EdgeType>` 读取：只接受 `owner|closest|random`，其他文本（包括 `none`、`<none>`、`<default>`）都保留上一层规则的值，不会清空。机型键可空，`none` 或 `<default>` 清除覆盖并回落到全局值。

`SpawnDistanceFromTarget` 从 `PickEdgeCell` 的结果穿过目标量取：正值落在目标与所选边缘之间，负值落到目标另一侧。没有该键时飞机仍在所选边缘格生成。`SpawnHeight` 在 Unlimbo 之后替换类型的 `FlightLevel`；没有该键时保留生效的飞行高度。两个键都是可空值，且只属于飞行器类型；单独一个键就会打开 Phobos。

Phobos 在 `AircraftExt::PlaceReinforcementAircraft`（`src/Ext/Aircraft/Body.cpp`）中实现：用 `GeneralUtils::CalculateCoordsFromDistance` 替换边缘坐标，把 Unlimbo 朝向设为目标方向，调用 `SetHeight`，再把 `PrimaryFacing` 朝向目标；`AircraftExt::PickEdgeCellForPlane` 在放置前应用边缘模式。它的 House 钩子从侦察机（`0x65EB8D`）、空袭（`0x65E997`）和伞兵（`0x65E73A`）放置路径调用它，`0x65EB17`、`0x65E881`、`0x65E6DB` 选择边缘；Mission_Retreat 的 `0x415A7A` 使用 `RetreatToEdge`。`src/Misc/Hooks.Ares.cpp` 中的 Ares 伞兵钩子共用同一个辅助函数。

## VERA20K 的归属

- `rules/object_type.rs` — 两个可空枚举字段，仅对 `AircraftTypes` 读取。
- `rules/object_type/reader.rs` — 距离用 `read_phobos_nullable_leptons`，高度用 `read_phobos_nullable_int`，两个边缘用 `read_phobos_nullable_with` 和 `AircraftEdgeMode::parse`。
- `rules/ruleset/general.rs` — `AircraftSpawnFromEdge` 与 `AircraftRetreatToEdge`，缺省 `Owner`。
- `rules/ruleset/lookup.rs` — `aircraft_edge_mode` 合并机型覆盖与全局值。
- `sim/world/edge_cell.rs` — `find_aircraft_edge_cell`：`Owner` 是原版扫描；`Closest` 先散开参考格再按最近一侧选边；`Random` 先抽边索引。
- `sim/aircraft/reinforcement_spawn.rs` — `phobos_reinforcement_spawn`：解析目标，经零售正弦/余弦表计算距离坐标，并返回 Unlimbo 朝向与 Unlimbo 后的期望朝向。
- `sim/aircraft/retreat_mission.rs` — Mission_Retreat 用 `RetreatToEdge`，参考格是飞机当前所在格。
- `sim/superweapon/paradrop.rs` 与 `sim/world/airstrike_aircraft.rs` — 侦察机、伞兵和空袭共用的生成调用方。
- `rules/ruleset/config_hash.rs` — Phobos 对局中由 `phobos-reinforcement-aircraft-edge-v1` 哈希新边缘键；原有的 `phobos-reinforcement-aircraft-spawn-v1` 保持旧形状。

## 兼容说明

- 距离使用零售正弦/余弦表与 x87 截断，而不是 Phobos 的 C++ `Math::cos`/`Math::sin`；两种舍入路径不一致时，坐标可能相差一个 lepton。
- 高度与目标朝向在 Unlimbo 成功之后应用。被拒绝的 Ares 飞机仍留在 limbo，与原版路径一致。
- `RetreatToEdge` 只接管 Mission_Retreat 的边缘选择。侦察机自身的 Overfly 仍按原版飞向所属方路径点边缘的对面一侧，因为 Phobos 也没有挂钩该路径。
- 无目标（参考格为空）的 `closest` 回落到 `owner`，且不消耗散开抽取。
