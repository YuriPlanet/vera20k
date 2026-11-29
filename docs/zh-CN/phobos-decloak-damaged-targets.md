---
layout: default
title: "可选的Phobos弹头隐形"
lang: zh-CN
---

# 可选的Phobos弹头隐形 <a id="optional-phobos-warhead-decloaking"></a>

[English](../phobos-decloak-damaged-targets.md) · **简体中文** · [Deutsch](../de/phobos-decloak-damaged-targets.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 构建来选择每个弹头所损坏的隐形物体是否开始解锁。

```ini
[General]                     ; rulesmd.ini
DecloakDamagedTargets=true    ; boolean, default yes

[SOMEWARHEAD]                 ; a [Warheads] entry
DecloakDamagedTargets=        ; boolean, defaults to [General]
```

弹头键是Phobos `Nullable<bool>`：`yes`和`no`覆盖全局，而空、`none`或无效值则将其保留为`[General]`。

## 本地站点 <a id="native-sites"></a>

- 对于每个非 NowDead 的结果，`TechnoClass::ReceiveDamage @ 0x00701900` 在 `0x0070281D` 处调用虚拟 `+0xFC` (`0x00703850`, `StartUncloaking(0)`)。 Phobos `TechnoClass_ReceiveDamage_Decloak` (`0x00702819`) 替换该调用并在 `0x00702823` 处恢复：只有值为 yes 的弹头才会解锁该对象，而没有 Phobos 扩展名的弹头会跳过它。
- 当防护罩在 `ReceivedDamage` 夹紧后受到正面打击并且弹头允许时，在本机接收器主体运行之前，Phobos `ShieldClass::ReceiveDamage` 会解锁防护罩的所有者。护盾的击中会完全吸收所有者的静止表面；治愈永远不会。
- 当Ares在 `phobos` 构建中进行游戏时，Ares在 `0x00702819` 处的后果会跳过原生的揭开隐形攻击，使物体不受影响，因此完全吸收的攻击只能通过护盾浮现到拥有者身上。

来源：`src/Ext/Techno/Hooks.ReceiveDamage.cpp`、`src/New/Entity/ShieldClass.cpp`、`src/Ext/WarheadType/Body.cpp` 和 `src/Ext/Rules/Body.cpp`，作者：Starkku。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/warhead_type.rs`：每个弹头`DecloakDamagedTargets`。
- `rules/ruleset.rs`：`[General] DecloakDamagedTargets`和`RuleSet::decloak_damaged_targets_for`，从弹头回落到全局。
- `sim/shield.rs`：`ShieldReceipt::shield_damage_positive`。
- `sim/combat/world_receiver.rs`：两个uncloak调用，通过`start_uncloaking_for_damage`。
