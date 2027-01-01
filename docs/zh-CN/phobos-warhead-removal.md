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
- `BuildingSell=yes` 让建筑按电脑命令开始出售流程，`IgnoreUnsellable=yes` 跳过可售检查；`BuildingUndeploy=yes` 要求建筑有 `UndeploysInto`，在满足原版卸载条件后把目标格设到建筑自身格（宽/高超过 2 时偏移一格）并按电脑命令出售。`BuildingUndeploy.Leave` 已读取，但精确的威胁加权撤退搜索尚未移植，目前仍使用建筑自身格。
- `PreventCrewEscape=yes` 让击杀该单位的命中不释放乘员；`PreventPassengerEscape=yes` 在载具死亡时直接杀死乘客而不是释放；`PreventOccupantEscape=yes` 在建筑被毁时先杀死驻军。
- 对铁幕/力场所护目标，`PenetratesIronCurtain` 决定是否穿透；力场下 `PenetratesForceShield` 未设置时继承前值。负伤害时显式设置为 `no` 会强制无敌，未设置的键保持原版行为。
- `Taunt=yes` 让存活且未被 Ares 击杀驾驶员的被命中目标把任务改为攻击开火者。
- `ReverseEngineer=yes` 以开火方所属方记录被命中单位的 Ares 逆向工程类型，跳过 `MultiplayPassive` 所属方。
- `TransactMoney` 在每次爆炸时向开火方钱包转账（可为负）；`Display=yes` 显示金额飘字，`Houses` 过滤可见所属方，`AtFirer` 锚定开火者位置，`Offset` 为屏幕像素偏移。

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
