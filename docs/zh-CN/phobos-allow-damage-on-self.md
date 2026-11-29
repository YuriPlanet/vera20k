---
layout: default
title: "可选的Phobos弹头自毁"
lang: zh-CN
---

# 可选的Phobos弹头自毁 <a id="optional-phobos-warhead-self-damage"></a>

[English](../phobos-allow-damage-on-self.md) · **简体中文** · [Deutsch](../de/phobos-allow-damage-on-self.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`构建，让弹头损坏发射它的物体，即使该物体的类型保留`DamageSelf=no`。

```ini
[General]                     ; rulesmd.ini
AllowDamageOnSelf=false       ; boolean, default no

[SOMEWARHEAD]                 ; a [Warheads] entry
AllowDamageOnSelf=            ; boolean, defaults to [General]
```

弹头键是Phobos `Nullable<bool>`：`yes`和`no`覆盖全局，而空、`none`或无效值则将其留给`[General]`。

## 本地站点 <a id="native-sites"></a>

- `MapClass::DamageArea @ 0x00489280` 将发射器排除在其地面和桥甲板列表之外，除非发射器的类型为`DamageSelf=yes` 或弹头为`[CombatDamage] CrushWarhead=` (`0x004896DD..0x004896FC`)。当弹头允许自毁时，Phobos `Explosion_Damage_DamageSelf` (`0x004896EC`) 会跳过该测试，跳转到 `0x00489702`。
- 对于`0x00442262` 建筑物自身的射击，`BuildingClass::ReceiveDamage` 返回零。Phobos `BuildingClass_ReceiveDamage_DamageSelf` (`0x0044224F`) 会跳过返回 `0x00442268` 以获得允许的弹头。
- `DamageArea` 的零售空降阶段无条件地带走了发射者。Phobos `MapClass_DamageArea_AirDamageSelfFix` (`0x00489416`) 是一个无条件的错误修复：只有当其类型具有 `DamageSelf=yes` 或弹头允许自毁时，飞机才会被自身爆炸击中。 `CrushWarhead=` 在那里不起作用。每个`phobos`版本都会应用它，因此带有`DamageSelf=no`的飞机不再受到自身的溅射伤害。

来源：`src/Ext/WarheadType/Hooks.cpp`、`src/Ext/WarheadType/Body.cpp`、`src/Ext/Rules/Body.cpp`（开关，由 Starkku 提供）和 `src/Misc/Hooks.BugFixes.cpp`（机载修复，由 NetsuNegi 提供）。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/warhead_type.rs`：每个弹头`AllowDamageOnSelf`。
- `rules/ruleset.rs`：`[General] AllowDamageOnSelf`和`RuleSet::allow_damage_on_self_for`，从弹头回落到全局。非 Phobos 版本的答案是否定的。
- `sim/combat/combat_aoe.rs`：地面/甲板和机载源接收。
- `sim/combat/receiver_call.rs`：大楼收到前奏的自我回报。
