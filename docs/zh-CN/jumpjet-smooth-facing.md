---
layout: default
title: "平滑的 Jumpjet 面"
lang: zh-CN
---

# 平滑的 Jumpjet 面 <a id="smooth-jumpjet-facing"></a>

[English](../jumpjet-smooth-facing.md) · **简体中文** · [Deutsch](../de/jumpjet-smooth-facing.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


VERA 选项，默认关闭。关闭后，夜鹰等跳跃喷气机单位会像原版游戏中一样转动。

```ini
[JumpjetControls]
SmoothFacing=yes   ; default no
```

mod的`rulesmd.ini`或地图可以设置它。在在线游戏中，每个玩家都需要相同的规则，规则兼容性检查会比较这些规则。

## 原版是做什么的 <a id="what-the-original-does"></a>

喷气式飞机有两个航向：它的机身和它的运动装置。当它移动时，运动机的航向会在每一帧中一步复制到身体上（`JumpjetLocomotionClass::Update_Coordinates_And_Altitude`，`0x0054D67B..0x0054D692`）。这就产生了三个突然的转变：

- **第一次起飞：** 当装置制造时，机头的航向从东方开始（`Link_To_Object`，`0x0054AE19`），因此机身在转向其航线之前会向东猛冲。
- **卸载：** 卸载任务将主体一步转向其出口方向（`Do_Turn`、`0x0054B6E0`），使运动机的航向保持原样。
- **下一次起飞：** 机头的旧航向被复制回机身（`Process` 在 `0x0054AEF0` 处运行更新，在 `0x0054B046` 的状态 0 为机头提供机身航向之前）。

## 选项发生了什么变化 <a id="what-the-option-changes"></a>

- 在地面上，机车的航向不会复制到车身上。然后从机体的航向开始起飞，机体转向 `JumpjetTurnRate=` 处的航向。
- 对于卸载，跳跃式喷气机的机身在 `ROT=` 处转向出口方向，而不是一步转向。乘客们像以前一样离开，按照每个人下车时尸体的航向。

未更改：在飞行中转弯，以及面对地面上的跳跃式喷气机的其他命令的转弯（一个简单的部署器，团队脚本动作 42）。

代码：`src/sim/movement/jumpjet_flight.rs` 中的`update_coordinates_and_altitude` 和`src/sim/transport_unload.rs` 中的`unit_mission_unload`。
