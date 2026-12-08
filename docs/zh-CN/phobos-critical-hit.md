---
layout: default
title: "可选的 Phobos 暴击"
lang: zh-CN
---

# 可选的 Phobos 暴击

该功能编译进所有构建。游戏的 Phobos 开关打开时（`[VERA] Phobos=` 或选项设置、`[General] Phobos=`，或已加载规则中的任意 Phobos 专属键；见 [Phobos](phobos.md)），弹头获得暴击几率：一次命中可以掷出额外伤害、在目标上再引爆一个弹头并播放动画。使用零售数据时开关关闭，游戏从不掷暴击，行为与 `gamemd.exe` 一致。

```ini
[WarheadType]                       ; rulesmd.ini
Crit.Chance=5%                      ; 每次命中的几率（也可写绝对值）
Crit.ExtraDamage=50                 ; 暴击时的额外伤害
Crit.ExtraDamage.ApplyFirepowerMult=no
Crit.Warhead=                       ; 在目标上再引爆一个弹头
Crit.Warhead.FullDetonation=no      ; 整格扩散，而不是只打一个目标
Crit.AnimList=                      ; 动画；暴击时播放其中一个
Crit.AnimList.PickRandom=no         ; 随机挑一个，而不是第一个存活的
Crit.AnimList.CreateAll=no          ; 创建列表中的每个动画
Crit.AnimOnAffectedTargets=no       ; 改为在每个受影响目标上播放
Crit.ActiveChanceAnims=             ; 几率待命期间显示的动画
Crit.ApplyChancePerTarget=no        ; [CombatDamage]
Crit.SuppressWhenIntercepted=no     ; [CombatDamage]
ApplyPerTargetEffectsOnDetonate=no  ; [CombatDamage]

[TANK]
ImmuneToCrit=no                     ; 科技对象永不承受暴击
VeteranAbilities=CRITCHANCE         ; 等级能力：每级 +[General] VeteranCritChance
EliteAbilities=CRITCHANCE           ; （RELOAD/EMPTY_RELOAD/RANGE/CRITIMMUNE 同样解析）

[General]
VeteranCritChance=0.05              ; 该等级能力的每级加成
```

`CRITCHANCE` 是等级能力标记，每级把携带者的暴击几率提高 `[General] VeteranCritChance`；`CRITIMMUNE`、`RELOAD`、`EMPTY_RELOAD` 与 `RANGE` 一并解析，但本链只有 `CRITCHANCE` 与 `CRITIMMUNE` 有消费者。

AttachEffectType 自身的 `Crit.Multiplier`、`Crit.ExtraChance`、`Crit.AllowWarheads` 与 `Crit.DisallowWarheads` 会在效果挂载期间缩放或门控该几率；见 [AttachEffect](phobos-attach-effect.md)。

## VERA20K 的归属

- `rules/phobos_crit.rs`：弹头的 `Crit_*` 块（按 `WarheadTypeExt::LoadFromINI` 的顺序）、`[CombatDamage]`/`[General]` 默认值与等级能力解析（`ReadAdditionalAbilities`）。
- `sim/combat/crit.rs`：`GetCritChance`/`ApplyCrit`（`Detonate.cpp:525..608, 735..778`），位于由 `BulletClass_Detonate 0x46920B` 与 `MapClass_DamageArea 0x489286` 调用的逐目标弹头处理中。该处理先于原生范围伤害运行，因此它杀掉的目标在主弹头分派时已不存在。
- `rules/object_type.rs`：`ImmuneToCrit`。

## 残留

- 逐目标处理只在子弹引爆的普通伤害分支和 `DamageArea` 中运行；Phobos 在整个子弹分支之前运行它，因此走特殊分支的弹头（伊万炸弹、精神控制、超时空、移动器……）会跳过暴击掷点与前缀抽取。
- `PossibleCellSpreadDetonate` 的成员中，VERA 只读取 AttachEffect 列表；若弹头只设了未读取的成员，就会跳过原生每次引爆所做的两次缓冲抽取，从而改变场景的 RNG 流。
- 逐目标列表复用了范围受击者的收集，而不是 Phobos 的 `getCellSpreadItemsExt` 遍历，因此成员与顺序可能不同（没有空中阶段，格子过滤也不同）。
