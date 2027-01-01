---
layout: default
title: "可选的 Phobos 弹头解除隐形"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 弹头解除隐形

每个 VERA20K 构建都包含此 Phobos 功能。游戏规则、模式或地图在 `[General]` 或 `[Warheads]` 列出的某个弹头段出现 `DecloakDamagedTargets`，或设置 `[General] Phobos=yes` 时，本局的 Phobos 开关打开并启用它。开关关闭时，伤害仍执行 gamemd 无条件的 `StartUncloaking(0)`。

开关打开后，由弹头决定：它伤害到的隐形物体是否开始解除隐形。

```ini
[General]                     ; rulesmd.ini
DecloakDamagedTargets=true    ; boolean, default yes

[SOMEWARHEAD]                 ; a [Warheads] entry
DecloakDamagedTargets=        ; 布尔，默认取 [General]
```

弹头上的键是 Phobos 的 `Nullable<bool>`：`yes` 和 `no` 覆盖全局值，空值、`none` 或无效值则回落到 `[General]`。

## 原生位置

- `TechnoClass::ReceiveDamage @ 0x00701900` 对每个结果不是 NowDead 的情况，在 `0x0070281D` 调用虚函数 `+0xFC`（`0x00703850`，`StartUncloaking(0)`）。Phobos 运行时，`TechnoClass_ReceiveDamage_Decloak`（`0x00702819`）替换该调用并在 `0x00702823` 继续：只有取值为 yes 的弹头才让对象解除隐形，未挂 Phobos 扩展的弹头则跳过。开关关闭时保留原版调用，但下面的 Ares 未影响跳过仍然适用。
- Phobos 的 `ShieldClass::ReceiveDamage` 在护盾的 `ReceivedDamage` 完成钳制、且弹头允许时，若护盾受到正伤害，则在原生受击主体运行之前让护盾所有者解除隐形。被护盾完全吸收的一击仍会让所有者现形；治疗永远不会。此路径只在 Phobos 开关打开时运行。
- 当 Ares 与 Phobos 同时运行时，Ares 在 `0x00702819` 的后续处理会对未影响对象的一击跳过原生解除隐形，因此被完全吸收的一击只能经由护盾让所有者现形。

来源：`src/Ext/Techno/Hooks.ReceiveDamage.cpp`、`src/New/Entity/ShieldClass.cpp`、`src/Ext/WarheadType/Body.cpp` 与 `src/Ext/Rules/Body.cpp`，作者 Starkku。

## VERA20K 的归属

- `rules/warhead_type.rs`：按弹头的 `DecloakDamagedTargets`。
- `rules/ruleset/general.rs`：`[General] DecloakDamagedTargets`。
- `rules/ruleset/country_side.rs`：`RuleSet::decloak_damaged_targets_for`，负责从弹头回落到全局。
- `sim/shield.rs`：`ShieldReceipt::shield_damage_positive`。
- `sim/combat/world_receiver.rs`：两处解除隐形调用，均经由 `start_uncloaking_for_damage`；开关关闭时保留原生路径。

## 离场舰艇的感应范围

驱逐舰、潜艇、海豚和巨型乌贼会登记自己 `SensorsSight=` 覆盖的格子，其中的隐形敌人对所属玩家可见。这类舰艇在两格之间被击沉或易主时，原版按它刚进入的格子撤销感应圈，于是旧感应圈远端的一圈格子会一直保留感应到对局结束，附近却没有舰艇。

开启 Phobos 时，感应圈在当初登记的位置撤销（离场为钩子 `0x004DB36C`，易主为 `0x004DBEE7`，登记位置在 `0x004DE839` 记下）。舰艇进入新格时也从该位置移动感应圈（`0x004D8606`）；感应圈已经在这一格时则不变。没有对应的键。未开启 Phobos 时仍按原版。VERA20K 的实现位于 `sim/sensor_lifecycle.rs`。

舰艇被磁电坦克吊起时，Phobos 还会让感应圈在空中跟着移动（`0x0054C036`、`0x0054DAC4`）。VERA20K 尚未实现：感应圈留在舰艇被吊起的位置，直到落地。
