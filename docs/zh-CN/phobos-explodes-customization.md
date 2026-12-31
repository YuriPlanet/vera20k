---
layout: default
title: "自定义殉爆"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 可选：自定义殉爆

每个 VERA20K 构建都带有这个扩展。当游戏按 Phobos 规则运行时
（`RuleSet::phobos()`）它才生效：`[General] Phobos=yes` 会打开它，这两个
键本身也会打开它。

```ini
[General]
Explodes.KillPassengers=true      ; 布尔值，默认 true
Explodes.DuringBuildup=true       ; 布尔值，默认 true

[SOMETECHNO]                      ; TechnoType
Explodes.KillPassengers=          ; 默认取 [General]

[SOMEBUILDING]                    ; BuildingType
Explodes.DuringBuildup=           ; 默认取 [General]
```

`Explodes.KillPassengers=false` 让 `Explodes=yes` 的对象被摧毁时不再杀死
乘客：死亡分支里内联的 KillPassengers 循环被跳过，类型的死亡武器仍会开火。
能释放乘客的运输单位会走普通的濒死单位逃生路径，乘客按通常的单元格和
Unlimbo 检查离开残骸。这个键不改变 `Explodes=no` 的类型、坠机或其他
KillPassengers 调用者。

`Explodes.DuringBuildup=false` 只对当前任务为 `Construction`（建造中）或
`Selling`（售卖中）的建筑生效。这种建筑的死亡分支按 `Explodes=no` 处理：
跳过 KillPassengers 和 `Fire_Death_Weapon`。判断依据是致命一击发生时建筑的
当前任务，而不是 `Buildup` 动画状态。已经建造完成、又不在售卖中的建筑仍按
正常的 `Explodes=` 行为处理。

两个键都继承 `[General]`，全局默认都是 true；类型自己的值覆盖全局值。
Phobos 开关关闭时，两个取值函数都不读取这些键，原版死亡逻辑不变。

Phobos 开启时，死亡武器还会在其主人所在位置爆炸（`0x0070D77F`）：动画按当地
地形选取，因此坠入水中的飞机使用弹头的 `SplashList=`，弹片也从该处射出。原版从不
把死亡武器的弹体移离地图原点，地形和弹片起点都在原点读取。

设有 `TargetCoordOffset=` 的建筑（原版规则里是三种船厂）被摧毁时，在该点爆炸，也就是
炮弹击中它的位置，而不是在中心。停在那里的船会受到伤害。

## 原生位置

Phobos 的 `TechnoClass_ReceiveDamage_Explodes` 位于 `0x702603`
（`src/Ext/Techno/Hooks.ReceiveDamage.cpp`）：乘客键跳到
`SkipKillingPassengers` `0x702669`，建造/售卖中的建筑跳到
`SkipExploding` `0x702672`。后一个跳转同时跳过 `Fire_Death_Weapon`。
残骸在 `0x702603` 之前生成，`BuildingClass::DestructionEffects` 另行读取
`Explodes=`，因此两者都保持 Phobos 的行为。

类型值是 `TechnoTypeExt::Explodes_KillPassengers` 和
`BuildingTypeExt::Explodes_DuringBuildup`（`Nullable<bool>`，分别在
`src/Ext/TechnoType/Body.cpp` 和 `src/Ext/BuildingType/Body.cpp` 读取）。
全局值是 `RulesExt::Explodes_KillPassengers` 和
`RulesExt::Explodes_DuringBuildup`，在 `src/Ext/Rules/Body.cpp` 读取，
并在 `src/Ext/Rules/Body.h` 中初始化为 true。

Phobos 开启时，已经损失的单位在坠落或下沉途中不会再次被摧毁（`0x005F53AA`、
`0x004D7431`）。在原版中，坠落的残骸或下沉的舰船每再挨一击都会重新执行一次死亡，
包括爆炸、碎片、音效和死亡武器。

## VERA20K 的实现位置

- `rules/ruleset/general.rs` — 两个 `[General]` 字段，默认 true。
- `rules/object_type.rs`、`rules/object_type/reader.rs` — 每类型的可空值。
- `rules/object_type/queries.rs` — 生效值：类型值优先，否则取全局；Phobos
  关闭时恒为 true。
- `sim/combat/death_plan.rs` — 对 `Construction`/`Selling` 建筑的死亡分支
  `Explodes` 位进行拦截。
- `sim/combat/receiver_death.rs` — 在死亡武器之前拦截 KillPassengers。
- `rules/ruleset/config_hash.rs` — Phobos 生效且某个值偏离默认时，全局值和
  每类型值进入多人规则摘要。

## 残留差异

- `Explodes.KillPassengers` 只拦截死亡分支内联的乘客循环
  （`0x00702603..0x00702667`）。`ObjectClass::UnInit`、坠机和飞得过高而无法
  释放乘客的单位仍走各自的 KillPassengers 调用。
- `Explodes.DuringBuildup` 只拦截同一个死亡分支；它上方的残骸以及建筑自身的
  摧毁动画和死亡引信仍会执行，和 Phobos 一致。
- 不爆炸的运输单位释放乘客时仍要经过普通的 `Can_Enter_Cell` 和 Unlimbo
  检查；逃生被拒绝的乘客会死亡。
