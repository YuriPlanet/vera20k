---
layout: default
title: "可选的 Phobos 弹头自伤"
lang: zh-CN
---

# 可选的 Phobos 弹头自伤

用 `--features phobos` 构建后，弹头能伤害发射它的物体，即使该物体的类型保持 `DamageSelf=no`。

```ini
[General]                     ; rulesmd.ini
AllowDamageOnSelf=false       ; boolean, default no

[SOMEWARHEAD]                 ; a [Warheads] entry
AllowDamageOnSelf=            ; 布尔，默认取 [General]
```

弹头上的键是 Phobos 的 `Nullable<bool>`：`yes` 和 `no` 覆盖全局值，空值、`none` 或无效值则回落到 `[General]`。

## 原生位置

- `MapClass::DamageArea @ 0x00489280` 会把发射者排除在地面与桥面列表之外，除非发射者的类型为 `DamageSelf=yes`，或弹头是 `[CombatDamage] CrushWarhead=`（`0x004896DD..0x004896FC`）。弹头允许自伤时，Phobos 的 `Explosion_Damage_DamageSelf`（`0x004896EC`）跳过该判断，跳到 `0x00489702`。
- 建筑被自己的射击命中时，`BuildingClass::ReceiveDamage` 在 `0x00442262` 返回零。对允许自伤的弹头，Phobos 的 `BuildingClass_ReceiveDamage_DamageSelf`（`0x0044224F`）跳过该返回，转到 `0x00442268`。
- 原版 `DamageArea` 的空中阶段无条件把发射者也纳入。Phobos 的 `MapClass_DamageArea_AirDamageSelfFix`（`0x00489416`）是一处无条件的缺陷修复：飞行器只有在自身类型为 `DamageSelf=yes` 或弹头允许自伤时，才会被自己的爆炸击中，`CrushWarhead=` 在这里不起作用。每个 `phobos` 构建都会应用它，因此 `DamageSelf=no` 的飞行器不再吃到自己的溅射伤害。

来源：`src/Ext/WarheadType/Hooks.cpp`、`src/Ext/WarheadType/Body.cpp`、`src/Ext/Rules/Body.cpp`（开关，作者 Starkku）与 `src/Misc/Hooks.BugFixes.cpp`（空中修复，作者 NetsuNegi）。

## VERA20K 的归属

- `rules/warhead_type.rs`：按弹头的 `AllowDamageOnSelf`。
- `rules/ruleset.rs`：`[General] AllowDamageOnSelf` 与 `RuleSet::allow_damage_on_self_for`，负责从弹头回落到全局；非 Phobos 构建一律回答“否”。
- `sim/combat/combat_aoe.rs`：地面/桥面与空中两条来源准入。
- `sim/combat/receiver_call.rs`：建筑受击前置里的自伤返回。
