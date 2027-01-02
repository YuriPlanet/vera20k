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
格、边爬升边前进、把建筑当作可穿越高度、坠毁时停止旋转（或使用自定义坠毁
ROT）、重新从 `[JumpjetControls]` 取得默认值、锁定在 Air 图层，并让
`OmniFire=yes` 武器开火时转向目标。

```ini
[General]                          ; rulesmd.ini
JumpjetClimbPredictHeight=false    ; 向前预判至多五格
JumpjetClimbWithoutCutOut=false    ; 爬升时保留水平速度
JumpjetClimbIgnoreBuilding=false   ; 只测地形地面，不测建筑顶
OmniFire.TurnToTarget=false        ; OmniFire 单位开火时转车身
NoTurret.TrackTarget=false         ; 允许 REARM 也转动无炮塔/OmniFire 车身

[SOMETECHNO]                       ; TechnoType
JumpjetClimbIgnoreBuilding=        ; 布尔值，默认继承 [General]
JumpjetRotateOnCrash=true          ; 坠毁下落时旋转
JumpjetAllowLayerDeviation=        ; 布尔值，默认继承 [JumpjetControls]
CrashROT=-1                        ; 坠毁转向速率，-1 保持原版 0x2D00
NoTurret.TrackTarget=              ; 布尔值，载具类型默认继承 [General]

[JumpjetControls]                  ; rulesmd.ini，仅 Phobos 开启时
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
的接下来五格（1280 leptons）内的最大高度。每个采样点用该精确点的
`GetFloorHeight` 加上所在格的占用高度：建筑取 `Dimension2.Z`，否则任意
techno 加 85 leptons，若该格含桥再相加 `CellClass::BridgeHeight`。对于
对角线步进，较小的首步还会测量旁边的格子，使用 Phobos 的
`getSideHeight`（格层高加上同一占用高度，含桥面）。`getSideHeight` 只读
类型/[General] 的 `ignoreOccupy`，不经过 `GetFloorZ` 内的 `LocomotorSource` 重置；
因此被顶起的 Jumpjet 侧格仍忽略占用高度，而前向采样不再忽略。

当当前高度已经比该最大高度高出 `JumpjetHeight=` 时，预判会设置 `Skip`
字节。`Skip` 在该帧跳过原版 `0x0054D4FD..D52D` 的水平速度清零。若前方仍
过高，除非同时设置 `JumpjetClimbWithoutCutOut=yes`，单位仍会停止水平移动；
该键直接跳过清零，因此单位会边爬升边前进。

`JumpjetClimbIgnoreBuilding=yes` 让预判和原版参考高度都改用
`CellClass::GetGroundHeight`，而不是建筑顶。单位于是穿过建筑上层而不是从
上方飞过，可能看起来像穿模。

## 首次起飞

Phobos 开启时，Jumpjet 进入地图会把车身当前朝向交给飞行朝向（`0x007ECDB8`），
因此按这个方向起飞。原版的飞行朝向一律从正东开始，首次起飞时车身会转向正东。
兵营出来的飞行步兵，以及地图上朝其他方向放置的 Jumpjet 能看出差别；战车工厂的
单位出厂时本来就朝正东。

## 坠毁旋转与图层

`JumpjetRotateOnCrash=yes` 是原版行为：State 5 每帧给动画朝向加 `0x2D00`。
Phobos 开启且该键为 `no` 时，坠毁会直落，不再发生不可控旋转。该键也可从
`[JumpjetControls]` 读取，作为逐类型默认值。

`CrashROT=` 覆盖该类型朝向控制器的转向速率。构造器默认值 `-1` 保持原版
速率和 `0x2D00` 目标偏移；非负值传给 `LocomotionFacing.SetROT`（会截断到
127 并对低字节左移 8），原版 `0x2D00` 目标偏移仍然保留。
`JumpjetRotateOnCrash=no` 仍然优先，完全禁止旋转。

Phobos 开启时，残骸从地面计算高度，因此落在建筑上方时
与空地上下落得一样快（`0x0054D326`）。原版残骸会一边下落一边相对建筑顶爬升，缓慢穿过
建筑。坠毁中的 Jumpjet 也不再开火（`0x007ECDF4`）。被磁电坦克扔下的活车同样
适用这两点。

`JumpjetAllowLayerDeviation=no` 会把空中的 Jumpjet 锁定在 Air 显示图层。
原版通过比较当前高度与 `JumpjetHeight=` 在 Air 和 Top 间切换；Phobos 改为
向 `In_Which_Layer` 传入 `INT32_MAX` 作为巡航高度。已落地的 Jumpjet 仍画在
地面。

## `[JumpjetControls]`

Phobos 重新启用这个废弃配置段，并把其中的值作为 `TechnoTypeClass` Jumpjet
块的起始值。上面每个逐类型键随后继承该段未设置的值；只有整段缺失时才使用
构造器自身值。`Crash` 和 `NoWobbles` 是原版从未在此读取的新标签，
`RotateOnCrash` 和 `AllowLayerDeviation` 则供给两个类型标志。

Phobos 开启时，受 EMP 影响或因缺少供能建筑而停机的 Jumpjet 不再上下浮动，
等同于 `JumpjetNoWobbles=yes`（`0x0054D208`）。

只有游戏的 Phobos 开关打开时，该段才作为类型默认值。开关关闭时，gamemd 的
构造器种子继续生效；修改过的 `[JumpjetControls]` 只影响原版单独读取的
`CruiseHeight` 显示阈值。

Phobos 开启时，本段的 `Speed=` 与类型的 `JumpjetSpeed=` 会乘上单位的速度加成
（`0x0054D138`）：补给箱、阵营的类型倍率、AttachEffect 速度，以及带 `FASTER`
的晋升单位的 `VeteranSpeed=`。原版的 Jumpjet 对这些加成一概不理。被磁电坦克吊起的
车辆使用 Jumpjet 运动方式，因此也按自身的加成计算。

## OmniFire

`OmniFire.TurnToTarget=yes` 让静止的**无炮塔**单位在所选武器带
`OmniFire=yes` 且 `GetFireError` 返回 `OK` 时把车身转向目标；返回 `REARM`
时，只有 `NoTurret.TrackTarget=yes` 才转向。武器键优先于 `[General]`，两者
默认均为 `no`。类型键 `NoTurret.TrackTarget=` 优先于 `[General]`；其默认
`no` 让装填中的 OmniFire 单位车身保持不动，而 `OK` 总会转向。Jumpjet 的转向
写入 locomotor 朝向，正常朝向更新会带着车身一起转；非 Jumpjet 直接写车身，
且 `GetRealFacing` 已与目标一致时不再写入。`Turret=yes` 的单位不进入该钩子。

`GetFireError` 返回 `Facing` 时，B36 的第一分支处理 `Turret=yes` 单位：只写
`SecondaryFacing`，即使处于 `Cruising` 也如此。无炮塔 Jumpjet 分支只在
`State != Cruising` 时转 locomotor；处于 `Ground` 时还会设置 `PrimaryFacing`。
无炮塔普通单位分支只在静止且无目的地时写 `PrimaryFacing` 和
`SecondaryFacing`。处于 `Cruising` 的无炮塔 Jumpjet 不写任何朝向。

Phobos 开启时，没有目标的 Jumpjet 无论飞行还是悬停，炮塔都回到车身方向
（`0x00736BA3`）。
原版让炮塔指向移动目的地，而悬停时目的地仍然保留；单位已在目的格时，这个方向是
正东。

## VERA20K 中的归属

- `src/rules/jumpjet_params.rs`：`JumpjetDefaults` 与带继承默认值的逐类型
  读取器。
- `src/rules/ruleset/general.rs`：`[General]` 开关与 `[JumpjetControls]` 块。
- `src/rules/object_type.rs` 与 `src/rules/object_type/reader.rs`：`TechnoType`
  标志（`CrashROT=`、`NoTurret.TrackTarget=`）及其对全局值的回退，以及
  原版/Phobos 两套 jumpjet 参数块。
- `src/rules/weapon_type.rs`：`OmniFire.TurnToTarget=`。
- `src/sim/movement/jumpjet_flight.rs`：五格预判（精确点地面加建筑/techno/
  桥面占用高度）、`Skip`、速度清零门、坠毁旋转与 `CrashROT=`，以及支持
  忽略建筑的原版参考高度。
- `src/sim/movement/jumpjet_movement.rs` 与 `src/sim/movement/locomotor.rs`：
  link 时复制的类型标志与目标朝向写入。
- `src/sim/world/jumpjet_cruise.rs`：世界单元格高度与两个全局开关。
- `src/sim/world/display_registry.rs`：Air 图层锁定。
- `src/sim/combat/parallel_fire.rs` 与 `src/sim/combat/world_fire.rs`：把
  Phase 3 决策中的 `OmniFire` 瞄准带到开火访问。
- `tools/spatial_oracle/jumpjet_climb.py`：选中的斜向拐角格的原版地面采样。

## 兼容说明

- 预判用 Phobos 的截断三角函数按整数格步采样；拐角旁格规则已复现，
  `tools/spatial_oracle/jumpjet_climb.json` 对选中的拐角格执行原版地面查询，
  覆盖 level 与桥面用例；完整预判仍是 Phobos 扩展代码，不是重放的 gamemd
  例程。
- `JumpjetClimbIgnoreBuilding=` 是高度规则而非碰撞：低空 Jumpjet 会明显穿
  过建筑，Phobos 文档也是这样描述的。
- `JumpjetRotateOnCrash=` 在 Phobos 中标注为后续可能调整；VERA 跟随当前
  `develop` 行为。
- `JumpjetAllowLayerDeviation=` 只改显示图层；对象排序与目标规则仍用原版
  高度比较。
