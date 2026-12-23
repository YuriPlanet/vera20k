---
layout: default
title: "可选的 Phobos 护盾"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 护盾

该功能存在于每个构建。只要规则、模式或地图含有 `[ShieldTypes]` 条目、科技对象的 `ShieldType=` 或其他护盾键，本局就会启用它；Phobos 关闭时，`ShieldType=` 解析为没有护盾，也不会创建护盾状态。

```ini
[ShieldTypes]
0=SOMESHIELDTYPE

[SOMESHIELDTYPE]                    ; ShieldType
Strength=0                          ; 整数
InitialStrength=0                   ; 整数，默认取 Strength
Armor=none                          ; ArmorType
InheritArmorFromTechno=false        ; 布尔
InheritArmor.Allowed=               ; TechnoType 列表
InheritArmor.Disallowed=            ; TechnoType 列表
ApplyArmorMult=                     ; 布尔，默认取 [CombatDamage] ShieldApplyArmorMult
Powered=false                       ; 布尔
AbsorbPercent=1.0                   ; 浮点数
PassPercent=0.0                     ; 浮点数
AbsorbOverDamage=false              ; 布尔
Respawn=0.0                         ; 浮点数，百分比或绝对值
Respawn.Rate=0.0                    ; 浮点数，游戏内分钟
Respawn.RestartInCombat=true        ; 布尔
Respawn.RestartInCombatDelay=0      ; 整数，游戏帧
SelfHealing=0.0                     ; 浮点数，百分比或绝对值
SelfHealing.Rate=0.0                ; 浮点数，游戏内分钟
SelfHealing.RestartInCombat=true    ; 布尔
SelfHealing.RestartInCombatDelay=0  ; 整数，游戏帧
SelfHealing.EnabledBy=              ; BuildingType 列表
AllowTransfer=true                  ; 布尔，默认为已附着
AllowTransfer.Convert=              ; 布尔，回退到 AllowTransfer
ReceivedDamage.Minimum=-2147483648  ; 整数
ReceivedDamage.Maximum=2147483647   ; 整数
ImmuneToBerserk=false               ; 布尔
Pips=-1,-1,-1                       ; 整数，PIPS.SHP 帧 绿、黄、红
Pips.Building=-1,-1,-1              ; 整数，PIPS.SHP 帧 绿、黄、红
Pips.Background=                    ; 文件名
Pips.Building.Empty=0               ; 整数，PIPS.SHP 帧
Pips.HideIfNoStrength=false         ; 布尔

[SOMETECHNO]                        ; TechnoType
ShieldType=SOMESHIELDTYPE           ; ShieldType；默认 none

[CombatDamage]
ShieldApplyArmorMult=false          ; 布尔

[AudioVisual]
Shield.ConditionYellow=             ; 浮点数，百分比或绝对值
Shield.ConditionRed=                ; 浮点数，百分比或绝对值
Pips.Shield=-1,-1,-1                ; 整数，PIPS.SHP 帧 绿、黄、红
Pips.Shield.Building=-1,-1,-1       ; 整数，PIPS.SHP 帧 绿、黄、红
Pips.Shield.Background=PIPBRD.SHP   ; 文件名
Pips.Shield.Building.Empty=0        ; 整数，PIPS.SHP 帧

[SOMEWARHEAD]                       ; WarheadType
Shield.Penetrate=false              ; 布尔
Shield.AffectTypes=                 ; ShieldType 列表
Shield.Penetrate.Types=             ; ShieldType 列表
Shield.AbsorbPercent=               ; 浮点数
Shield.PassPercent=                 ; 浮点数
Shield.ReceivedDamage.Minimum=      ; 整数
Shield.ReceivedDamage.Maximum=      ; 整数
Shield.ReceivedDamage.MinMultiplier=1.0 ; 浮点数
Shield.ReceivedDamage.MaxMultiplier=1.0 ; 浮点数
```

只有绑定条目能解析且 `Strength` 大于零时，科技对象才会创建护盾；点数从 `min(InitialStrength, Strength)` 起算。

## 伤害

Phobos 安装的钩子 `0x701900+0x6` 在 `TechnoClass::ReceiveDamage` 入口处运行，排在 gamemd 的装甲除法之前（`src/Ext/Techno/Hooks.ReceiveDamage.cpp`）。VERA 的阶段在同一位置：`sim::shield::pre_receive_damage` 先于 `combat::damage::receive_damage` 运行，并用自己存活的伤害替换接收器输入。

- 护盾只有在有点数且在线时才吸收；被超时空移出的对象、零伤害包、`Immune`/`TypeImmune` 目标，以及生效中的铁幕/力场护盾都让命中保持原样。VERA 没有 Ares `PenetratesIronCurtain` 的读取器，所以任何生效中的铁幕都会挡住吸收。
- `Shield.Penetrate=yes`（受 `Shield.Penetrate.Types` 约束）让整次命中穿透；迷幻弹头也一样，除非护盾类型设了 `ImmuneToBerserk=yes`。
- 护盾伤害使用它自己的装甲：`InheritArmorFromTechno` 配允许/禁止名单门，否则用类型的 `Armor=`。`ApplyArmorMult` 先除以科技对象的装甲乘数，与原生 `GetCurrentArmorMultiplier` 路径一致，然后由共享弹头内核施加衰减与护盾装甲的 Verses。
- `AbsorbPercent` 的伤害由护盾承担；`PassPercent` 的伤害由生命承担，按原始接收值计量（不经过护盾装甲内核）。两种符号都用这些系数与对应的弹头覆盖。
- `ReceivedDamage.Minimum/Maximum` 与弹头乘数会钳制护盾伤害包。
- 超过剩余点数的伤害包会击破护盾。设了 `AbsorbOverDamage` 时多余部分直接丢弃；否则超出点数的原始份额会折算回科技对象伤害。
- 负伤害包会治疗护盾，满点时停止，不会漏进生命值。
- 真实伤害会经 `Respawn.RestartInCombat*` 与 `SelfHealing.RestartInCombat*` 重启恢复计时器，无论护盾是否吸收了它。
- 未能击破护盾的命中会播放 `HitAnim`（弹头 `Shield.HitAnim` 优先，否则类型的），并在类型与弹头都设了 `HitFlash` 时按护盾伤害的两倍发出聚光灯，使用类型的 `HitFlash.Red/Green/Blue/Black` 通道掩码。`Black=yes` 关闭全部三个颜色通道；其余通道为 `no` 时关闭对应通道。击破会播放 `BreakAnim`/`Shield.BreakAnim`，并向护盾所有者发射 `BreakWeapon`/`Shield.BreakWeapon`。

## 护盾条

`ShieldClass::DrawShieldBar_Building`/`DrawShieldBar_Other` 装在 `TechnoClass::DrawHealthBar`（`0x6F65D1` 建筑、`0x6F683C` 机动单位）上，并在原版生命填充之前运行。VERA 的 `ui_overlays` 发出同样的命令：

- 建筑在顶部选择框锚点处绘制 `num_pips` 个护盾格，起点减去 `(6,3)`，步进 `(-4,+2)`；填充格用护盾帧，其余用空格帧（`Pips.Building.Empty`，默认 `0`）。
- 机动单位在 Foot 左/上选择框处绘制最多 17 格（步兵 8 格），X 步进 `+2`。被选中的对象还会在 `length+1` 处绘制护盾 `PIPBRD.SHP` 背景（步兵再多 `+length+1`）。
- `Pips`/`Pips.Building` 按护盾状态阈值选择绿/黄/红 PIPS.SHP 帧；某项的 X 为 `-1` 时回退到 `[AudioVisual] Pips.Shield`/`Pips.Shield.Building`，再回退到原生 16/5。
- `Pips.HideIfNoStrength` 会隐藏已破护盾的条；填充数量为 `round(hp / Strength * length)`，在线时钳制到 `[1,length]`，离线时为 `0`。

自定义 `Pips.Background`、逐类型背景与 `Pips.Building.Empty` 会在对局载入时加载并由护盾条绘制；缺少条带时回退到原版 PIPBRD 帧并给出警告。

## 恢复

`TechnoExt::OnEarlyUpdate -> ShieldClass::AI` 从 `TechnoClass_AI @ 0x6F9E50+0x5` 运行。VERA 的 `sim::shield::tick` 在 `sim::world::techno_ai` 中该类别的时间序言之后、同一边界运行。时间光束的访问按 `ShieldClass::AI_Temporal` 语义暂停恢复；正常恢复只在对象能继续其 Techno AI 之后运行。

护盾已破时，重生计时器倒计时并恢复 `Respawn`（在 -1..=1 区间内按 `Strength` 的百分比，否则按字面值）；护盾受损时，自愈计时器对 `SelfHealing` 做同样的事。速率乘 `900` 帧。`Powered` 护盾在其建筑断电时离线。离线或时间光束会暂停活动恢复计时器，并从暂停处继续。超时空传送仪的跃迁在对象被定住期间抑制恢复，但倒计时照常走，直到跃入并恢复 AI。

`Powered` 护盾在科技对象被停用或受到 Ares EMP 时也会离线（`IsUnderEMP`），与 `ShieldClass::OnlineCheck` 一致。

`IdleAnim` 让一个附着动画在护盾在线且有点数时持续存在。其 `Damageable` 槽位为 `IdleAnim`、`IdleAnim.ConditionYellow` 和 `IdleAnim.ConditionRed`；当科技对象自身处于黄色生命带时，`IdleAnimDamaged` 及其两个条件覆盖会取代它们。红色优先于黄色，未设的覆盖回退到基础条目，选择使用护盾自己的生命比例。选中的条目变化时（跨黄带、受伤、恢复）会重建动画，`RemainingIterations` 为 `0xFF`。`IdleAnim.OfflineAction` 与 `IdleAnim.TemporalAction` 接受 `none`、`hides`、`temporal`、`paused` 或 `pausedtemporal`（默认 `hides`）：`hides` 移除动画，`paused` 暂停，`temporal` 执行时间附着暂停。恢复供电会清除两种状态。

## 类型转换

同一对象换型时会运行 `ShieldClass::ConvertCheck`。旧类型允许 `AllowTransfer.Convert`（未设时回退到 `AllowTransfer.Get(Attached)`）时，护盾连同点数、类型与计时器原样保留；否则若目标有 `ShieldType=` 条目，护盾改用该条目，按两个 `Strength` 缩放点数，并重算或重启恢复计时器。目标没有护盾条目时，旧护盾会暂存到对象上且不恢复；之后转换为带护盾的类型时按同一 `AllowTransfer.Convert` 规则恢复（回到原类型时保留原点数与类型，目标为不同护盾类型时按该规则保留或改型缩放）。`Shield.AttachTypes` 附加的护盾 `Attached` 为真，自带 `ShieldType=` 生成的护盾为假，这也是 `AllowTransfer` 的默认答案。

`DeploysInto` 与 `UndeploysInto` 还会运行 `ShieldClass::SyncShieldToAnother`。接收的车辆或建筑若有护盾条目，会取得源护盾的类型与完整状态，再由 `AllowTransfer` 决定保留源类型，还是按上面的规则改用目标自己的 `ShieldType`（判定使用接收方原有护盾的 `Attached` 标志，接收方原本没有护盾时为假；转换完成后才复制源护盾的 `Attached`）；接收方没有护盾条目时会暂存源护盾，直到之后的转换将其恢复。源建筑会丢掉护盾；源车辆随后立即被反初始化。

## 目标与威胁

`TechnoClass_ReplaceArmorWithShields` 安装在四个调用点：`TechnoClass_EvalThreatRating`（`0x70CF39`）、`CanAutoTargetObject`（`0x6F7D31`）、`CanFire`（`0x6FCB64`）和 `ShouldRetaliate`（`0x708AEB`）。当护盾 `IsActive` 且候选弹头不满足 `CanBePenetrated` 时，这些调用点使用目标的护盾装甲；否则沿用科技对象自身的装甲。VERA 在最大威胁评分、被动获取、自动索敌交战、反击，以及 `CanFire` 的主/副 `Verses` 选择中应用同一替换。

负伤害武器在 `GetFireError`、光标动作和最大威胁选目标时，若目标本身满血但拥有运作中且未满的护盾，且所选弹头无法穿透该护盾，则把目标视为可治疗／维修。`Shield.Penetrate`（以及命中的 `Shield.Penetrate.Types`）会跳过护盾血量判定，只按单位自身血量判断。

## VERA20K 的归属

- `rules/phobos_shields.rs` —— `[ShieldTypes]` 目录、全局项与弹头覆盖读取。
- `rules/native_processing.rs` —— 按趟有序读取，与其他扩展目录一起保留。
- `rules/ruleset.rs` —— 不可变投影、配置哈希与 `ShieldType=` 绑定。
- `sim/shield.rs` —— 护盾点数与恢复计时器的唯一所有者。
- `sim/combat/world_receiver.rs` / `receiver_call.rs` —— 接收器前置阶段。
- `sim/world/world_spawn/construction.rs` —— 在科技对象构造函数中创建。
- `app/presentation/ui_overlays.rs` —— 护盾条命令；`render/selection_overlay.rs` 提供 PIPS/PIPBRD 帧。
- `app/presentation/lighting.rs` —— SHP 主体上的护盾 `Tint.Color` 色字与 `Tint.Intensity` 强度、建筑绘制/动画与体素主体；按 `ApplyCustomTintValues` 的方式为观看者分桶，并由 `Tint.VisibleToHouses` 把关。

护盾状态会存档，活动护盾在 `phobos-shield-v1`、暂存护盾在 `phobos-shield-saved-v1` 下参与哈希，存档还会记录构建能力。目录里没有绑定条目时，对象就没有护盾。

## 残留

这条链负责伤害、恢复、击破/重生状态、护盾条、护盾着色、击破/命中/重生动画与武器、常驻动画、弹头 `Shield.*` 修正、类型转换与部署转移。以下部分仍未实现：

- `IdleAnim.DetachOnCloak`：VERA 的 `AnimType` 不读取该标志，因此隐身对象会保留常驻动画，而 Phobos 会移除它。
- `AreAnimsHidden` 在 VERA 中没有生产者，暂时没有外部状态能隐藏常驻动画。
- `SyncShieldToAnother` 会转移护盾状态，但目标在下一次护盾访问时重新生成常驻动画，而不是把源对象的 `AnimClass` 指针一起搬过去。目的地原本已有护盾时，其 `AnimClass` 会被直接丢弃，不执行 `KillAnim`；源建筑经 `clear_source_building_shield` 丢弃护盾时也有同样缺口。
- `ShieldBroken`：护盾吸收伤害并返回非负剩余伤害后，VERA 不会派发 Phobos 的 attached-tag `TriggerEvent::ShieldBroken`，监听该击破事件的触发器不会触发。
- `ResponseAttack`/`Nonprovocative`：护盾完全吸收伤害（`Shield.PassPercent=0`）时，VERA 不会像 Phobos 那样发出建筑受袭或矿车受袭的雷达/EVA 提示，`Nonprovocative` 也未读取。

负伤害移除寄生体已由 VERA 上游覆盖：`FootClass::ReceiveDamage` 前缀在任何负伤害包进入护盾阶段之前就移除寄生体，因此 Phobos 的 `ParasiteEatingMe` 分支不会产生第二次移除。

这些都不改变吸收/恢复的点数；它们改变护盾的外观，以及目标检查读取哪一套装甲。
