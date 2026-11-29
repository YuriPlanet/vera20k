---
layout: default
title: "可选的 Phobos AttachEffect"
lang: zh-CN
---

# 可选的 Phobos AttachEffect <a id="optional-phobos-attacheffect"></a>

[English](../phobos-attach-effect.md) · **简体中文** · [Deutsch](../de/phobos-attach-effect.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`构建以注册`[AttachEffectTypes]`，附加来自弹头和TechnoType的这些效果，并读取每个效果所携带的统计数据、武器、色调、丢弃和致命一击块。默认构建在游戏中的任何位置都没有附加向量、实例生命周期或武器触发器。

```ini
[AttachEffectTypes]
1=EXAMPLEBUFF

[EXAMPLEBUFF]                       ; AttachEffectType
Duration=0                          ; game frames; negative = indefinite
Duration.ApplyFirepowerMult=no      ; fold FirepowerMultiplier into Duration
Cumulative=no                       ; same-type instances stack
Cumulative.MaxCount=0               ; 0 = uncapped
Powered=no                          ; an unpowered carrier pauses the effect
Cloakable=no                        ; the effect hides while the carrier is cloaked
ForceDecloak=no                     ; attach decloaks the carrier
Unkillable=no                       ; clamps lethal damage; the carrier survives
PenetratesIronCurtain=no
AllowTransfer=                      ; move to a passenger/convert recipient
AllowTransfer.Convert=              ; move across a type conversion
Animation=                          ; AnimType shown on the carrier
Animation.ResetOnReapply=no
Animation.UseInvokerAsOwner=no
Animation.HideIfAttachedWith=       ; hide while these AttachEffectTypes are held
Tint.Color=255,0,0                  ; 0..255 per channel
Tint.Intensity=0.0
Tint.Cumulative=no
FirepowerMultiplier=1.0
ArmorMultiplier=1.0                 ; conditional block below
ArmorMultiplier.Chance=0.0
ArmorMultiplier.Delay=0
ArmorMultiplier.AffectsHouse=       ; owner/allies/enemies/neutral flags
ArmorMultiplier.HitAnim=            ; one plays when the multiplier applies
SpeedMultiplier=1.0
ROFMultiplier=1.0
WeaponRange.Multiplier=1.0
WeaponRange.ExtraRange=0.0          ; cells
WeaponRange.AllowWeapons=           ; empty list = every weapon
WeaponRange.DisallowWeapons=
Crit.Multiplier=1.0                 ; critical-hit block, see the crit page
Crit.ExtraChance=0.0
Crit.AllowWarheads=
Crit.DisallowWarheads=
DisableWeapons=no
AffectsTarget=All                   ; None/Land/Water/NoContent/Infantry/Unit/
                                    ; Building/Aircraft/All/AllCells/AllTechnos
AffectTypes=                        ; only these TechnoTypes carry the effect
IgnoreTypes=                        ; never these TechnoTypes
Groups=                             ; ownership groups for Count gates
DiscardOn=                          ; comma-separated discard conditions
DiscardOn.Health.BelowPercent=0.0
DiscardOn.Health.AbovePercent=0.0
DiscardOn.Ammo.MinimumAmount=0
DiscardOn.Ammo.MaximumAmount=0
DiscardOn.Firing.Count=0
DiscardOn.Missions=                 ; carrier enters one of these Missions
DiscardOn.AIMissions=
DiscardOn.LandTypes=
DiscardOn.Sequences=
LaserTrail.Type=                    ; reserved; no LaserTrail owner yet
ExpireWeapon=                       ; WeaponType fired when the effect ends;
                                    ; ExpireWeapon.TriggerOn=expire/remove/
                                    ; death/discard (comma-separated flags)
RevengeWeapon=                      ; WeaponType fired back at a damaging firer
ReflectDamage=yes/no                ; reflect a hit back at its firer
ReflectDamage.Warhead=              ; the reflected warhead
ReflectDamage.Override=             ; fixed damage instead of the mirror
ReflectDamage.Multiplier=1.0
ReflectDamage.Chance=1.0            ; 0..1 probability
ReflectDamage.Delay=0
ReflectDamage.AffectsHouse=         ; owner/allies/enemies/neutral flags
                                    ; (the .AffectsHouses spelling is honoured)
```

TechnoType 在创建时会为其自身附加效果：

```ini
[TANK]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=                ; per-list-position attach delay, frames
AttachEffect.InitialDelays=         ; per-list-position initial delay, frames
AttachEffect.DurationOverrides=     ; per-list-position Duration override
AttachEffect.RecreationDelays=      ; per-list-position re-create delay, frames
```

弹头对爆炸附加效果：

```ini
EXAMPLEWH
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=
AttachEffect.CumulativeSourceMaxCount=-1   ; negative = no cap
AttachEffect.CumulativeRefreshAll=no
AttachEffect.CumulativeRefreshAll.OnAttach=no
AttachEffect.CumulativeRefreshSameSourceOnly=no
AttachEffect.ReplaceLongerDuration=
AttachEffect.RemoveTypes=
AttachEffect.RemoveGroups=
AttachEffect.CumulativeRemoveMinCounts=
AttachEffect.CumulativeRemoveMaxCounts=
```

武器将其射击瞄准航母的持有效果(`TechnoClass_CanFire 0x6FC339`)：

```ini
[SOMEWEAPON]
AttachEffect.RequiredTypes=               ; carrier must hold these
AttachEffect.RequiredGroups=
AttachEffect.RequiredMinCounts=           ; per list position
AttachEffect.RequiredMaxCounts=
AttachEffect.Required.Any=no              ; any one suffices instead of all
AttachEffect.Required.Houses=             ; carrier's owner among these
AttachEffect.DisallowedTypes=
AttachEffect.DisallowedGroups=
AttachEffect.DisallowedMinCounts=
AttachEffect.DisallowedMaxCounts=
AttachEffect.Disallowed.Any=no
AttachEffect.Disallowed.Houses=
AttachEffect.CheckOnFirer=no              ; test the firer instead of the target
AttachEffect.IgnoreFromSameSource=no
AttachEffect.SameSourceOnly=no            ; match only same-source instances
```

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/attach_effect.rs`：`[AttachEffectTypes]`目录（`AttachEffectTypeClass`，`Enumerable`，其条目在每个到达的规则传递上重新读取自己的部分，保留缺失键的先前值）。
- `rules/phobos_crit.rs`和`sim/combat/crit.rs`：`Crit.*`块和每目标弹头通过；参见[critical hits](phobos-critical-hit.md)。
- `rules/warhead_type.rs`和`rules/object_type.rs`：上面列出了弹头侧和TechnoType侧`AttachEffect.*`。
- `sim/attach_effect.rs`：一个实例的计时状态和每帧 AI 行走 — 初始延迟、重新创建延迟、持续时间刷新、持续时间刻度以及每个效果显示的动画 (`AttachEffectClass::AI`)。
- `sim/game_entity/attach_effect.rs`：运营商侧附加站点（`CreateAndAttach` 门、堆叠计数、源屋）。
- `sim/combat/world_receiver.rs`：伤害时武器 - 死亡时过期/复仇武器（`0x702050`），反射伤害，以及在本地区域伤害之前运行 AttachEffect 列表和暴击的每个目标通道（`BulletClass_Detonate 0x46920B`，`MapClass_DamageArea 0x489286`）。
- `sim/combat/fire_error.rs`和武器侧门：`Required`/`Disallowed`类型和组、计数、`CheckOnFirer`、`IgnoreFromSameSource`、`SameSourceOnly`、`Required.Any`/`Disallowed.Any`、`Required.Houses`/`Disallowed.Houses` (`TechnoClass_CanFire 0x6FC339`)。
- 演示：色调块为现有的损伤色调通道提供信息；航空母舰的`ForceDecloak`贯穿了普通斗篷的过渡。

## 残差 <a id="residuals"></a>

- `LaserTrail.Type` 保留为原始关键文本：VERA20K 还没有 LaserTrail 目录或路径所有者，因此不会绘制任何路径。
- `AllowTransfer` 被保留（`Nullable<bool>`、`AllowTransfer.Convert` 并列），但还没有传输站点消耗它。
- `Duration.ApplyFirepowerMult` 按照读者存储的方式将火力乘数折叠到持续时间中； `ArmorMultiplier` 折叠到目标的装甲上，共享战斗统计数据所有者已经将Ares附件折叠起来。
- 按目标传递仅在子弹爆炸和`DamageArea`的普通伤害臂中运行；特殊分支上的弹头（伊万炸弹、精神控制、时间、运动……）会跳过其针对每个目标的效果和前缀绘制。
