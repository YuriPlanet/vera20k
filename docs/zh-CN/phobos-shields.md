---
layout: default
title: "可选的 Phobos 护盾"
lang: zh-CN
---

# 可选的 Phobos 护盾

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建后，会注册 `[ShieldTypes]`，允许科技对象用 `ShieldType=` 绑定，并读取弹头侧的 `Shield.*` 覆盖。默认构建没有护盾状态，gamemd 的接收器保持原样。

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

## 护盾条

`ShieldClass::DrawShieldBar_Building`/`DrawShieldBar_Other` 装在 `TechnoClass::DrawHealthBar`（`0x6F65D1` 建筑、`0x6F683C` 机动单位）上，并在原版生命填充之前运行。VERA 的 `ui_overlays` 发出同样的命令：

- 建筑在顶部选择框锚点处绘制 `num_pips` 个护盾格，起点减去 `(6,3)`，步进 `(-4,+2)`；填充格用护盾帧，其余用空格帧（`Pips.Building.Empty`，默认 `0`）。
- 机动单位在 Foot 左/上选择框处绘制最多 17 格（步兵 8 格），X 步进 `+2`。被选中的对象还会在 `length+1` 处绘制护盾 `PIPBRD.SHP` 背景（步兵再多 `+length+1`）。
- `Pips`/`Pips.Building` 按护盾状态阈值选择绿/黄/红 PIPS.SHP 帧；某项的 X 为 `-1` 时回退到 `[AudioVisual] Pips.Shield`/`Pips.Shield.Building`，再回退到原生 16/5。
- `Pips.HideIfNoStrength` 会隐藏已破护盾的条；填充数量为 `round(hp / Strength * length)`，在线时钳制到 `[1,length]`，离线时为 `0`。

自定义 `Pips.Background` 名称与逐类型背景会被解析，但绘制仍用原版 PIPBRD 条带；自定义背景加载仍未实现。

## 恢复

`TechnoExt::OnEarlyUpdate -> ShieldClass::AI` 从 `TechnoClass_AI @ 0x6F9E50+0x5` 运行。VERA 的 `sim::shield::tick` 在 `sim::world::techno_ai` 中该类别的时间序言之后、同一边界运行。时间光束的访问按 `ShieldClass::AI_Temporal` 语义暂停恢复；正常恢复只在对象能继续其 Techno AI 之后运行。

护盾已破时，重生计时器倒计时并恢复 `Respawn`（在 -1..=1 区间内按 `Strength` 的百分比，否则按字面值）；护盾受损时，自愈计时器对 `SelfHealing` 做同样的事。速率乘 `900` 帧。`Powered` 护盾在其建筑断电时离线。离线或时间光束会暂停活动恢复计时器，并从暂停处继续。超时空传送仪的跃迁在对象被定住期间抑制恢复，但倒计时照常走，直到跃入并恢复 AI。

## VERA20K 的归属

- `rules/phobos_shields.rs` —— `[ShieldTypes]` 目录、全局项与弹头覆盖读取。
- `rules/native_processing.rs` —— 按趟有序读取，与其他扩展目录一起保留。
- `rules/ruleset.rs` —— 不可变投影、配置哈希与 `ShieldType=` 绑定。
- `sim/shield.rs` —— 护盾点数与恢复计时器的唯一所有者。
- `sim/combat/world_receiver.rs` / `receiver_call.rs` —— 接收器前置阶段。
- `sim/world/world_spawn/construction.rs` —— 在科技对象构造函数中创建。
- `app/presentation/ui_overlays.rs` —— 护盾条命令；`render/selection_overlay.rs` 提供 PIPS/PIPBRD 帧。
- `app/presentation/lighting.rs` —— SHP 主体上的护盾 `Tint.Color` 色字与 `Tint.Intensity` 强度、建筑绘制/动画与体素主体；按 `ApplyCustomTintValues` 的方式为观看者分桶，并由 `Tint.VisibleToHouses` 把关。

护盾状态会存档，在 `phobos-shield-v1` 下参与哈希，存档还会记录构建能力。目录里没有绑定条目时，对象就没有护盾。

## 残留

这条链负责伤害、恢复、击破/重生状态、护盾条与护盾着色。以下 Phobos 护盾行为尚未实现，仍待完成：

- 自定义 `Pips.Background`/逐类型背景名：只绘制原版 PIPBRD 条带。
- 类型缺少 `ShouldUseCellDrawer=` 的建筑槽位动画，其单元格光照没有护盾 `Tint.Intensity`；颜色字仍带 `Tint.Color`。
- `IsBrokenAndNonRespawning` 只按护盾类型的 `Respawn=` 决定是否显示条；可覆盖它的弹头 `Respawn` 计时修正未被读取。
- 护盾受到负伤害时不会移除攻击者的寄生体（`ShieldClass.cpp` 的 `ParasiteEatingMe` 分支）。
- `BreakAnim`、`HitAnim`、`HitFlash*`、`IdleAnim*`、`Respawn.Anim` 与 `BreakWeapon`/`Respawn.Weapon` 引爆：不会生成动画或自射。
- `SelfHealing.EnabledBy` 与 `AllowTransfer`/`AllowTransfer.Convert` 会被读取但不被消费。
- 类型转换/部署转移（`SyncShieldToAnother`、`ConvertCheck`），以及弹头的 `Shield.Break`、`Shield.BreakAnim`、`Shield.BreakWeapon`、`Shield.HitAnim`、`Shield.SkipHitAnim`、`Shield.HitFlash`、`Shield.AttachTypes`/`RemoveTypes` 效果均未移植。
- Ares EMP 还不会让护盾离线（原生为 `IsUnderEMP`）；目前只有建筑电力与跃迁路径会关掉它。
- 目标选择/威胁评估中的护盾装甲替换（`CanBeTargeted`、`TechnoClass_ReplaceArmorWithShields`，`0x70CF39`/`0x6F7D31`/`0x6FCB64`/`0x708AEB`）未移植；获取目标与威胁评估仍读取科技对象自身的装甲。

这些都不改变吸收/恢复的点数；它们改变的是护盾的外观、声音以及对类型变化的反应。
