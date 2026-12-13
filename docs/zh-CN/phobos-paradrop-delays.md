---
layout: default
title: "可选的 Phobos 空投投放间隔"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 空投投放间隔

这个 Phobos 功能包含在每种构建中。空投飞机的每次 Overfly 访问都会在 `5` 帧后返回，`Mission_ParadropOverfly`（`0x00415960`）就按这个间隔回来投放下一个单位。下面的键可以全局或按 `AircraftType` 改写这个间隔。原版游戏或 `[General] Phobos=no` 在两个返回值上都保持 5 帧。

在 `rulesmd.ini` 中：

```ini
[General]
ParadropDelay=5                   ; 两次投放之间的帧数
ParadropEndDelay=5                ; 投完最后一个单位后的帧数

[PDPLANE]                         ; 任意 AircraftType
ParadropDelay=                    ; 整数或 none；缺省继承 [General]
ParadropEndDelay=                 ; 整数或 none；缺省继承 [General]
```

两个全局键都是 Phobos 输入：任意一个都会为本局打开 Phobos，效果同 `[General] Phobos=yes`；机型上的键也一样。全局键是 `Valueable<int>`：缺省、空值或无法解析的值保留 `5`。类型字段是 `Nullable<int>`：`<default>`、`none` 或 `<none>` 会清除覆盖并继承全局值，无法解析的值保留此前的值。类型键只从 `[AircraftType]` 段读取；同名键写在载具或步兵段里会被忽略，也不会打开 Phobos。

Phobos 的钩子替换 `0x00415A00` 处的 `MOV EAX,5`——即刚执行完 `Drop_Payload`（`0x004159FB`）的那次 Overfly 访问的返回值。它在投放之后读取 `Passengers.NumPassengers`：还有乘客就返回机型或全局的 `ParadropDelay=`；已经没有乘客则返回 `ParadropEndDelay=`，该值为负时返回 `INT32_MAX`。处理函数另外两个返回值（`0x004159BE` 超出半径的那次访问，以及 `0x00415A39` 放弃退出）仍为 5 帧，所以间隔只紧跟一次投放。

因此负的 `ParadropEndDelay=` 会让任务不再回来：飞机保持 Overfly 任务、已锁定的朝向和目标，直线飞出去。Phobos 还让 `FlyLocomotionClass` 的边缘检查（`0x004CD510`）接受这种飞机：在战场之外，它把 `CurrentMission == Retreat` 当作“弹出剩余乘客并 UnInit 该机”的情形，而 `0x004CD54C` 的第二个钩子把这个条件扩展到载荷为空、结束间隔为负的 Overfly 飞机。飞机于是在直线越过边界处离开地图，而不是再绕一圈或等待地图边缘规则。

`RuleSet::phobos()` 打开时，VERA 由 `overfly` 通过 `drop_delay_frames` 返回投放访问的帧数；Phobos 关闭时该访问仍是 5 帧。移除逻辑是 `remove_aircraft_off_map` 中的一个分支（`paradrop_flies_off_map`），因为 `AircraftClass::AI` 的谓词（`0x0041B890`）仍然拒绝两个空降任务，Phobos 也没有改动它。直线飞行本身不需要新代码：每次 Overfly 访问都会置位飞机动作锁存，而 `FlyRuntime::write_target_speed` 不会让带锁存的飞机为目的地减速，所以不再回来的任务会保持全速直飞，由上面的分支移除。

投放间隔会决定单位何时落地，所以全局值和每个写入的机型覆盖都会以 `phobos-paradrop-delay-v1` 进入 `RuleSet::simulation_config_hash`；默认值不添加标签。

## 残余

VERA 在 `AircraftClass::AI` 这一步执行该移除，位于该对象的任务分派之后；原版的移动器边缘检查则在同一帧中更早运行。两种情形下飞机都是在战场之外的第一次 AI 访问被移除，可见飞行帧数没有差别。

原版边缘检查还会在 UnInit 之前弹出飞机仍携带的乘客；Phobos 的条件要求载荷为空，这个分支到不了本例，VERA 在这里不建模它。

本功能不加载 Phobos DLL，也不构成完整的 mod 兼容性。
