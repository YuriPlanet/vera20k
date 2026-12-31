---
layout: default
title: "Phobos 子机断电与导弹落点"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 子机断电与导弹落点

这两个语句控制子机发射者断电时的行为，以及发射后的子机导弹瞄准哪里：

```ini
[CombatDamage]
MissileSpawnAttackCell=yes         ; 默认 yes；no 恢复瞄准目标对象

[BuildingTypes]
0=PAD
[PAD]
Powered=yes
Powered.KillSpawns=yes             ; 默认 no
Spawns=HORNET
SpawnsNumber=4
```

`Powered.KillSpawns=yes` 作用于带子机管理器的 `Powered=yes` 建筑。建筑断电时，
它会清空管理器当前与排队目标并把管理器恢复为空闲，然后用 C4 弹头的自伤
（忽略防御、不允许乘客逃生）击毁仍处于 `Attacking` 或 `ComingHome` 的飞机子机。
已经在飞行中的导弹由同一次管理器重置释放，对应原版 `ClearAllTargets`
（`0x006B7BB0`），不会收到这次 C4 自伤。建筑有电、类型没写该键，或游戏没开
Phobos 时，保持原版行为。

`MissileSpawnAttackCell=yes` 让发射后的子机导弹瞄准目标中心所在的格子，而不是
目标对象本身，落点因此跟着目标所在格子走。建筑目标仍然直接以对象为目标，以
保留建筑的多格判定。设为 `no` 恢复原版的对象瞄准，这会改变导弹落点，也就是
改变实际伤害范围。

与这些键无关：开启 Phobos 时，飞机巡航进入有桥的目的格会保持正确高度。原版
在那里会让飞机高出一个桥高，因此停在桥上的航母永远收不回子机（钩子
`0x4CF3F9`，`src/sim/world/fly_process.rs`）。

启用 Phobos 时，先起飞的飞机在母舰北侧一格（起飞时的目的地）等待同队其余飞机；
原版会让它改到母舰南侧一格（挂点 `0x6B769F`）。

## 来源

Phobos `BuildingExt::ApplyPoweredKillSpawns`（钩子 `0x0043FBEF`，在
`BuildingClass::Update` 中调用）与
`SpawnManagerClass_AI_SetDestinationForMissiles`（钩子 `0x006B75AC`，返回
`0x006B75BC`）。管理器重置使用原版 `SpawnManagerClass::ClearAllTargets`
（`0x006B7BB0`）。

## VERA20K 的归属

规则读取在 `src/rules/object_type/reader.rs` 与
`src/rules/combat_damage.rs`，分别落到 `ObjectType` 和
`CombatDamageDefaults`。断电动作与导弹落点改写位于
`src/sim/spawn_manager.rs`，建筑更新调用位于 `src/sim/world/techno_ai.rs`。
