---
layout: default
title: "Phobos 载具摧毁动画选择"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 载具摧毁动画选择

被摧毁载具的 `DestroyAnim=` 列表可以按朝向而不是随机抽取来挑选；动画还会保存
所属方、把死亡载具记为 invoker，并保存供 `CreateUnit` 继承的车体/炮塔朝向。

```ini
[General]
DestroyAnim.Random=        ; 布尔，默认 yes

[SOMEVEHICLE]
DestroyAnim=               ; 动画列表
DestroyAnim.Random=        ; 布尔，默认继承 [General] DestroyAnim.Random
```

这些键只在 Phobos 开启时生效；按键本身会为该局开启 Phobos，
`[General] Phobos=no` 则保留原版路径。

## 取值语义

`DestroyAnim.Random=yes`：列表长度大于 1 时抽一次
`ScenarioClass::Random.RandomRanged(0, count - 1)`；只有一项时不抽。原版则始终
取 `Random__Next() % count`，只有一项时也会抽，因此这是本开关唯一改变随机流
的地方。

`DestroyAnim.Random=no` 按主体朝向（`PrimaryFacing.Current().GetDir()`，即车体
`DirType` 字节）选择：

- 少于 8 项：恒取第 0 项，与朝向无关；
- 8 项及以上且为奇数：取最后一项；
- 8 项及以上且为偶数：`floor((facing / 256.0) * (count - 1))`，即把列表铺满
  256 个方向；最后一项永远不会被选中，朝向 255 最多取到索引 `count - 2`。

实现来源为 Phobos develop 的 `src/Ext/AnimType/Body.cpp` 中
`AnimTypeExt::ProcessDestroyAnims`（第 8-73 行），从
`UnitClass_TakeDamage_Destroy @ 0x00737F6D` 与
`UnitClass_Destroy_DestroyAnim @ 0x00738807` 进入。后者跳过原版
`0x0073881D` 的 `Next() % count` 选择，钩子在构造共用的指针工作后回到
`0x0073887E`。

## 所属方、invoker 与 CreateUnit 事实

`SetAnimOwnerHouseKind(pAnim, killer, victimOwner, true)` 让普通 `DestroyAnim`
归被毁方所有。若动画类型带 `CreateUnit=`，则改按其 `CreateUnit.Owner` 选择器
（默认 `Victim`）；本移植还会把 `CreateUnit.RemapAnim` 应用到选中的所属方，
但已被击败的方除外。不带 `CreateUnit=` 的 `MakeInfantry=` 动画改按
`MakeInfantryOwner`（默认 `Victim`）取所属方并可重映射；两者同时存在时
`CreateUnit.Owner` 优先。动画的 invoker 是被毁载具，invoker 所属方为被毁方。
`FromDeathUnit` 始终会保存。带 `CreateUnit=` 的动画只有
`CreateUnit.InheritFacings=yes` 才保存 `DeathUnitFacing`；只有
`CreateUnit.InheritTurretFacings=yes` 且载具有炮塔时，才保存
`DeathUnitHasTurret` 与 16 位的 `DeathUnitTurretFacing`。

VERA20K 尚未实现 `CreateUnit=` 的单位生成；这些事实先保存在动画上，等生成链
落地后直接消费。`CreateUnit.Owner` 与 `MakeInfantryOwner` 的 `Killer`/`Invoker`
选择器目前回退到被毁方，因为共用的载具死亡生产函数不携带击杀方。

## VERA20K 的归属

- `rules/phobos_globals.rs` — `[General] DestroyAnim.Random`，默认 yes。
- `rules/object_type.rs` 与 `rules/native_processing/` — 每个类型的可空读取及
  其 processed 副本。
- `sim/combat/destruction_effects.rs` — Unit `Death_Explosion` 的选择、所属方与
  invoker 写入。
- `sim/anim_class/object.rs` 与 `sim/anim_class/lifecycle.rs` — 死亡载具事实的
  保存、序列化与状态哈希。

## 残留

- 只有 Unit 死亡生产函数使用这套选择；飞行器没有 `DestroyAnim`，建筑继续走
  自己的 `DestructionEffects` 路径和调色板分配。
- 每个科技类型都会读取该键（与 Phobos 一致），但 Unit 死亡分支之外没有读者。
- 伤害钩子 `0x00737F6D` 在 `Destroy()` 之前运行，所以同时带 `Explosion=` 的
  类型在 Phobos 中先抽 `DestroyAnim`、后抽爆炸。VERA 的统一 Unit 死亡生产函数
  先抽 `Explosion=`；两者都带且 `DestroyAnim` 为多项随机时，可能选到不同动画，
  随机流顺序也不同。
- `CreateUnit.Owner`/`MakeInfantryOwner` 的 `Killer`/`Invoker` 选择器与
  `CreateUnit` 生成本身是独立工作；除此之外，保存的朝向与炮塔事实已经完整。
- Phobos 关闭时，现有 `DestroyAnim` 列表解析与原版随机流保持不变。
