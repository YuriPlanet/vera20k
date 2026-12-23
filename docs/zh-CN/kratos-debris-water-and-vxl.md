---
layout: default
title: "碎片落水、动画伤害与 VXL 碎片"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 碎片落水、动画伤害与 VXL 碎片

Kratos 改变了弹跳动画落到水面时的行为，并用 `Explosion_Damage` 接管落地动画的伤害；它也改变了 VXL 碎片的产生方式。`[CombatDamage]` 的 `AllowDamageIfDebrisHitWater=`、`AllowAnimDamageTakeOverByKratos=`，`[AudioVisual]` 的 `AllowMakeVoxelDebrisByKratos=`，以及 ART 中的 `WakeAnimOnWater=`、`ExpireAnimOnWater=`、`Weapon.AllowDamage=`、`Warhead.PlayAnim=` 都能在 Auto 下启用 Kratos；`Weapon=` 和 `Damage.Delay=` 与 Ares 共用键名，单独出现不会选中 Kratos。

```ini
[CombatDamage]
AllowDamageIfDebrisHitWater=yes
AllowAnimDamageTakeOverByKratos=yes

[AudioVisual]
AllowMakeVoxelDebrisByKratos=yes

[MET]
WakeAnimOnWater=WAKE
ExpireAnimOnWater=SPLASH
Weapon=MYWEAPON
Weapon.AllowDamage=no
Warhead.PlayAnim=no
```

`AllowDamageIfDebrisHitWater=`（默认 yes）允许落水的动画按 `Explosion_Damage` 的规则造成伤害（默认用动画自身的 `Damage=` 和 `Warhead=`，也可以走下面的 `Weapon=` 路径），伤害来源为落地动画所属阵营，且不带弹头闪光。设为 `no` 时，Kratos 的落水分支仍会选择下方的水面与溅落动画，但不会调用伤害接管。`AllowAnimDamageTakeOverByKratos=`（默认 yes）控制 `Explosion_Damage` 接管：水面分支（`0x423CD5`）只有在它和 `AllowDamageIfDebrisHitWater=` 同时开启时才接管伤害；干燥地面分支（`0x423E7B`）只检查它，开启时接管，关闭时回到原版落地伤害逻辑。关闭任一开关都不影响水面 wake/splash 的生成。开启 Phobos 时，Phobos 的落水钩子先执行（`0x423CC7` 会跳过 Kratos 的 `0x423CD5`），因此这两个 Kratos 落水设置不生效。上游此时由 Phobos 的 `AnimType` 落水键（`ExplodeOnWater=`、`WakeAnim=`、`SplashAnims=`、`SplashAnims.PickRandom=`）接管，但 VERA 目前只移植了 `VoxelAnimType` 上的同名键，尚未移植 Phobos 的 `AnimType`/`AnimClass` 落水路径，所以在 VERA 中同时开启 Phobos 会退回原版落水表现；这是已知残差。

`WakeAnimOnWater=` 和 `ExpireAnimOnWater=` 写在 `[AnimType]` 的 ART 段中。`none` 或空值恢复原版回退（`[General] Wake=` 与 `[CombatDamage] SplashList=` 的对应项），未知动画名不播放动画，也不回退。Kratos 即使对 `IsMeteor=yes` 也会播放水面动画，两个生成的动画都继承落地动画的所属阵营，溅落动画抬高 3 lepton。这两个键仅凭 ART 也能在 Auto 下启用 Kratos。

Kratos 在 `0x469C46`（Phobos 关闭时）为弹头 `AnimList=`/`SplashList=` 选中的动画设置归属：`Owner=` 取弹丸保留的发射阵营；发射单位在引爆时仍存活时，还把该单位记为动画的 `pCreater`。后续落地 `Explosion_Damage` 会把这个仍存活的 `pCreater` 作为攻击者对象传给范围伤害或 `Weapon=` 弹丸（`pCreater` 已死亡时按 Kratos 的 `IsDead` 规则丢弃）；开火者已死亡但弹丸保留了发射阵营时，动画仍保留所属阵营。

`Explosion_Damage` 主要使用 ART 的 `Damage=`、`Warhead=`，并支持 Kratos 的 `Weapon=`、`Weapon.AllowDamage=` 与 `Warhead.PlayAnim=`：

- `Weapon=` 通过 `WeaponTypeClass::Find` 按名称查找**已注册**的武器，不会新建武器类型；找不到武器、缺少 `Warhead=` 或缺少 `Projectile=` 时会记录警告并直接返回，不回退到动画自身的 `Warhead=` 分支。
- 默认伤害来自动画的 `Damage=`；`Weapon.AllowDamage=yes` 时改用武器的 `Damage=`。初始伤害为 0 且没有启用 `Weapon.AllowDamage=` 时直接返回。武器路径以落地动画的所属阵营为来源，并以仍存活的 `pCreater` 作为攻击者对象，触发一次弹头引爆（`Bright` 取落地闪光与武器 `Bright` 的或），不执行动画自身的范围伤害分支。
- 没有 `Weapon=` 时，按动画的 `Warhead=` 和伤害执行范围伤害，来源为落地动画所属阵营、仍存活的 `pCreater` 为攻击者对象；水面落地的弹头闪光关闭，干燥地面开启。`Warhead.PlayAnim=yes` 时再按 `SelectDamageAnimation` 选择并生成弹头动画，该动画不带所属阵营。

`AllowMakeVoxelDebrisByKratos=`（默认 yes）让 Kratos 的 `PlayExpandDebirs` 接管单位死亡（`0x702299` 钩子）和弹头爆炸（`0x469D5C` 钩子，仅弹头有 `DebrisTypes=` 时）的 VXL 碎片。碎片总数为两端包含的 `RandomRanged(MinDebris, MaxDebris)`；负的最小值按 0 处理，最大值小于最小值时提升到最小值。`DebrisTypes[i]` 与 `DebrisMaximums[i]` 按较短列表配对：

- 最大值之和不超过总数时，先按每个类型的原始最大值（负值按 0 个生成）生成所有有类型的碎片，余量为 `总数 - 原始最大值之和`，从 `[General] MetallicDebris=` 中均匀抽取，生成金属动画并归属死亡或开火阵营；因此负上限会增大金属余量；
- 最大值之和大于总数时，每次按 `DebrisMaximums[i]` 作为权重（非正值按权重 1）抽取类型；某个索引第一次被抽中时无条件生成一个该类型碎片，即使其上限为 0 或负数；之后最多生成到该类型的原始上限，达到上限后的抽取重试同一轮。

单位钩子会带着同一份总数回到原版的 SHP 碎片分支，因此带 `DebrisAnims=` 的类型仍会播放这些动画。弹头路径仅在 Phobos 关闭且 `DebrisTypes=` 非空时接管，否则走 Phobos 或原版分支。开启 Phobos 时，其 `0x469D1A` 弹头钩子会跳过包含 Kratos `0x469D5C` 钩子的原版代码块；单位死亡仍由 Kratos 在共享的 `0x702299` 钩子处接管（位于 Phobos 的运输载具跳过之后）。源码：
[AnimExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/AnimExtHook.cpp)、
[AnimStatus.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimStatus.cpp)、
[AnimDamageData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/AnimType/AnimDamageData.h)、
[ExpandAnimsManager.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Common/ExpandAnimsManager.cpp)、
[TechnoExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/TechnoExtHook.cpp) 与
[BulletExtHook.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/BulletExtHook.cpp)。

未移植项：Kratos 的 SHP 碎片归属钩子（`0x7024B0`、`0x70256C`、`0x469EB4`）尚未接入，因此原版 SHP 碎片不带所属阵营。已接入的动画归属钩子包括 `0x423991`（BounceAnim）、`0x423E75`（ExpireAnim）、`0x423F8C`（Spawns）、`0x4242E1`（TrailerAnim）与 `0x469C46`（弹头动画的 Owner 与 `pCreater`）。若某个畸形列表的正上限之和不足以凑满总数，重试会在有限次数后停止，而不会无限循环；负上限造成的金属余量溢出也有有限上限。
