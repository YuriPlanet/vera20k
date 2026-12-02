---
layout: default
title: "可选的 Phobos AttachEffect"
lang: zh-CN
---

# 可选的 Phobos AttachEffect

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

使用`--features phobos`构建以注册`[AttachEffectTypes]`，附加来自弹头和TechnoType的这些效果，并读取每个效果所携带的统计数据、武器、色调、丢弃和致命一击块。默认构建在游戏中的任何位置都没有附加向量、实例生命周期或武器触发器。

```ini
[AttachEffectTypes]
1=EXAMPLEBUFF

[EXAMPLEBUFF]                       ; AttachEffectType
Duration=0                          ; 游戏帧；负数为无限
Duration.ApplyFirepowerMult=no      ; 把 FirepowerMultiplier 折算进 Duration
Cumulative=no                       ; 同类型实例叠加
Cumulative.MaxCount=0               ; 0 = uncapped
Powered=no                          ; 未通电的载体暂停该效果
Cloakable=no                        ; 载体隐形时效果隐藏
ForceDecloak=no                     ; 附着时解除载体隐形
Unkillable=no                       ; 钳制致命伤害；载体存活
PenetratesIronCurtain=no
AllowTransfer=                      ; 转移到乘客/转换接收者
AllowTransfer.Convert=              ; 跨类型转换移动
Animation=                          ; 在载体上显示的 AnimType
Animation.ResetOnReapply=no
Animation.UseInvokerAsOwner=no
Animation.HideIfAttachedWith=       ; 持有这些 AttachEffectType 时隐藏
Tint.Color=255,0,0                  ; 0..255 per channel
Tint.Intensity=0.0
Tint.Cumulative=no
FirepowerMultiplier=1.0
ArmorMultiplier=1.0                 ; conditional block below
ArmorMultiplier.Chance=0.0
ArmorMultiplier.Delay=0
ArmorMultiplier.AffectsHouse=       ; 所有者/盟友/敌人/中立标志
ArmorMultiplier.HitAnim=            ; 倍率生效时播放其中一个
SpeedMultiplier=1.0
ROFMultiplier=1.0
WeaponRange.Multiplier=1.0
WeaponRange.ExtraRange=0.0          ; cells
WeaponRange.AllowWeapons=           ; 空列表 = 所有武器
WeaponRange.DisallowWeapons=
Crit.Multiplier=1.0                 ; 暴击块，见暴击页
Crit.ExtraChance=0.0
Crit.AllowWarheads=
Crit.DisallowWarheads=
DisableWeapons=no
AffectsTarget=All                   ; None/Land/Water/NoContent/Infantry/Unit/
                                    ; Building/Aircraft/All/AllCells/AllTechnos
AffectTypes=                        ; 只有这些 TechnoType 携带该效果
IgnoreTypes=                        ; never these TechnoTypes
Groups=                             ; 用于 Count 门控的归属组
DiscardOn=                          ; 逗号分隔的丢弃条件
DiscardOn.Health.BelowPercent=0.0
DiscardOn.Health.AbovePercent=0.0
DiscardOn.Ammo.MinimumAmount=0
DiscardOn.Ammo.MaximumAmount=0
DiscardOn.Firing.Count=0
DiscardOn.Missions=                 ; 载体进入这些 Mission 之一
DiscardOn.AIMissions=
DiscardOn.LandTypes=
DiscardOn.Sequences=
LaserTrail.Type=                    ; 保留；尚无 LaserTrail 所有者
ExpireWeapon=                       ; 效果结束时发射的 WeaponType；
                                    ; ExpireWeapon.TriggerOn=expire/remove/
                                    ; death/discard（逗号分隔标志）
RevengeWeapon=                      ; 对造成伤害的开火者反击的 WeaponType
ReflectDamage=yes/no                ; yes/no：把命中反射回开火者
ReflectDamage.Warhead=              ; the reflected warhead
ReflectDamage.Override=             ; 固定伤害，而不是镜像
ReflectDamage.Multiplier=1.0
ReflectDamage.Chance=1.0            ; 0..1 probability
ReflectDamage.Delay=0
ReflectDamage.AffectsHouse=         ; 所有者/盟友/敌人/中立标志
                                    ; （也承认 .AffectsHouses 拼写）
```

TechnoType 在创建时会为其自身附加效果：

```ini
[TANK]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=                ; 按列表位置的附着延迟，帧
AttachEffect.InitialDelays=         ; 按列表位置的初始延迟，帧
AttachEffect.DurationOverrides=     ; 按列表位置的 Duration 覆盖
AttachEffect.RecreationDelays=      ; 按列表位置的重建延迟，帧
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

武器将其射击瞄准航母的持有效果（`TechnoClass_CanFire 0x6FC339`）：

```ini
[SOMEWEAPON]
AttachEffect.RequiredTypes=               ; 载体必须持有这些
AttachEffect.RequiredGroups=
AttachEffect.RequiredMinCounts=           ; per list position
AttachEffect.RequiredMaxCounts=
AttachEffect.Required.Any=no              ; 任意一个即可，而不是全部
AttachEffect.Required.Houses=             ; 载体的所有者属于这些
AttachEffect.DisallowedTypes=
AttachEffect.DisallowedGroups=
AttachEffect.DisallowedMinCounts=
AttachEffect.DisallowedMaxCounts=
AttachEffect.Disallowed.Any=no
AttachEffect.Disallowed.Houses=
AttachEffect.CheckOnFirer=no              ; 测试开火者而不是目标
AttachEffect.IgnoreFromSameSource=no
AttachEffect.SameSourceOnly=no            ; 只匹配同源实例
```

## VERA20K 拥有它的地方

- `rules/attach_effect.rs`：`[AttachEffectTypes]`目录（`AttachEffectTypeClass`，`Enumerable`，其条目在每个到达的规则传递上重新读取自己的部分，保留缺失键的先前值）。
- `rules/phobos_crit.rs` 和`sim/combat/crit.rs`：`Crit.*` 块和每目标弹头通过；参见[critical hits](phobos-critical-hit.md)。
- `rules/warhead_type.rs`和`rules/object_type.rs`：上面列出了弹头侧和TechnoType侧`AttachEffect.*`。
- `sim/attach_effect.rs`：一个实例的计时状态和每帧AI行走——初始延迟、重新创建延迟、持续时间刷新、持续时间tick以及每个效果显示的动画（`AttachEffectClass::AI`）。
- `sim/game_entity/attach_effect.rs`：运营商侧附加站点（`CreateAndAttach` 门、堆叠计数、源屋）。
- `sim/combat/world_receiver.rs`：伤害时武器 - 死亡时过期/复仇武器（`0x702050`），反射伤害，以及在本地区域伤害之前运行 AttachEffect 列表和暴击的每个目标通道（`BulletClass_Detonate 0x46920B`，`MapClass_DamageArea 0x489286`）。
- `sim/combat/fire_error.rs`和武器侧门：`Required`/`Disallowed`类型和组、计数、`CheckOnFirer`、`IgnoreFromSameSource`、`SameSourceOnly`、`Required.Any`/`Disallowed.Any`、`Required.Houses`/`Disallowed.Houses` (`TechnoClass_CanFire 0x6FC339`)。
- 演示：色调块为现有的损伤色调通道提供信息；航母的`ForceDecloak`贯穿了原版隐身的过渡。

## 残留

- `LaserTrail.Type` 保留为原始关键文本：VERA20K 还没有 LaserTrail 目录或路径所有者，因此不会绘制任何路径。
- `AllowTransfer` 被保留（`Nullable<bool>`、`AllowTransfer.Convert` 并列），但还没有传输站点消耗它。
- `Duration.ApplyFirepowerMult`按照读者存储它的方式将火力乘数折叠到持续时间中； `ArmorMultiplier` 折叠到目标的装甲上，共享战斗统计数据所有者已经折叠了Ares附件。
- 按目标传递仅在子弹爆炸和`DamageArea`的普通伤害分支中运行；特殊分支上的弹头（伊万炸弹、精神控制、时间、运动……）会跳过其针对每个目标的效果和前缀绘制。
