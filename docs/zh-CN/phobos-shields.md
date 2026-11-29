---
layout: default
title: "可选的 Phobos 护罩"
lang: zh-CN
---

# 可选的 Phobos 护罩 <a id="optional-phobos-shields"></a>

[English](../phobos-shields.md) · **简体中文** · [Deutsch](../de/phobos-shields.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`构建以注册`[ShieldTypes]`，将技术与`ShieldType=`绑定，并读取弹头侧`Shield.*`覆盖。默认版本没有屏蔽状态，并且保持 gamemd 的接收器不变。

```ini
[ShieldTypes]
0=SOMESHIELDTYPE

[SOMESHIELDTYPE]                    ; ShieldType
Strength=0                          ; integer
InitialStrength=0                   ; integer, defaults to Strength
Armor=none                          ; ArmorType
InheritArmorFromTechno=false        ; boolean
InheritArmor.Allowed=               ; List of TechnoTypes
InheritArmor.Disallowed=            ; List of TechnoTypes
ApplyArmorMult=                     ; boolean, defaults to [CombatDamage] ShieldApplyArmorMult
Powered=false                       ; boolean
AbsorbPercent=1.0                   ; floating point value
PassPercent=0.0                     ; floating point value
AbsorbOverDamage=false              ; boolean
Respawn=0.0                         ; floating point value, percents or absolute
Respawn.Rate=0.0                    ; floating point value, ingame minutes
Respawn.RestartInCombat=true        ; boolean
Respawn.RestartInCombatDelay=0      ; integer, game frames
SelfHealing=0.0                     ; floating point value, percents or absolute
SelfHealing.Rate=0.0                ; floating point value, ingame minutes
SelfHealing.RestartInCombat=true    ; boolean
SelfHealing.RestartInCombatDelay=0  ; integer, game frames
ReceivedDamage.Minimum=-2147483648  ; integer
ReceivedDamage.Maximum=2147483647   ; integer
ImmuneToBerserk=false               ; boolean
Pips=-1,-1,-1                       ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Building=-1,-1,-1              ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Background=                    ; filename
Pips.Building.Empty=0               ; integer, PIPS.SHP frame
Pips.HideIfNoStrength=false         ; boolean

[SOMETECHNO]                        ; TechnoType
ShieldType=SOMESHIELDTYPE           ; ShieldType; none by default

[CombatDamage]
ShieldApplyArmorMult=false          ; boolean

[AudioVisual]
Shield.ConditionYellow=             ; floating point value, percents or absolute
Shield.ConditionRed=                ; floating point value, percents or absolute
Pips.Shield=-1,-1,-1                ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Shield.Building=-1,-1,-1       ; integer, PIPS.SHP frames Green,Yellow,Red
Pips.Shield.Background=PIPBRD.SHP   ; filename
Pips.Shield.Building.Empty=0        ; integer, PIPS.SHP frame

[SOMEWARHEAD]                       ; WarheadType
Shield.Penetrate=false              ; boolean
Shield.AffectTypes=                 ; List of ShieldTypes
Shield.Penetrate.Types=             ; List of ShieldTypes
Shield.AbsorbPercent=               ; floating point value
Shield.PassPercent=                 ; floating point value
Shield.ReceivedDamage.Minimum=      ; integer
Shield.ReceivedDamage.Maximum=      ; integer
Shield.ReceivedDamage.MinMultiplier=1.0 ; floating point value
Shield.ReceivedDamage.MaxMultiplier=1.0 ; floating point value
```

仅当绑定条目解析并且`Strength`大于零时，技术才会创建护盾；点从`min(InitialStrength, Strength)` 开始。

## 损害 <a id="damage"></a>

Phobos安装的钩子`0x701900+0x6`运行在`TechnoClass::ReceiveDamage`的入口处，并在gamemd的装甲分割（`src/Ext/Techno/Hooks.ReceiveDamage.cpp`）之前运行。 VERA 的阶段位于同一位置：`sim::shield::pre_receive_damage` 在 `combat::damage::receive_damage` 之前运行，并用其幸存的损坏代替接收器输入。

- 盾牌只有在有点数并且在线时才会吸收；扭曲的物体、零数据包、`Immune`/`TypeImmune` 目标和活动的铁幕/力盾保持命中不变。 VERA 没有 Ares `PenetratesIronCurtain` 阅读器，因此任何活动窗帘都会阻止吸收。
- `Shield.Penetrate=yes`（受`Shield.Penetrate.Types`约束）会传递整个命中，就像迷幻弹头一样，除非护盾类型设置了`ImmuneToBerserk=yes`。
- 护盾的伤害使用其自己的装甲：带有允许/禁止名称门的`InheritArmorFromTechno`，否则类型为`Armor=`。 `ApplyArmorMult` 首先除以技术的装甲乘数，就像原生 `GetCurrentArmorMultiplier` 路径一样，然后共享弹头内核应用衰减和护盾装甲的诗句。
- `AbsorbPercent`受到护盾的伤害； `PassPercent` 从健康状况中获取它，根据原始接收器值（而不是盾甲内核）进行测量。两个标志都使用这些系数和匹配的弹头覆盖。
- `ReceivedDamage.Minimum/Maximum`和弹头倍增器夹紧护盾包。
- 超过剩余点的数据包会破坏护盾。使用`AbsorbOverDamage`，盈余被丢弃；否则，超出点数的原始数据包份额将转换回技术损坏。
- 负面数据包可以治愈护盾，并在满点时停止，而不会影响生命值。
- 真正的伤害会通过`Respawn.RestartInCombat*`和`SelfHealing.RestartInCombat*`重新启动恢复计时器，无论护盾是否吸收了它。

## 屏蔽条 <a id="shield-bar"></a>

`ShieldClass::DrawShieldBar_Building`/`DrawShieldBar_Other` 安装在 `TechnoClass::DrawHealthBar`（`0x6F65D1` 建筑物、`0x6F683C` 移动设备）并在库存健康填充之前运行。 VERA 的 `ui_overlays` 发出相同的命令：

- 建筑物在顶部支架锚点处绘制`num_pips`屏蔽点减去`(6,3)`，步进`(-4,+2)`；填充的点使用屏蔽框架，其余的使用空框架（`Pips.Building.Empty`，默认`0`）。
- 移动设备在脚部左/上括号处绘制最多 17 个点（步兵为 8），步进 `+2` X。选定的对象还会在 `length+1` 处绘制盾牌 `PIPBRD.SHP` 背景（步兵为 `+length+1` 更多）。
- `Pips`/`Pips.Building`通过屏蔽条件阈值选择绿/黄/红PIPS.SHP帧； X 为 `-1` 的条目回落到 `[AudioVisual] Pips.Shield`/`Pips.Shield.Building`，然后是本机 16/5。
- `Pips.HideIfNoStrength` 抑制损坏的屏蔽条，并且填充计数在活动时被 `round(hp / Strength * length)` 钳位到 `[1,length]`，在离线时被钳位到 `0`。

自定义 `Pips.Background` 名称和每种类型的背景都会被解析，但绘制仍然使用库存 PIPBRD 条带；自定义背景加载保持打开状态。

## 恢复 <a id="recovery"></a>

`TechnoExt::OnEarlyUpdate -> ShieldClass::AI` 从`TechnoClass_AI @ 0x6F9E50+0x5` 运行。 VERA 的`sim::shield::tick` 在`sim::world::techno_ai` 类别的时间序言之后运行在同一边界。 Temporal-beam通过`ShieldClass::AI_Temporal`语义访问暂停恢复；正常恢复仅在对象可以恢复其 Techno AI 后运行。

对于破损的护盾，重生计时器会倒计时并恢复 `Respawn`（-1..=1 时 `Strength` 的百分比，否则为字面量）；对于损坏的防护罩，自我修复计时器与 `SelfHealing` 执行相同的操作。速率为 `* 900` 帧。 `Powered` 防护罩在建筑物断电时离线。离线或临时光束会暂停活动恢复计时器，从停止的地方恢复。当物体被固定时，超时空传送仪扭曲会抑制恢复，但它的倒计时会持续到扭曲恢复人工智能为止。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_shields.rs` — `[ShieldTypes]` 目录、全局变量和弹头覆盖读取。
- `rules/native_processing.rs` — 有序的每次读取，与其他扩展目录一起保留。
- `rules/ruleset.rs` — 不可变的投影、配置哈希和 `ShieldType=` 绑定。
- `sim/shield.rs` — 护盾点和恢复计时器的唯一所有者。
- `sim/combat/world_receiver.rs` / `receiver_call.rs` — 接收器前置级。
- `sim/world/world_spawn/construction.rs` — 在 techno 构造函数中创建。
- `app/presentation/ui_overlays.rs` — 屏蔽条命令； `render/selection_overlay.rs` 提供 PIPS/PIPBRD 帧。
- `app/presentation/lighting.rs` — SHP 体上的屏蔽 `Tint.Color`/`Tint.Intensity` 字和强度，构建绘图/动画和体素体，像 `ApplyCustomTintValues` 一样为观众提供，并由 `Tint.VisibleToHouses` 进行门控。

屏蔽状态被保存，在`phobos-shield-v1`下进行散列，并且保存记录构建能力。没有绑定条目的目录会使对象无屏蔽。

## 残差 <a id="residuals"></a>

该链拥有伤害、恢复、中断/重生状态、护盾栏和护盾色调。以下 Phobos 屏蔽行为尚未实现并保持开放状态：

- 自定义`Pips.Background`/每个类型背景名称：仅绘制库存 PIPBRD 条带。
- 类型缺少 `ShouldUseCellDrawer=` 的建筑槽动画在没有防护罩 `Tint.Intensity` 的情况下保持其单元格发光；它的颜色词仍然带有`Tint.Color`。
- `IsBrokenAndNonRespawning` 仅从屏蔽类型的 `Respawn=` 门控栏；无法读取可以覆盖它的弹头`Respawn`计时器修改器。
- 对盾牌的负面打击不会消除攻击者的寄生虫（`ShieldClass.cpp` `ParasiteEatingMe` 手臂）。
- `BreakAnim`、`HitAnim`、`HitFlash*`、`IdleAnim*`、`Respawn.Anim` 和 `BreakWeapon`/`Respawn.Weapon` 爆炸：不会产生动画或自火。
- `SelfHealing.EnabledBy` 和`AllowTransfer`/`AllowTransfer.Convert` 被读取但不被消耗。
- 类型转换/部署转移（`SyncShieldToAnother`、`ConvertCheck`）和弹头`Shield.Break`、`Shield.BreakAnim`、`Shield.BreakWeapon`、`Shield.HitAnim`、`Shield.SkipHitAnim`、`Shield.HitFlash`、`Shield.AttachTypes`/`RemoveTypes`效果未移植。
- Ares EMP 尚未使护盾离线（本地为`IsUnderEMP`）；只有建筑能量和曲速路径将其门禁。
- 目标/威胁中的盾甲替换（`CanBeTargeted`、`TechnoClass_ReplaceArmorWithShields``0x70CF39`/`0x6F7D31`/`0x6FCB64`/`0x708AEB`）未移植；收购和威胁仍然解读着技术本身的盔甲。

这些不会改变吸收/恢复的点；它们改变了盾牌的外观、声音以及对类型变化的反应。
