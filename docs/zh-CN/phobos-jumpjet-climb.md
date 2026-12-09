---
layout: default
title: "可选的 Phobos Jumpjet 爬升与 OmniFire 转向"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos Jumpjet 爬升与 OmniFire 转向

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

此 Phobos 功能存在于每个构建（包括发布构建），并在规则含有关键字时启用；
该关键字会为那局游戏打开 Phobos（[开关](phobos.md#the-phobos-switch)）。
零售数据不含这些键，因此零售局仍按原版运行。它让 Jumpjet 在爬升前预判数
格、边爬升边前进、把建筑当作可穿越高度、坠毁时不再旋转、重新从
`[JumpjetControls]` 取得默认值、锁定在 Air 图层，并让 `OmniFire=yes` 武器
开火时转向目标。

```ini
[General]                          ; rulesmd.ini
JumpjetClimbPredictHeight=false    ; 向前预判至多五格
JumpjetClimbWithoutCutOut=false    ; 爬升时保留水平速度
JumpjetClimbIgnoreBuilding=false   ; 只测地形地面，不测建筑顶
OmniFire.TurnToTarget=false        ; OmniFire 单位开火时转车身

[SOMETECHNO]                       ; TechnoType
JumpjetClimbIgnoreBuilding=        ; 布尔值，默认继承 [General]
JumpjetRotateOnCrash=true          ; 坠毁下落时旋转
JumpjetAllowLayerDeviation=        ; 布尔值，默认继承 [JumpjetControls]

[JumpjetControls]                  ; rulesmd.ini
TurnRate=4                         ; JumpjetTurnRate 默认值
Speed=14                           ; JumpjetSpeed 默认值
Climb=5.0                          ; JumpjetClimb 默认值
CruiseHeight=500                   ; JumpjetHeight 默认值
Acceleration=2.0                   ; JumpjetAccel 默认值
WobblesPerSecond=0.15              ; JumpjetWobbles 默认值
WobbleDeviation=40                 ; JumpjetDeviation 默认值
Crash=5.0                          ; Phobos 新增，JumpjetCrash 默认值
NoWobbles=false                    ; Phobos 新增，JumpjetNoWobbles 默认值
RotateOnCrash=true                 ; Phobos 新增，逐类型默认值
AllowLayerDeviation=true           ; Phobos 新增，逐类型默认值

[SOMEWEAPON]                       ; WeaponType
OmniFire.TurnToTarget=             ; 布尔值，默认继承 [General]
```

## 爬升预判

`JumpjetClimbPredictHeight=yes` 把原版的一格参考高度替换为沿 locomotor 朝向
的接下来五格（1280 leptons）内的最大高度。对于对角线步进，较小的首步还会
测量旁边的格子，使用 Phobos 的 `getSideHeight`（格层高加上建筑或 techno
高度）。

当当前高度已经比该最大高度高出 `JumpjetHeight=` 时，预判会设置 `Skip`
字节。`Skip` 在该帧跳过原版 `0x0054D4FD..D52D` 的水平速度清零。若前方仍
过高，除非同时设置 `JumpjetClimbWithoutCutOut=yes`，单位仍会停止水平移动；
该键直接跳过清零，因此单位会边爬升边前进。

`JumpjetClimbIgnoreBuilding=yes` 让预判和原版参考高度都改用
`CellClass::GetGroundHeight`，而不是建筑顶。单位于是穿过建筑上层而不是从
上方飞过，可能看起来像穿模。

## 坠毁旋转与图层

`JumpjetRotateOnCrash=yes` 是原版行为：State 5 每帧给动画朝向加 `0x2D00`。
Phobos 开启且该键为 `no` 时，坠毁会直落，不再发生不可控旋转。该键也可从
`[JumpjetControls]` 读取，作为逐类型默认值。

`JumpjetAllowLayerDeviation=no` 会把空中的 Jumpjet 锁定在 Air 显示图层。
原版通过比较当前高度与 `JumpjetHeight=` 在 Air 和 Top 间切换；Phobos 改为
向 `In_Which_Layer` 传入 `INT32_MAX` 作为巡航高度。已落地的 Jumpjet 仍画在
地面。

## `[JumpjetControls]`

Phobos 重新启用这个废弃配置段，并把其中的值作为 `TechnoTypeClass` Jumpjet
块的起始值。上面每个逐类型键随后继承该段未设置的值；只有整段缺失时才使用
构造器自身值。`Crash` 和 `NoWobbles` 是原版从未在此读取的新标签，
`RotateOnCrash` 和 `AllowLayerDeviation` 则供给两个类型标志。

## OmniFire

`OmniFire.TurnToTarget=yes` 让静止单位在所选武器带 `OmniFire=yes` 且
`GetFireError` 返回 `OK` 或 `REARM` 时，把车身转向目标。武器键优先于
`[General]`，两者默认均为 `no`。转向写入 Jumpjet locomotor 朝向，正常的
朝向更新会带着车身一起转。

非 `OmniFire` 的 Jumpjet 是另一条路径：当 `GetFireError` 返回 `Facing` 时，
它现在总是把 locomotor 转向目标，相当于 Phobos 已移除的 B36 修复，且无需
任何键。

## VERA20K 中的归属

- `src/rules/jumpjet_params.rs`：`JumpjetDefaults` 与带继承默认值的逐类型
  读取器。
- `src/rules/ruleset/general.rs`：`[General]` 开关与 `[JumpjetControls]` 块。
- `src/rules/object_type.rs` 与 `src/rules/object_type/reader.rs`：`TechnoType`
  标志及其对全局值的回退。
- `src/rules/weapon_type.rs`：`OmniFire.TurnToTarget=`。
- `src/sim/movement/jumpjet_flight.rs`：五格预判、`Skip`、速度清零门、坠毁
  旋转门，以及支持忽略建筑的原版参考高度。
- `src/sim/movement/jumpjet_movement.rs` 与 `src/sim/movement/locomotor.rs`：
  link 时复制的类型标志与目标朝向写入。
- `src/sim/world/jumpjet_cruise.rs`：世界单元格高度与两个全局开关。
- `src/sim/world/display_registry.rs`：Air 图层锁定。
- `src/sim/combat/parallel_fire.rs` 与 `src/sim/combat/world_fire.rs`：把
  Phase 3 决策中的 `OmniFire` 瞄准带到开火访问。

## 残留

- 预判用 Phobos 的截断三角函数按整数格步采样；拐角旁格规则已复现，但除平
  地和斜线夹具外尚未用原生捕获验证。
- `JumpjetClimbIgnoreBuilding=` 是高度规则而非碰撞：低空 Jumpjet 会明显穿
  过建筑，Phobos 文档也是这样描述的。
- `JumpjetRotateOnCrash=` 在 Phobos 中标注为后续可能调整；VERA 跟随当前
  `develop` 行为。
- `[JumpjetControls]` 从每个场景的规则读取，因此即使没有其他 Phobos 键，
  改过的原版配置段也会作为类型默认值。零售值等于构造器种子，零售局不变。
- `JumpjetAllowLayerDeviation=` 只改显示图层；对象排序与目标规则仍用原版
  高度比较。
