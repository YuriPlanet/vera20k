---
layout: default
title: "可选的 Phobos 弹头解除隐形"
lang: zh-CN
---

# 可选的 Phobos 弹头解除隐形

用 `--features phobos` 构建后，可按弹头决定：它伤害到的隐形物体是否开始解除隐形。

```ini
[General]                     ; rulesmd.ini
DecloakDamagedTargets=true    ; boolean, default yes

[SOMEWARHEAD]                 ; a [Warheads] entry
DecloakDamagedTargets=        ; 布尔，默认取 [General]
```

弹头上的键是 Phobos 的 `Nullable<bool>`：`yes` 和 `no` 覆盖全局值，空值、`none` 或无效值则回落到 `[General]`。

## 原生位置

- `TechnoClass::ReceiveDamage @ 0x00701900` 对每个结果不是 NowDead 的情况，在 `0x0070281D` 调用虚函数 `+0xFC`（`0x00703850`，`StartUncloaking(0)`）。Phobos 的 `TechnoClass_ReceiveDamage_Decloak`（`0x00702819`）替换该调用并在 `0x00702823` 继续：只有取值为 yes 的弹头才让对象解除隐形，未挂 Phobos 扩展的弹头则跳过。
- Phobos 的 `ShieldClass::ReceiveDamage` 在护盾的 `ReceivedDamage` 完成钳制、且弹头允许时，若护盾受到正伤害，则在原生受击主体运行之前让护盾所有者解除隐形。被护盾完全吸收的一击仍会让所有者现形；治疗永远不会。
- 在 `phobos` 构建中同时运行 Ares 时，Ares 在 `0x00702819` 的后续处理会对未影响对象的一击跳过原生解除隐形，因此被完全吸收的一击只能经由护盾让所有者现形。

来源：`src/Ext/Techno/Hooks.ReceiveDamage.cpp`、`src/New/Entity/ShieldClass.cpp`、`src/Ext/WarheadType/Body.cpp` 与 `src/Ext/Rules/Body.cpp`，作者 Starkku。

## VERA20K 的归属

- `rules/warhead_type.rs`：按弹头的 `DecloakDamagedTargets`。
- `rules/ruleset.rs`：`[General] DecloakDamagedTargets` 与 `RuleSet::decloak_damaged_targets_for`，负责从弹头回落到全局。
- `sim/shield.rs`：`ShieldReceipt::shield_damage_positive`。
- `sim/combat/world_receiver.rs`：两处解除隐形调用，均经由 `start_uncloaking_for_damage`。
