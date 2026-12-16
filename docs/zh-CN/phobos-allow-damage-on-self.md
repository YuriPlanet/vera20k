---
layout: default
title: "可选的 Phobos 弹头自伤"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 弹头自伤

所有构建都包含此 Phobos 功能，并通过 Phobos 开关启用：弹头能伤害发射它的物体，即使该物体的类型保持 `DamageSelf=no`。

```ini
[General]                     ; rulesmd.ini
AllowDamageOnSelf=false       ; boolean, default no

[SOMEWARHEAD]                 ; a [Warheads] entry
AllowDamageOnSelf=            ; 布尔，默认取 [General]
```

弹头上的键是 Phobos 的 `Nullable<bool>`：`yes` 和 `no` 覆盖全局值，空值、`none` 或无效值则回落到 `[General]`。

这两个键在所有构建中都会读取。只要出现该键，本局就会打开 Phobos 开关
（`rules::phobos_switch`）；`[General] Phobos=no` 会让整个功能保持关闭，即使各段仍写着这些键；原版规则仍保留原生的 `DamageSelf=no` 拦截。开关也可以来自其他 Phobos 键或启动设置。

## 原生位置

- `MapClass::DamageArea @ 0x00489280` 会把发射者排除在地面与桥面列表之外，除非发射者的类型为 `DamageSelf=yes`，或弹头是 `[CombatDamage] CrushWarhead=`（`0x004896DD..0x004896FC`）。弹头允许自伤时，Phobos 的 `Explosion_Damage_DamageSelf`（`0x004896EC`）跳过该判断，跳到 `0x00489702`。
- 建筑被自己的射击命中时，`BuildingClass::ReceiveDamage` 在 `0x00442262` 返回零。对允许自伤的弹头，Phobos 的 `BuildingClass_ReceiveDamage_DamageSelf`（`0x0044224F`）跳过该返回，转到 `0x00442268`。
- 原版 `DamageArea` 的空中阶段无条件把发射者也纳入。Phobos 的 `MapClass_DamageArea_AirDamageSelfFix`（`0x00489416`）是一处缺陷修复：Phobos 开启时，飞行器只有在自身类型为 `DamageSelf=yes` 或弹头允许自伤时，才会被自己的爆炸击中，`CrushWarhead=` 在这里不起作用。该修复属于 Phobos，因此原版数据或 `[General] Phobos=no` 的游戏仍保留原生的空中准入。

来源：`src/Ext/WarheadType/Hooks.cpp`、`src/Ext/WarheadType/Body.cpp`、`src/Ext/Rules/Body.cpp`（开关，作者 Starkku）与 `src/Misc/Hooks.BugFixes.cpp`（空中修复，作者 NetsuNegi）。

## VERA20K 的归属

- `rules/warhead_type.rs`：按弹头的 `AllowDamageOnSelf`，经
  `phobos_switch::phobos_read` 读取。
- `rules/ruleset/general.rs`：`[General] AllowDamageOnSelf` 回落值，经同一开关读取。
- `rules/ruleset/country_side.rs`：`RuleSet::allow_damage_on_self_for`，从弹头回落到全局；Phobos 开关关闭时返回否。
- `sim/combat/combat_aoe.rs`：地面/桥面与空中两条来源准入；空中修复只在 Phobos 开启时运行。
- `sim/combat/receiver_call.rs`：建筑受击前置里的自伤返回。
- `rules/ruleset/config_hash.rs`：全局值与按弹头值进入多人规则摘要。

## 已知限制

即使 `AllowDamageOnSelf=yes` 允许爆炸伤害开火者，`Psychedelic=yes` 仍不会作用于开火者（或与开火者同所属方的任何单位）：狂暴效果阶段会排除与来源所属方结盟的目标，其中也包括开火者自身。
