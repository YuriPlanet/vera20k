---
layout: default
title: "可选的Phobos暴击"
lang: zh-CN
---

# 可选的Phobos暴击 <a id="optional-phobos-critical-hits"></a>

[English](../phobos-critical-hit.md) · **简体中文** · [Deutsch](../de/phobos-critical-hit.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行构建，为弹头提供致命一击的机会：命中可以造成额外伤害，向目标发射第二枚弹头并播放动画。默认构建从不滚动关键。

```ini
[WarheadType]                       ; rulesmd.ini
Crit.Chance=5%                      ; per-hit chance (also an absolute number)
Crit.ExtraDamage=50                 ; extra damage on a critical
Crit.ExtraDamage.ApplyFirepowerMult=no
Crit.Warhead=                       ; a second warhead detonated on the target
Crit.Warhead.FullDetonation=no      ; full cell spread instead of one target
Crit.AnimList=                      ; animations, one plays on a critical
Crit.AnimList.PickRandom=no         ; pick one instead of the first alive
Crit.AnimList.CreateAll=no          ; create every listed animation
Crit.AnimOnAffectedTargets=no       ; play on each affected target instead
Crit.ActiveChanceAnims=             ; anims shown while the chance is armed
Crit.ApplyChancePerTarget=no        ; [CombatDamage]
Crit.SuppressWhenIntercepted=no     ; [CombatDamage]
ApplyPerTargetEffectsOnDetonate=no  ; [CombatDamage]

[TANK]
ImmuneToCrit=no                     ; TechnoType never takes a critical
VeteranAbilities=CRITCHANCE         ; rank ability: +[General] VeteranCritChance
EliteAbilities=CRITCHANCE           ; (RELOAD/EMPTY_RELOAD/RANGE/CRITIMMUNE parse too)

[General]
VeteranCritChance=0.05              ; the rank ability's per-rank bonus
```

`CRITCHANCE`是等级能力标记，每等级将航母的暴击率提高`[General] VeteranCritChance`； `CRITIMMUNE`、`RELOAD`、`EMPTY_RELOAD` 和`RANGE` 一起解析，但只有`CRITCHANCE` 和`CRITIMMUNE` 在这条链上有消费者。

AttachEffectType自己的`Crit.Multiplier`、`Crit.ExtraChance`、`Crit.AllowWarheads`和`Crit.DisallowWarheads`在效果保持时缩放或控制机会；参见[AttachEffect](phobos-attach-effect.md)。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_crit.rs`：弹头`Crit_*`块（`WarheadTypeExt::LoadFromINI`命令），`[CombatDamage]`/`[General]`默认值和等级能力解析（`ReadAdditionalAbilities`）。
- `sim/combat/crit.rs`：`GetCritChance`/`ApplyCrit` (`Detonate.cpp:525..608, 735..778`) 在从`BulletClass_Detonate 0x46920B` 和`MapClass_DamageArea 0x489286` 调用的按目标弹头通道内。该通道在本地区域损坏之前运行，因此当主弹头发射时，它杀死的目标就消失了。
- `rules/object_type.rs`：`ImmuneToCrit`。

## 残差 <a id="residuals"></a>

- 按目标传递仅在子弹爆炸的普通伤害臂和`DamageArea`中运行；Phobos在整个子弹臂之前运行它，因此特殊臂上的弹头（伊万炸弹、精神控制、时间、运动……）会跳过其关键滚动和前缀绘制。
- `PossibleCellSpreadDetonate` 的成员中 VERA 只读取 AttachEffect 列表；弹头设置为仅未读成员会跳过每次爆炸的两个缓冲区绘制本机生成，从而改变场景 RNG 流。
- 每个目标列表重复使用区域接收器集合，而不是 Phobos 的 `getCellSpreadItemsExt` 步行，因此成员资格和顺序可能不同（没有空中阶段，不同的单元过滤器）。
