---
layout: default
title: "可选 Phobos 按目标条件强制武器"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选 Phobos 按目标条件强制武器

这个 Phobos 功能在目标满足状态、类别或射程条件时覆盖常规武器选择。所有键都是
可选的；类型没有写任何 `ForceWeapon.*` 或 `ForceAAWeapon.*` 键时保持原选择，
且只有 Phobos 开启时整个功能才生效。

```ini
[TechnoType]
ForceWeapon.Naval.Decloaked=1        ; 未隐形的 Cloakable+Naval 目标
ForceWeapon.Cloaked=2                ; 隐形目标
ForceWeapon.Disguised=3              ; 伪装目标
ForceWeapon.UnderEMP=0               ; 被 EMP 的目标
ForceWeapon.InRange=3,2,-1           ; 地面列表，按顺序取首个满足项
ForceWeapon.InRange.Overrides=0,0,2  ; 逐项射程（格），<=0 使用武器自身 Range
ForceWeapon.InRange.ApplyRangeModifiers=yes ; 可空布尔，未设置回退 [General]
ForceWeapon.InRange.TechnoOnly=no    ; 可空布尔，默认 true（仅科技类型目标）
ForceAAWeapon.InRange=1              ; 目标高空飞行时使用的对空列表
ForceAAWeapon.InRange.Overrides=0
ForceAAWeapon.InRange.ApplyRangeModifiers=yes
ForceWeapon.Buildings=1              ; 建筑目标；Defenses 已设置时优先
ForceWeapon.Defenses=2               ; BuildCat=Combat 建筑（>=0 时生效）
ForceWeapon.Infantry=3
ForceWeapon.Naval.Units=1            ; Naval=yes 载具，优先于 Units
ForceWeapon.Units=2
ForceWeapon.Aircraft=3
ForceAAWeapon.Infantry=0             ; 空中步兵，优先于 Infantry
ForceAAWeapon.Units=1                ; 空中载具，优先于 Units
ForceAAWeapon.Aircraft=2             ; 空中战机，优先于 Aircraft
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `ForceWeapon.Naval.Decloaked` | `-1` | 对 `Cloakable=yes Naval=yes` 且隐形状态 0（未隐形）的目标强制使用的武器槽 |
| `ForceWeapon.Cloaked` | `-1` | 对隐形状态 2（Cloaked）的目标强制使用的武器槽 |
| `ForceWeapon.Disguised` | `-1` | 对伪装目标强制使用的武器槽 |
| `ForceWeapon.UnderEMP` | `-1` | 对被 EMP 目标强制使用的武器槽 |
| `ForceWeapon.InRange` | 空 | 地面射程武器槽列表；`-1` 是闸门项 |
| `ForceWeapon.InRange.Overrides` | 空 | 逐项射程（格）；仅 `>0` 覆盖武器自身射程 |
| `ForceWeapon.InRange.ApplyRangeModifiers` | 未设置 | 可空布尔；未设置时用 `[General]` 默认 `false` |
| `ForceWeapon.InRange.TechnoOnly` | 未设置（true） | 是否把非科技类型目标排除在射程列表之外；未设置用 `[General]` 默认 `true` |
| `ForceAAWeapon.InRange` | 空 | 非空且目标高空飞行时使用的对空列表 |
| `ForceAAWeapon.InRange.Overrides` | 空 | 对空列表的逐项射程覆盖（格） |
| `ForceAAWeapon.InRange.ApplyRangeModifiers` | 未设置 | 可空布尔；未设置时用 `[General]` 默认 `false` |
| `ForceWeapon.Buildings` | `-1` | 建筑目标武器槽；`Defenses` 未设置（`-1`）时也作用于 `BuildCat=Combat` 建筑 |
| `ForceWeapon.Defenses` | `-1` | `BuildCat=Combat` 建筑在 `>=0` 时使用的武器槽，优先于 Buildings |
| `ForceWeapon.Infantry` | `-1` | 步兵目标 |
| `ForceWeapon.Naval.Units` | `-1` | `Naval=yes` 载具目标，优先于 Units |
| `ForceWeapon.Units` | `-1` | 载具目标 |
| `ForceWeapon.Aircraft` | `-1` | 战机目标 |
| `ForceAAWeapon.Infantry` | `-1` | 空中步兵，优先于 Infantry |
| `ForceAAWeapon.Units` | `-1` | 空中载具，优先于 Units |
| `ForceAAWeapon.Aircraft` | `-1` | 空中战机，优先于 Aircraft |

`[General]` 回退键默认值：`ForceWeapon.InRange.TechnoOnly=true`、
`ForceWeapon.InRange.ApplyRangeModifiers=false`、
`ForceAAWeapon.InRange.ApplyRangeModifiers=false`。

选择时先按顺序检查目标状态：未隐形的 `Cloakable` 海军目标、Cloaked 目标、
Disguised 目标、UnderEMP 目标。任一状态键命中就立即返回该槽位。否则，当至少
一个射程列表非空且目标是科技类型（或 `TechnoOnly=no`）时进入射程列表：若
`ForceAAWeapon.InRange` 非空且目标高空飞行，使用对空列表；否则使用地面列表，
包括对空列表为空时的空中目标。列表从上到下逐项判断。`Overrides` 只在正值时
替换武器自身 `Range`，否则使用武器自身射程；`ApplyRangeModifiers` 开启时再
通过普通 AE/运输射程归属叠加修正。命中的正槽位直接返回。命中的负槽位会中止
扫描并回到常规选择，因此负项可作“默认武器已在射程内，不强制”的闸门。最后
若状态和射程均未命中，再应用类别键：Defenses 仅在已设置（`>=0`）时优先，
Combat 建筑在 `Defenses=-1` 时回退到 Buildings；AA.Infantry 优先于 Infantry，
AA.Units 优先于 Naval.Units 优先于 Units，AA.Aircraft 优先于 Aircraft。返回
`-1` 时由常规选择（MultiWeapon、盖特或主副武器阶梯）继续接管。

## VERA20K 的归属位置

- `rules/phobos_force_weapon.rs`：`ForceWeaponSettings`、按 Phobos 顺序读取
  全部键（`Body.cpp:921-958`）以及 `hash_rules`。
- `rules/object_type.rs` 和 `rules/object_type/reader.rs`：类型上的
  `force_weapon` 字段，用 `phobos_read` 读取。
- `rules/phobos_globals.rs`：三个 `[General]` 可空默认值，来自
  `RulesExt::LoadFromINIFile`（`Body.cpp:233-235`）。
- `rules/ruleset/config_hash.rs`：`phobos-force-weapon-v1` 仅在某类型启用该
  功能或某个全局值偏离默认时写入规则摘要。
- `sim/combat/combat_weapon.rs`：`ForceWeaponQuery`、`force_weapon_query`
  和 `select_force_weapon`，对应 `SelectForceWeapon`（`Body.cpp:66-156`）与
  `ApplyForceWeaponInRange`（`WeaponHelpers.cpp:302-360`）。射程内的距离使用
  `ObjectClass::Distance_To @ 0x005F6440` 的平面坐标与建筑目标地基扣减，由
  `planar_target_coords` / `distance_foundation` 提供并与
  `sim/combat/attack_target.rs` 共用。钩子 `0x6F3428` 位于原生 C..G / Ares
  NoAmmo 分支之后、MultiWeapon / 盖特选择之前。
- `sim/combat/combat_targeting.rs`、`greatest_threat.rs` 等有真实目标的调用
  方传入攻击者/目标距离查询；无目标的调用方传 `None`。
- `sim/terrain_object.rs`：`TerrainObjectIds::terrain_object_world_coord`
  为地形对象目标提供射程判定所需坐标。

## 残留

- Phobos develop 当前的 `ApplyForceWeaponInRange` 只在
  `if (range > 0 || applyRangeModifiers)` 内读取武器自身 `Range`，导致未设
  Override 且 `ApplyRangeModifiers=false` 的列表项实际不生效。VERA 按文档化
  的键语义（也是本功能规格）实现：Override `>0` 优先，否则使用武器自身
  Range，仅在 `ApplyRangeModifiers` 开启时叠加射程修正。
- `UnderEMP` 使用 VERA 默认的 `UnitDeathCounter`，因此仅处于死亡计数过程而
  没有正 EMP 剩余值的 Unit 不会被此键视为 UnderEMP。
- 合成的 `TargetFacts::Terrain` 调用方（`movement/path_batch.rs` 与
  `world/object_entry.rs`）没有目标实体 id 或距离，传入 `None`；这些合成
  地形检查不启用状态、类别和射程强制，包括 `TechnoOnly=no` 的射程检查。
- 武器槽位不存在时跳过该项，而不是像 Phobos 那样解引用空的 `WeaponType`；
  恶意或错误 mod 数据不会崩溃，选择会继续执行（没有其他覆盖命中时回退到
  常规选择）。