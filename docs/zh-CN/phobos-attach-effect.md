---
layout: default
title: "可选的 Phobos AttachEffect"
lang: zh-CN
---

# 可选的 Phobos AttachEffect

该功能编译进所有构建，但只有游戏的 Phobos 开关打开时才会注册 `[AttachEffectTypes]`、从弹头与 TechnoType 附加这些效果，并读取每个效果携带的属性、武器、色调、丢弃与暴击块：`[VERA] Phobos=` 或选项设置、`[General] Phobos=`，或已加载规则中的任意 Phobos 专属键（见 [Phobos](phobos.md)）。使用零售数据时开关关闭，游戏里没有附加向量、实例生命周期或武器触发，行为与 `gamemd.exe` 一致。

```ini
[AttachEffectTypes]
1=EXAMPLEBUFF

[EXAMPLEBUFF]                       ; AttachEffectType
Duration=0                          ; 游戏帧；负数为无限
Duration.ApplyFirepowerMult=no      ; 把 FirepowerMultiplier 折算进 Duration
Cumulative=no                       ; 同类型实例叠加
Cumulative.MaxCount=0               ; 0 = 不限
Powered=no                          ; 载体断电时暂停该效果
Cloakable=no                        ; 载体隐形时效果隐藏
ForceDecloak=no                     ; 附着时解除载体隐形
Unkillable=no                       ; 钳制致命伤害；载体存活
PenetratesIronCurtain=no
AllowTransfer=                      ; 转移到乘员/转换接收者
AllowTransfer.Convert=              ; 跨类型转换移动
Animation=                          ; 在载体上显示的 AnimType
Animation.ResetOnReapply=no
Animation.UseInvokerAsOwner=no
Animation.HideIfAttachedWith=       ; 持有这些 AttachEffectType 时隐藏
Tint.Color=255,0,0                  ; 每通道 0..255
Tint.Intensity=0.0
Tint.Cumulative=no
FirepowerMultiplier=1.0
ArmorMultiplier=1.0                 ; 条件块见下
ArmorMultiplier.Chance=0.0
ArmorMultiplier.Delay=0
ArmorMultiplier.AffectsHouse=       ; 所有者/盟友/敌人/中立标志
ArmorMultiplier.HitAnim=            ; 倍率生效时播放其中之一
SpeedMultiplier=1.0
ROFMultiplier=1.0
WeaponRange.Multiplier=1.0
WeaponRange.ExtraRange=0.0          ; 格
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
IgnoreTypes=                        ; 这些 TechnoType 永不携带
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
ReflectDamage=yes/no                ; 把命中反射回开火者
ReflectDamage.Warhead=              ; 反射时使用的弹头
ReflectDamage.Override=             ; 固定伤害，而不是镜像
ReflectDamage.Multiplier=1.0
ReflectDamage.Chance=1.0            ; 0..1 的概率
ReflectDamage.Delay=0
ReflectDamage.AffectsHouse=         ; 所有者/盟友/敌人/中立标志
                                    ; （也接受 .AffectsHouses 拼写）
```

TechnoType 在创建时给自身附加效果：

```ini
[TANK]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=                ; 按列表位置的附着延迟，帧
AttachEffect.InitialDelays=         ; 按列表位置的初始延迟，帧
AttachEffect.DurationOverrides=     ; 按列表位置的 Duration 覆盖
AttachEffect.RecreationDelays=      ; 按列表位置的重建延迟，帧
```

国家的列表在 Techno 创建时附加，并在 `AttachOnOwnerChange=yes` 时于更换所有者后挂载（国家未设置时取 `[General]` 的 `AttachEffects.AttachOnOwnerChange` 默认）：

```ini
[Americans]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.Delays=
AttachEffect.InitialDelays=
AttachEffect.DurationOverrides=
AttachEffect.RecreationDelays=
AttachEffect.AttachOnOwnerChange=no  ; 新所有者属于该国时附加
```

弹头在引爆时附加效果：

```ini
EXAMPLEWH
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=
AttachEffect.CumulativeSourceMaxCount=-1   ; 负数 = 不限
AttachEffect.CumulativeRefreshAll=no
AttachEffect.CumulativeRefreshAll.OnAttach=no
AttachEffect.CumulativeRefreshSameSourceOnly=no
AttachEffect.ReplaceLongerDuration=
AttachEffect.RemoveTypes=
AttachEffect.RemoveGroups=
AttachEffect.CumulativeRemoveMinCounts=
AttachEffect.CumulativeRemoveMaxCounts=
```

武器按载体持有的效果决定能否开火（`TechnoClass_CanFire 0x6FC339`）：

```ini
[SOMEWEAPON]
AttachEffect.RequiredTypes=               ; 载体必须持有这些
AttachEffect.RequiredGroups=
AttachEffect.RequiredMinCounts=           ; 按列表位置
AttachEffect.RequiredMaxCounts=
AttachEffect.Required.Any=no              ; 任意一个即可，而不是全部
AttachEffect.Required.Houses=             ; 载体所有者属于这些
AttachEffect.DisallowedTypes=
AttachEffect.DisallowedGroups=
AttachEffect.DisallowedMinCounts=
AttachEffect.DisallowedMaxCounts=
AttachEffect.Disallowed.Any=no
AttachEffect.Disallowed.Houses=
AttachEffect.CheckOnFirer=no              ; 改为检查开火者而不是目标
AttachEffect.IgnoreFromSameSource=no
AttachEffect.SameSourceOnly=no            ; 只匹配同源实例
```

## VERA20K 的归属

- `rules/attach_effect.rs`：`[AttachEffectTypes]` 目录（`AttachEffectTypeClass`，一个 `Enumerable`；每个条目在每次到达的规则趟里重读自己的段，缺键时保留上一次的值）。
- `rules/phobos_crit.rs` 与 `sim/combat/crit.rs`：`Crit.*` 块与逐目标弹头那一趟；见[暴击](phobos-critical-hit.md)。
- `rules/warhead_type.rs` 与 `rules/object_type.rs`：上面弹头侧与 TechnoType 侧的 `AttachEffect.*` 列表。
- `sim/attach_effect.rs`：单个实例的计时状态与逐帧 AI 遍历——初始延迟、重建延迟、持续时间刷新、持续时间推进，以及每个效果显示的动画（`AttachEffectClass::AI`）。
- `sim/game_entity/attach_effect.rs`：载体侧的附加入口（`CreateAndAttach` 门、叠加计数、来源阵营）。
- `sim/combat/world_receiver.rs`：伤害时的分支——死亡时的到期/复仇武器（`0x702050`）、伤害反射，以及在原生范围伤害之前运行 AttachEffect 列表与暴击的逐目标趟（`BulletClass_Detonate 0x46920B`、`MapClass_DamageArea 0x489286`）。
- `sim/combat/fire_error.rs` 与武器侧门控：`Required`/`Disallowed` 的类型与组、计数、`CheckOnFirer`、`IgnoreFromSameSource`、`SameSourceOnly`、`Required.Any`/`Disallowed.Any`、`Required.Houses`/`Disallowed.Houses`（`TechnoClass_CanFire 0x6FC339`）。
- 表现层：色调块接入现有的受击色调通道；载体的 `ForceDecloak` 走原版隐形切换。

## 残留

- `LaserTrail.Type` 只保留原始键文本：VERA20K 还没有 LaserTrail 目录或尾迹所有者，因此不绘制尾迹。
- `AllowTransfer` 会被保留（`Nullable<bool>`，另有 `AllowTransfer.Convert`），但还没有转移点消费它。
- `Duration.ApplyFirepowerMult` 按读取器的存储方式把火力倍率折算进持续时间；`ArmorMultiplier` 折算到目标装甲上，与共享战斗属性所有者处理 Ares 附着的方式相同。
- 逐目标趟只在子弹引爆的普通伤害分支与 `DamageArea` 里运行；走特殊分支的弹头（伊万炸弹、精神控制、超时空、移动器……）会跳过其逐目标效果与前置绘制。
