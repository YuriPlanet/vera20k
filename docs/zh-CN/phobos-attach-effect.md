---
layout: default
title: "可选的 Phobos AttachEffect"
lang: zh-CN
---

# 可选的 Phobos AttachEffect

该功能编译进所有构建，但只有游戏的 Phobos 开关打开时才会注册 `[AttachEffectTypes]`、从弹头、武器与 TechnoType 附加这些效果，并读取每个效果携带的属性、武器、色调、丢弃与暴击块：`[VERA] Phobos=` 或选项设置、`[General] Phobos=`，或已加载规则中的任意 Phobos 专属键（见 [Phobos](phobos.md)）。使用零售数据时开关关闭，游戏里没有附加向量、实例生命周期或武器触发，行为与 `gamemd.exe` 一致。

```ini
[AttachEffectTypes]
1=EXAMPLEBUFF

[EXAMPLEBUFF]                       ; AttachEffectType
Duration=0                          ; 游戏帧；负数为无限
Duration.ApplyFirepowerMult=no      ; 调用者火力折算进刷新后的 Duration
Duration.ApplyArmorMultOnTarget=no  ; 目标护甲除入刷新后的 Duration
Cumulative=no                       ; 同类型实例叠加
Cumulative.MaxCount=0               ; 0 = 不限
Powered=no                          ; 载体断电时暂停该效果
Cloakable=no                        ; 载体获得隐形能力
ForceDecloak=no                     ; 附着时解除载体隐形
Unkillable=no                       ; 钳制致命伤害；载体存活
PenetratesIronCurtain=no
AllowTransfer=                      ; 类型转换时保留效果；类型自带的默认 no，其他来源默认 yes
AllowTransfer.Convert=              ; 类型转换时覆盖 AllowTransfer
Animation=                          ; 在载体上显示的 AnimType
Animation.ResetOnReapply=no         ; 刷新时销毁并重建 AnimClass
Animation.TemporalAction=none       ; none/hides/temporal/paused/pausedtemporal
CumulativeAnimations=               ; 按附着顺序对应层数
CumulativeAnimations.RestartOnChange=yes ; no 时原地改类型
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
DisableWeapons=no                   ; 效果生效时返回 Rearm
AffectsTarget=All                   ; All/None/Infantry/Units/Aircraft/Buildings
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
ExpireWeapon.UseInvokerAsOwner=no   ; 活 invoker 的当前所有者，否则回退 InvokerHouse
RevengeWeapon=                      ; 对造成伤害的开火者反击的 WeaponType
RevengeWeapon.AffectsHouse=         ; 所有者/盟友/敌人/中立标志
RevengeWeapon.UseInvokerAsOwner=no  ; 先判活 invoker 当前所有者，再回退 InvokerHouse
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
OpenTopped.CheckTransportDisableWeapons= ; 未设置时继承 [General]
OpenTopped.UseTransportRangeModifiers=   ; 未设置时继承 [General]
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

`OpenTopped.CheckTransportDisableWeapons=yes` 让开顶运输载具内的乘员在运输载具武器被禁用时以 `OutOfRange` 拒绝开火（来源包括生效中的 `DisableWeapons` 效果、Wasm 模块修正或 Ares 计时器）。TechnoType 自己的键覆盖 `[General] OpenTopped.CheckTransportDisableWeapons`。

弹头在引爆时附加效果：

```ini
EXAMPLEWH
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=
AttachEffect.InitialDelays=          ; 按列表位置的首次延迟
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

武器开火时附加效果（`TechnoClass_FireAt_BeforeTruelyFire`）：

```ini
[SOMEWEAPON]
AttachEffect.AttachTypes=EXAMPLEBUFF
AttachEffect.DurationOverrides=      ; 按列表位置的 Duration 覆盖
AttachEffect.InitialDelays=          ; 按列表位置的首次延迟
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

时长因子读取既有的战斗阶段。每个类型键都是 Phobos nullable：缺省时使用全局原版值。这些阶段服从 `[General] Phobos=`，`no` 时即使键存在也不会应用。

```ini
[CombatDamage]
OpenTransport.DamageMultiplier=1.0   ; 乘客自身阶段的全局值
[BFRT]
OpenTopped.DamageMultiplier=         ; 运输载具的开顶阶段
[E1]
OpenTransport.DamageMultiplier=       ; 乘客自身阶段
[BARRACKS]
OccupyDamageMultiplier=              ; 可驻军建筑的驻军阶段
[BUNKER]
BunkerDamageMultiplier=              ; 坦克地堡阶段
```

`OccupyDamageMultiplier` 与 `BunkerDamageMultiplier` 是 `BuildingTypeExt` 的键：VERA20K 只从 `[BuildingTypes]` 段读取，因此 Vehicle/Infantry/Aircraft 段里的同名键既不会继承该值，也不会打开 Phobos。

同一套 `BuildingTypeExt` 可空规则也覆盖战斗阶段的射速除数与坦克碉堡的开关音效：

```ini
[CombatDamage]
OccupyROFMultiplier=1.0              ; 驻军射速除数的全局值
BunkerROFMultiplier=1.0              ; 坦克碉堡射速除数的全局值
[AudioVisual]
BunkerWallsUpSound=                  ; 进入音效的全局值
BunkerWallsDownSound=                ; 离开音效的全局值
[BARRACKS]
OccupyROFMultiplier=                 ; 缺省继承 [CombatDamage]
[BUNKER]
BunkerROFMultMultiplier=             ; Phobos 的拼写；缺省继承 [CombatDamage]
BunkerWallsUpSound=                  ; 缺省继承 [AudioVisual]
BunkerWallsDownSound=                ; 缺省继承 [AudioVisual]
```

`BunkerROFMultMultiplier` 沿用 Phobos 中重复的 `Mult` 拼写，只对建筑生效。省略音效键时使用全局音效。如果音效表里没有同名条目，`none` 和 `<none>` 表示静音。其他无法识别的名称（包括 `<default>`）会保留之前的设置。四个键都受 `[General] Phobos=` 控制。

## VERA20K 的归属

- `rules/attach_effect.rs`：`[AttachEffectTypes]` 目录（`AttachEffectTypeClass`，一个 `Enumerable`；每个条目在每次到达的规则趟里重读自己的段，缺键时保留上一次的值）。
- `rules/phobos_crit.rs` 与 `sim/combat/crit.rs`：`Crit.*` 块与逐目标弹头那一趟；见[暴击](phobos-critical-hit.md)。
- `rules/warhead_type.rs`、`rules/weapon_type.rs` 与 `rules/object_type.rs`：上面弹头侧、武器侧与 TechnoType 侧的 `AttachEffect.*` 列表，以及 `OpenTopped.CheckTransportDisableWeapons`。
- `sim/attach_effect.rs`：单个实例的计时状态与逐帧 AI 遍历——初始延迟、重建延迟、持续时间刷新、持续时间推进，以及每个效果显示的动画（`AttachEffectClass::AI`）。
- `sim/attach_effect/combat.rs`：弹头引爆与武器开火共用同一个 `AttachEffectAttachInfo` 趟；`sim/combat/world_fire.rs` 在 `FireAt_BeforeTruelyFire` 调用武器趟。
- `sim/combat/world_fire.rs` 与 `sim/combat/rof.rs`：驻军与坦克碉堡的伤害、射速阶段读取建筑类型的可空值，并回退到 `[CombatDamage]`。
- `sim/docking/bunker_link.rs`：坦克碉堡的进入/离开音效读取建筑类型的音效，并回退到 `[AudioVisual]`。
- `sim/game_entity/attach_effect.rs`：载体侧的附加入口（`CreateAndAttach` 门、叠加计数、来源阵营）。
- `sim/combat/world_receiver.rs`：伤害时的分支——死亡时的到期/复仇武器（`0x702050`）、伤害反射，以及在原生范围伤害之前运行 AttachEffect 列表与暴击的逐目标趟（`BulletClass_Detonate 0x46920B`、`MapClass_DamageArea 0x489286`）。
- `sim/combat/fire_error.rs` 与武器侧门控：`Required`/`Disallowed` 的类型与组、计数、`CheckOnFirer`、`IgnoreFromSameSource`、`SameSourceOnly`、`Required.Any`/`Disallowed.Any`、`Required.Houses`/`Disallowed.Houses`（`TechnoClass_CanFire 0x6FC339`）；`DisableWeapons` 返回 Rearm（`0x6FC0C5`），`OpenTopped.CheckTransportDisableWeapons` 在 T32/T33 之后、T34 之前返回 OutOfRange（`0x6FC5C7`）。
- 表现层：色调块接入现有的受击色调通道；载体的 `ForceDecloak` 走原版隐形切换。
- `sim/world/fly_process.rs`：战机的速度。与 Phobos（`0x4CDA78`）一致，`SpeedMultiplier`、阵营速度加成、加速箱和带 `FASTER` 的军衔对战机同样生效。加速箱只有在 Ares 也开启时才会给战机倍率；原版把战机排除在外。

开启 `ApplyPerTargetEffectsOnDetonate=yes` 后，精神控制等特殊弹头会先逐个施加效果，再执行主要作用。`CellSpread` 大于零时，范围内的每个地面和空中目标只检查一次。

## 残留

- `LaserTrail.Type` 只保留原始键文本：VERA20K 还没有 LaserTrail 目录或尾迹所有者，因此不绘制尾迹。
- `AllowTransfer` 和 `AllowTransfer.Convert` 只作用于类型转换：旧类型自带的效果会移除，除非该键要求保留，或新类型也附加它；其他来源的效果会保留，除非该键或 `AffectTypes`/`IgnoreTypes`/`AffectsTarget` 排除了新类型；随后附加新类型的 `AttachEffect.AttachTypes` 列表。效果还不会从一个单位转移到另一个单位。
- `Duration.ApplyFirepowerMult` 与 `Duration.ApplyArmorMultOnTarget` 会把调用者当前火力与目标当前护甲折算进 `RefreshDuration`（包括覆盖 Duration）。刷新后的动画遵循 `Animation.ResetOnReapply`；被超时空冻结的目标在其 temporal 趟应用 `Animation.TemporalAction`；`CumulativeAnimations.RestartOnChange=no` 的累积列表会原地修改现有 AnimClass 的类型，并保留穿过 `End` 的百分比。`DiscardOn.OwnerChange.IgnoreRevertOnExit` 读取运输卸载回退闩锁；乘客离开运输载具时，`Passengers.SyncOwner` 在恢复原所属期间持有该闩锁。
- 时长护甲因子现在折入实体护甲、所属国家的类别护甲、无条件附着护甲与 STRONGER 等级；构造时还会把新类型自身非受限的 `ArmorMultiplier` 乘进该除数，重挂载时本次 `DurationOverrides` 覆盖值生效。受限附着的护甲分支（按弹头与来源阵营逐个抽取机会）仍未建模。火力因子现在折入驻军建筑、地堡与按类型开顶/运输阶段及其全局默认。
