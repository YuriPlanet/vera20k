---
layout: default
title: "弹头赏金"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 弹头赏金

`[WarheadType]` 上的 `ShowMeTheMoney` 会在该弹头的范围伤害每次执行时、选择任何受害者之前，给攻击方阵营加钱：

```ini
[MONEY]
CellSpread=2
ShowMeTheMoney=250
```

负值会改为向该阵营扣款。每次范围伤害只结算一次，所以带 `CellSpread` 的爆炸不会按受害者重复发钱。它需要有攻击方阵营：没有攻击方的范围伤害不发放。

Kratos 通过 `MapClass::DamageArea` 钩子（`0x489280`，发放位于 `0x489286`，[源码](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Hooks/MapExtHook.cpp)）运行它：VERA 将键读取到 `WarheadType::show_me_the_money`，并在共享的 `0x489280` 入口 `world_receiver::detonation_phases::enter_area_damage` 开头发放，因此直接调用者、伤害事务和子弹引爆都会发放。浮动的 `+$` 文字尚未移植：VERA 没有伤害文字 owner，因此不会读取 `ShowMeTheMoneyDisplay`，它也不会开启开关。
