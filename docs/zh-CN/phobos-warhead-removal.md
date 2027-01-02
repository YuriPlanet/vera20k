---
layout: default
title: "Phobos 弹头移除、击杀、寄生与范围控制"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 弹头移除、击杀、寄生与范围控制

每个 VERA20K 构建都包含这些 Phobos 弹头键。每个键都通过 Phobos 开关读取：规则、模式或地图设置其中任一键会在本局打开 Phobos，设置 `[General] Phobos=yes` 也会打开。开关关闭时保持 gamemd 原版行为。

```ini
[SOMEWARHEAD]
RemoveDisguise=no              ; 布尔，默认 no
RemoveMindControl=no           ; 布尔，默认 no
RemoveMindControl.Silent=      ; 可空布尔，默认取 [AudioVisual]
CanKill=yes                    ; 布尔，默认 yes
RemoveParasite=                ; 可空布尔，默认取“伤害 < 0”
RemoveParasite.Allow=          ; TechnoType 列表
RemoveParasite.Disallow=       ; TechnoType 列表
CellSpread.Cylinder=no         ; 布尔，默认 no

[AudioVisual]
RemoveMindControl.Silent=no              ; 布尔，默认 no
MindControl.Permanent.ReplaceSilent=no   ; 布尔，默认 no
```

- `RemoveDisguise=yes` 清除被命中目标身上的伪装，包括 `PermaDisguise` 目标的初始默认伪装。
- `RemoveMindControl=yes` 释放被普通心控链接控制的目标，在后续每目标效果之前恢复其原所属方；永久心控不受影响。`RemoveMindControl.Silent` 控制是否不播放 `MindClearedSound`，未设置时继承 `[AudioVisual] RemoveMindControl.Silent`。Ares 永久心控覆盖普通心控时，同样的静音值继承 `[AudioVisual] MindControl.Permanent.ReplaceSilent`。
- `CanKill=no` 在原本致死的一击后把目标保留在 1 点生命，与 AttachEffect 的 `Unkillable` 目标相同；它在护盾之后、防御阶段之前生效。
- `RemoveParasite` 控制一次命中是否清除目标身上的寄生单位。未设置时负数原始伤害会清除（原版规则）；`no` 保留寄生，`yes` 让正伤害也能清除。`Allow` 只允许列表内的寄生类型，`Disallow` 排除列表内的类型。
- `CellSpread.Cylinder=yes` 只按水平面计算 CellSpread 距离，使空中与地面目标具有相同的覆盖范围；范围伤害、每目标弹头收集与地形记录都使用水平距离。

## 归属权、建筑、撤退与更多每目标效果

```ini
[SOMEWARHEAD]
ChangeOwner=no                         ; 布尔，默认 no
ChangeOwner.SetAsMindControl=no        ; 布尔，默认 no
ChangeOwner.MindControlAnim=            ; 动画类型
BuildingSell=no                        ; 布尔，默认 no
BuildingSell.IgnoreUnsellable=no       ; 布尔，默认 no
BuildingUndeploy=no                    ; 布尔，默认 no
BuildingUndeploy.Leave=no              ; 布尔，默认 no
PreventCrewEscape=no                   ; 布尔，默认 no
PreventPassengerEscape=no              ; 布尔，默认 no
PreventOccupantEscape=no               ; 布尔，默认 no
PenetratesIronCurtain=                 ; 可空布尔，未设置保持原版
PenetratesForceShield=                 ; 可空布尔，未设置继承 PenetratesIronCurtain
Taunt=no                               ; 布尔，默认 no
ReverseEngineer=no                     ; 布尔，默认 no
TransactMoney=0                        ; 整数，默认 0
TransactMoney.Display=no               ; 布尔，默认 no
TransactMoney.Display.Houses=all       ; AffectedHouse
TransactMoney.Display.AtFirer=no       ; 布尔，默认 no
TransactMoney.Display.Offset=0,0       ; 二维整数偏移
```

- `ChangeOwner=yes` 把每目标的所有权交给开火方；`SetAsMindControl=yes` 同时写入单位级心控标记，并可按 `MindControlAnim` 播放心控环动画。目标已被心控或（设为心控时）免疫心灵控制则拒绝。
- `BuildingSell=yes` 让建筑按电脑命令开始出售流程，`IgnoreUnsellable=yes` 跳过可售检查；`BuildingUndeploy=yes` 要求建筑有 `UndeploysInto`，在满足原版卸载条件后把目标格设到建筑自身格（宽/高超过 2 时偏移一格）并按电脑命令出售。`BuildingUndeploy.Leave` 改为计算 Phobos 威胁加权撤退格：统计 20 格内非盟友且有武器单位的造价并按 16 方向加权，选择威胁最高方向（无威胁时随机），向反方向偏移 14 格并为卸载后的单位寻找 `width + 2` 乘 `height + 2` 的可通行落脚点。
- `PreventCrewEscape=yes` 让击杀该单位的命中不释放乘员；`PreventPassengerEscape=yes` 在载具死亡时直接杀死乘客而不是释放；`PreventOccupantEscape=yes` 在建筑被毁时先杀死驻军。
- 对铁幕/力场所护目标，`PenetratesIronCurtain` 决定是否穿透；力场下 `PenetratesForceShield` 未设置时继承前值。负伤害时显式设置为 `no` 会强制无敌，未设置的键保持原版行为。
- `Taunt=yes` 让存活且未被 Ares 击杀驾驶员的被命中目标把任务改为攻击开火者。
- `ReverseEngineer=yes` 以开火方所属方记录被命中单位的 Ares 逆向工程类型，跳过 `MultiplayPassive` 所属方。
- `TransactMoney` 在每次爆炸时向开火方钱包转账（可为负）；`Display=yes` 显示金额飘字，`Houses` 过滤可见所属方，`AtFirer` 锚定开火者位置，`Offset` 为屏幕像素偏移。

## 转换、武器、撤退、视野与更多前缀

```ini
[SOMEWARHEAD]
Convert0.From=E1,INIT             ; TechnoType 列表，可省略
Convert0.To=ENGINEER             ; 目标类型，必填；转换到第一个匹配组
Convert0.AffectsHouse=all        ; 兼容键 .AffectedHouses
Convert.From= / Convert.To=      ; 旧版写法，覆盖第一组或追加
NotHuman.DeathSequence=-1        ; 整数，正整数 1..5 截断后选 Die1..Die5
LaunchSW=                        ; [SuperWeaponTypes] 索引列表
LaunchSW.RealLaunch=no           ; 布尔
LaunchSW.IgnoreInhibitors=no     ; 布尔
LaunchSW.IgnoreDesignators=no    ; 布尔
LaunchSW.DisplayMoney=no         ; 布尔
LaunchSW.DisplayMoney.Houses=all ; AffectedHouse
LaunchSW.DisplayMoney.Offset=0,0 ; 二维偏移
SpawnsCrate0.Type=               ; [Powerups] 名称；i=0 兼容 SpawnsCrate.Type
SpawnsCrate0.Weight=1            ; 权重；i=0 兼容 SpawnsCrate.Weight
KillWeapon=                      ; WeaponType，可在无来源时触发
KillWeapon.OnFirer=              ; WeaponType，需要来源
KillWeapon.AffectsHouse=all       ; 兼容键 .AffectsHouses
KillWeapon.AffectsTarget=all      ; 兼容键 .Affects
KillWeapon.OnFirer.AffectsHouse=all
KillWeapon.OnFirer.AffectsTarget=all
AffectsUnderground=no            ; 布尔
Reveal=0                         ; 整数；正数范围揭示，负数全图揭示
MergeBuildingDamage=             ; 可空布尔，未设置取 [CombatDamage]

[CombatDamage]
MergeBuildingDamage=no           ; 布尔
```

- `ConvertN` 按编号顺序匹配 `From`（留空表示任意可转换步兵/载具/飞机）并原地转换到 `To`；`AffectsHouse` 过滤开火方所属方，旧版无编号键覆盖第一组。
- `NotHuman.DeathSequence` 对 `NotHuman=yes` 的步兵指定死亡序列：正数截断到 1..5 选择 `Die1..Die5`，未设置或非正数保持原版 `Die1`。
- `LaunchSW` 在爆炸时按 `[SuperWeaponTypes]` 索引依次启动超级武器，检查余额、抑制器与指引者（可用 Ignore* 跳过）；非 `RealLaunch` 模式保存并恢复充能计时器，`RealLaunch` 要求武器处于可用且未暂停状态。
- `SpawnsCrate0.Type/Weight` 从 `[Powerups]` 名称列表按权重（Phobos 浮点累计算法）抽取并在爆炸格放置补给箱，单次爆炸消耗一次随机数。
- `KillWeapon` 把指定武器原地引爆在被命中目标上；`KillWeapon.OnFirer` 改为引爆在开火者上。受害类型可用 `SuppressKillWeapons=yes` 全部抑制，或在 `SuppressKillWeapons.Types` 中按武器类型过滤。
- `AffectsUnderground` 让范围伤害额外命中爆炸范围内处于地下层、非无敌且存活的单位。
- `Reveal` 正数按半径对当前玩家（或其盟友的开火方）揭示区域；负数对开火方执行全图揭示。
- `MergeBuildingDamage` 把同一建筑在多个格子上的范围伤害记录按 CellSpread 距离系数合并成一次距离为 0 的伤害。

## 反击弹头与全图爆炸

```ini
[SOMEWARHEAD]
ReturnWarhead=                         ; WarheadType，可选
ReturnWarhead.Damage=0                 ; 整数
ReturnWarhead.Chance=1.0               ; 浮点
ReturnWarhead.FullDetonation=yes       ; 布尔，默认 yes
ReturnWarhead.AffectsTarget=all        ; AffectedTarget
ReturnWarhead.AffectsHouse=all         ; AffectedHouse

[CombatDamage]
ReturnWarhead.ApplyChancePerTarget=no  ; 布尔，默认 no
DetonateOnAllMapObjects=no             ; 布尔，默认 no
DetonateOnAllMapObjects.Full=yes       ; 布尔，默认 yes
DetonateOnAllMapObjects.RequireVerses=no ; 布尔，默认 no
DetonateOnAllMapObjects.AffectsTarget= ; 兼容键 .AffectTargets
DetonateOnAllMapObjects.AffectsHouse=  ; 兼容键 .AffectHouses
DetonateOnAllMapObjects.AffectTypes=   ; TechnoType 列表
DetonateOnAllMapObjects.IgnoreTypes=   ; TechnoType 列表
```

- `ReturnWarhead` 在命中后对原开火者引爆指定弹头，`Chance` 决定是否触发（`[CombatDamage] ReturnWarhead.ApplyChancePerTarget=yes` 时每个目标单独掷骰，否则单次爆炸共享一次掷骰）；`FullDetonation=yes` 执行完整爆炸，`no` 施加范围伤害事件；`AffectsTarget` 与 `AffectsHouse` 过滤受害者侧。
- `DetonateOnAllMapObjects=yes` 让真实子弹跳过普通集束流程，对整个地图上所有符合条件的目标逐个引爆其弹头。必须同时提供非 `None` 的 `AffectsTarget` 与 `AffectsHouse`；`AffectTypes` 按列表遍历类型（并按原版 Aircraft、Building、Infantry、Unit 类别开关过滤），`IgnoreTypes` 与 `RequireVerses` 过滤目标。`Full=yes` 对每个目标执行嵌套接收方爆炸；`Full=no` 在每个目标坐标以子弹缩放后的伤害执行 `DamageAreaWithTarget` 范围伤害。嵌套爆炸带防递归标记。

## 穿透运输、视野缺口、解除待命与接收方效果

```ini
[SOMEWARHEAD]
CreateGap=0                         ; 整数，默认 0
UnlimboDetonate=no                  ; 布尔，默认 no
UnlimboDetonate.ForceLocation=no    ; 布尔，默认 no
UnlimboDetonate.KeepTarget=yes      ; 布尔，默认 yes
UnlimboDetonate.KeepSelected=yes    ; 布尔，默认 yes
PenetratesTransport.Level=0         ; 整数，默认 0
PenetratesTransport.PassThrough=1.0 ; 浮点，默认 1.0
PenetratesTransport.FatalRate=0.0   ; 浮点，默认 0.0
PenetratesTransport.DamageMultiplier=1.0 ; 浮点，默认 1.0
PenetratesTransport.DamageAll=no    ; 布尔，默认 no
PenetratesTransport.CleanSound=     ; 音效名，默认无
ApplyPerTargetEffectsOnDetonate=    ; 可空布尔，继承 [CombatDamage]

[TRNS]
PenetratesTransport.Level=          ; 可空整数，继承全局
PenetratesTransport.PassThroughMultiplier=1.0 ; 浮点
PenetratesTransport.FatalRateMultiplier=1.0   ; 浮点
PenetratesTransport.DamageMultiplier=1.0      ; 浮点

[CombatDamage]
PenetratesTransport.Level=10        ; 整数，默认 10
ApplyPerTargetEffectsOnDetonate=yes ; 布尔，默认 yes
```

- `PenetratesTransport` 在弹头等级高于目标运输工具等级（未设置时取全局默认值）时伤害其乘客。`PassThrough` 与 `FatalRate` 每个目标各掷一次并乘以运输类型倍率；`DamageAll=yes` 按货舱顺序处理所有合格乘客，否则随机选一名乘客。致命命中按乘客 `Strength` 并无视防御造成伤害；非致命命中为 `ceil(伤害 * 弹头倍率 * 运输倍率)`。击倒 `Gunner=yes` 地面运输工具的第一名炮手会把炮手位交给剩余乘客队首；清空货舱后播放 `CleanSound`。
- `CreateGap > 0` 在开火方与当前玩家敌对且当前玩家未开启间谍卫星时，清空当前玩家在 `CreateGap + 0.5` 格范围内的已探明与地面清晰位，并写入遮蔽计数 1、敌方缺口计数 0。负值会对所有非盟友、未被击败且未开间谍卫星的所属方重新遮蔽地图。
- `UnlimboDetonate=yes` 让 `LimboLaunch` 武器把处于 limbo 的开火者重新挂到子弹上。爆炸时在命中点或（未设置 `ForceLocation=yes` 时）附近可通行的 1x1 格解除 limbo；`KeepTarget` 保留原子弹目标，空中目标会让单位带 Phobos 降落伞标记下落，放置被拒绝时把开火者移到目标坐标并施加 C4 自伤。`KeepSelected=yes` 时，被选中的 limbo 发射器在飞行中保留隐藏选中记忆，成功解除 limbo 后恢复选中；`UnselectAll` 会清除该记忆。
- `ApplyPerTargetEffectsOnDetonate=no` 在爆炸前缀之后跳过爆炸时的每目标流程，改由受伤目标的接收方在非零伤害时逐个执行，并重新掷暴击与反击弹头概率。

## 原生位置

- Phobos `WarheadTypeExt::DetonateOnOneUnit`（`Ext/WarheadType/Detonate.cpp`）在护盾、AttachEffect 与暴击之前执行 `RemoveMindControl` 和 `RemoveDisguise`。
- Phobos `CaptureManagerExt::FreeUnit`（`Ext/CaptureManager/Body.cpp`）与 `Misc/Hooks.Ares.cpp` 提供两个静音标记。
- Phobos `TechnoClass_ReceiveDamage_Shield`（`0x701900`，`Ext/Techno/Hooks.ReceiveDamage.cpp`）包含 `CanKill`/`Unkillable` 钳制。
- Phobos `FootClass_ReceiveDamage_RemoveParasite`（钩子 `0x4D73DE`，`Ext/WarheadType/Hooks.cpp`）替换负伤害的寄生清除。
- Phobos `MapClass_DamageArea` 的钩子 `0x489430`、`0x4894C1`、`0x48979C`、`0x4897C3`、`0x48985A`、`0x4898BF` 替换距离计算中的 Z 输入；`getCellSpreadItemsExt` 使用相同的圆柱规则。

## VERA20K 归属

- `rules/warhead_type.rs`、`rules/mind_control_rules.rs`：键与默认值。
- `sim/combat/crit.rs`：每目标移除伪装/移除心控效果，以及圆柱目标收集。
- `sim/capture_manager.rs`：静音 `free_unit_with_silent` 与 Ares 永久心控覆盖路径。
- `sim/attach_effect/combat.rs`：共享的 `Unkillable`/`CanKill` 钳制。
- `sim/combat/parasite.rs`：`FootClass` 寄生清除前缀。
- `sim/combat/combat_aoe.rs`：范围伤害与地形的圆柱距离。
- `sim/combat/crit.rs`：爆炸级 `TransactMoney`、每目标 `ChangeOwner`/建筑出售与卸载/`Taunt`/`ReverseEngineer`。
- `sim/capture_manager.rs`、`sim/capture_manager_state.rs`：`ChangeOwner.SetAsMindControl` 的单位级心控标记与环动画。
- `sim/combat/receiver_death.rs`：三个 `Prevent*Escape` 开关。
- `sim/combat/receiver_call.rs`：铁幕/力场穿透判定。
- `sim/reverse_engineering.rs`：弹头触发的 Ares 逆向工程。
- `sim/superweapon/phobos_launch.rs`：`LaunchSW` 启动与显示。
- `sim/crates.rs`：`SpawnsCrate` 放置。
- `sim/world/infantry_death.rs`：`NotHuman.DeathSequence`。
- `sim/world/shroud_refresh.rs`：`Reveal` 区域与全图揭示。
- `sim/combat/world_receiver.rs`、`sim/combat/combat_aoe.rs`：`KillWeapon`、`AffectsUnderground`、`MergeBuildingDamage`；`sim/game_entity/type_conversion.rs`：`ConvertN` 复用类型转换。
- `sim/combat/crit.rs`：`BuildingUndeploy.Leave` 撤退搜索、`ReturnWarhead`、`PenetratesTransport` 以及 `ApplyPerTargetEffectsOnDetonate=no` 的接收方钩子路径。
- `sim/combat/world_receiver.rs`：`DetonateOnAllMapObjects` 全图爆炸与 `UnlimboDetonate`。
- `sim/world/shroud_refresh.rs`、`sim/vision/mod.rs`：`CreateGap` 正负向遮蔽写入。
- `sim/combat/world_fire.rs`、`sim/combat/parasite.rs`：`UnlimboDetonate` 的 limbo 发射器所有者挂接。
