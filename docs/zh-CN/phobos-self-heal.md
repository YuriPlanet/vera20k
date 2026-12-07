---
layout: default
title: "Phobos 建筑提供的自愈"
lang: zh-CN
---

# Phobos 建筑提供的自愈

本功能存在于所有构建中。只要规则、模式或地图中出现下列任一键，或者
`[General] Phobos=yes` 打开 Phobos，游戏就会启用它；Phobos 关闭时，医院与
机械工厂的原版计数按 gamemd 的方式治疗。相关键用于限制和共享这些计数、
选择 TechnoType 获得的治疗臂，以及选择为它绘制的 pip。

```ini
[General]                                  ; rulesmd.ini
InfantryGainSelfHealCap=                   ; 整数，未设置表示不设上限
UnitsGainSelfHealCap=                      ; 整数，未设置表示不设上限
GainSelfHealAllowMultiplayPassive=true     ; 布尔值，默认 true
GainSelfHealFromPlayerControl=false        ; 布尔值，默认 false
GainSelfHealFromAllies=false               ; 布尔值，默认 false

[AudioVisual]                              ; rulesmd.ini
Pips.SelfHeal.Infantry=13,20               ; PIPS.SHP 帧，步兵臂/载具臂
Pips.SelfHeal.Units=13,20                  ; PIPS.SHP 帧，步兵臂/载具臂
Pips.SelfHeal.Buildings=13,20              ; PIPS.SHP 帧，步兵臂/载具臂
Pips.SelfHeal.Infantry.Offset=25,-35       ; 像素，默认 25,-35
Pips.SelfHeal.Units.Offset=33,-32          ; 像素，默认 33,-32
Pips.SelfHeal.Buildings.Offset=15,10       ; 像素，默认 15,10

[SOMETECHNO]                               ; TechnoType
SelfHealGainType=                          ; noheal|infantry|units，可空
```

上限是可空值：未设置时保留原版无上限的求和；设置后按
`max(value, 1)` 使用，因此 `0` 和负数仍允许一次治疗。每加入一个贡献建筑后
检查上限，与 Phobos 的提前退出一致；上限不改变哪些建筑被登记，只改变
受益者实际获得的数量。

## 计数与共享

原版计数是 `HouseClass+0x164`（`InfantryGainSelfHeal`）和
`+0x168`（`UnitsGainSelfHeal`）。建筑放置时加入自身键的整数值，所以两座
`InfantryGainSelfHeal=2` 的医院贡献 4，而不是 2。Phobos 先取受益房屋的
计数，再在共享开关允许时累加其他房屋的计数。房屋按原版注册顺序遍历。

- `GainSelfHealAllowMultiplayPassive` 只限制**受益者**房屋。为 false 时，
  `MultiplayPassive=yes` 的所属方既不治疗也不绘制 pip。被动房屋仍可在共享
  开关允许时向非被动所属方贡献建筑。
- `GainSelfHealFromPlayerControl` 仅在战役中生效。它允许所有
  `PlayerControl=yes` 或 `IsHumanPlayer` 的房屋之间共享建筑。
- `GainSelfHealFromAllies` 允许盟友贡献。判定是
  `贡献者.IsAlliedWith(受益者)`，不是反向。战役中会从该臂排除
  `PlayerControl=yes` 或 `IsHumanPlayer` 的房屋，交由玩家控制开关处理；
  多人模式不排除。

两个开关相互独立。同时打开时，战役中玩家控制的房屋走第一个开关，盟友的
非玩家房屋走第二个；同时被两者接纳的房屋只计一次。

## `SelfHealGainType`

未设置时保留原版职业默认：

| 类型 | 治疗臂 |
| --- | --- |
| 步兵 | `infantry` |
| `Organic=yes` 的载具 | `infantry` |
| 其他载具 | `units` |
| 飞行器 | 无 |
| 建筑 | 无 |

显式值优先于默认：`infantry` 和 `units` 选择对应的房屋计数，`noheal`
两者都拒绝。显式治疗臂可以让默认无治疗的职业获得治疗，包括飞行器和
建筑。与 Phobos 的 `Nullable` 一样，`<default>`、`none` 和 `<none>` 会
清除覆盖；空值保留当前值，因为 Phobos 的 INI 读取器根本不会看到它。

周期脉冲仍使用原版 `SelfHealInfantryFrames` / `SelfHealUnitFrames` 和
`SelfHealInfantryAmount` / `SelfHealUnitAmount`，乘以贡献计数并限制在
缺失生命值内。Phobos 的 hook（`TechnoClass_AI_SelfHealGain`，`0x6FA793`，
跳过原版代码到 `0x6FA941`）用这一个脉冲替换两个原版臂；VERA 在
`RuleSet::phobos()` 打开时采用相同结构。

## Pip

当受益者本人或任一被允许的贡献房屋拥有**正数**计数时绘制自愈 pip
（Phobos 的 `hasSelfHeal`），而不是带符号总和大于 0。因此负数贡献者不能
掩盖正数所有者或盟友。pip 判定**不**应用上限：被上限限制但仍有至少一个
贡献建筑的受益者仍然显示 pip。判定前同样先做被动限制。

`Pips.SelfHeal.Infantry`、`.Units` 和 `.Buildings` 各保存一对帧：X 是步兵
臂，Y 是载具臂。`Pips.SelfHeal.*.Offset` 是基础像素偏移。步兵使用 Infantry
帧对和偏移；载具与飞行器使用 Units 帧对和偏移（飞行器显式设为 `infantry`
时使用 Units 帧对的 X 帧，但使用 Units 偏移）。移动中的单位会像生命条一样，
把 `PixelSelectionBracketDelta` 加到 Y 偏移上。

建筑使用 Buildings 帧对和偏移，并加上 Phobos 的地基/高度项：

```text
x = offset.X + 60/2 * foundationHeight
y = offset.Y - 30/2 * foundationHeight - ArtHeight * 30/2
```

该位置相对投影后的地基边缘，其中 `foundationHeight` 是地基的格数高度，
`ArtHeight` 是生效的 Art `Height=`。受损的受益者在每个周期的帧 0 到 5
（`CurrentFrame % period <= 5`）把 pip 变暗，其余时间使用普通绘制状态。

## 原版位置

- `Ext/Techno/Body.Update.cpp` 的 `TechnoExt::ApplyGainedSelfHeal` 是治疗体：
  选择治疗臂、应用上限、遍历贡献者、限制生命值，并执行
  `ToggleDamagedAnims(false)` 尾部（`BuildingClass::ToggleDamagedAnims`，
  `0x00451EE0`）。
- `Ext/Techno/Body.Visuals.cpp` 的 `TechnoExt::DrawSelfHealPips` 选择帧对、
  偏移和目标减半 selector。
- `Ext/Techno/Hooks.cpp:146` 挂接 `0x6FA793` 并恢复到 `0x6FA941`，替换
  `TechnoClass::AI_Update` 的两条原版臂。
- `Misc/Hooks.BugFixes.cpp:500` 挂接 `0x6FA781`，即原版 `SelfHealing=yes`
  的逐对象尾部；建筑到达该尾部时调用 `Mark(Change)` 和
  `ToggleDamagedAnims(false)`，没有治疗前受损门。
- `Ext/Techno/Hooks.Pips.cpp` 的 `TechnoClass_DrawPips_SelfHealGain` 挂接
  `0x70A4FB` 并恢复到 `0x70A6C0`，在原版 pip 之前绘制。
- `Ext/Rules/Body.cpp` 与 `Ext/Rules/Body.h` 读取 `[General]` 和
  `[AudioVisual]` 键及其默认值。
- `Ext/TechnoType/Body.cpp` 读取 `SelfHealGainType`；
  `Utilities/TemplateDef.h` 实现它的 `Nullable` 与
  `noheal|infantry|units` 解析。

## VERA20K 中的归属

- `rules/ruleset/general.rs` — 五个 `[General]` 值、六个 pip 值及其默认值
  和 Phobos 读取。
- `rules/object_type.rs` 与 `rules/object_type/reader.rs` —
  `SelfHealGainType` 枚举、可空解析和保留的类型字段。
- `rules/object_type/queries.rs` — `self_heal_gain_type()`，解析显式值或
  职业/`Organic` 默认。
- `sim/self_heal.rs` — `gain_arm`、共享贡献遍历、逐房屋正数 pip 判定、
  被动限制、战役/盟友共享和上限。
- `sim/world/techno_ai/common_body.rs` — Phobos 脉冲、原版双臂回退，以及
  两条建筑美术返回路径。
- `sim/particles/spawn.rs` — `self_heal_tail_applies`，由烟雾停用和建筑
  美术尾部共用。
- `sim/building_art.rs` — `set_building_damage_state(..., false, ...)`，显式的
  `0x00451EE0` 臂。
- `app/presentation/ui_overlays.rs` — Phobos pip 帧、偏移、闪烁 selector
  和建筑地基/高度位置。
- `rules/ruleset/config_hash.rs` — 上限、共享开关和逐类型
  `SelfHealGainType` 进入 Phobos 规则摘要。

## 建筑美术尾部

治疗尾部通过 VERA 既有的归属者停用受伤烟雾。Phobos 有两条建筑美术尾部
共用该生命值/高度判定：

- `TechnoExt::ApplyGainedSelfHeal` 只对治疗前受损、且治疗后
  `Health% > ConditionYellow` 或 `GetHeight() < -10` 的建筑切换。
- `0x6FA781` 修复 hook 对任何走到原版逐对象尾部的 `SelfHealing=yes` 建筑
  切换；它没有治疗前受损门，与 hook 一致。

VERA 在任一脉冲后对 `0x00451EE0` 的归属者调用
`set_building_damage_state(..., false, ...)`，因此即使高度臂让生命值仍停在受损
区间，也会将已占用的受损动画替换回普通动画。渲染每帧读取 `building_art`，
所以原版的 `Mark(Change)` 不需要单独的 VERA 操作。此前记录的
`ApplyGainedSelfHeal` 残留已关闭，原版 `SelfHealing=yes` 路径也已覆盖。
