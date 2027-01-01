---
layout: default
title: "平滑的喷气机朝向"
lang: zh-CN
---

# 平滑的喷气机朝向

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

VERA 选项，默认关闭。关闭时，夜鹰这类喷气机单位与原版一样转向。

```ini
[JumpjetControls]
SmoothFacing=yes   ; 默认 no
```

mod 的 `rulesmd.ini` 或地图可以设置它。联机对局中每位玩家都需要相同的规则，规则兼容性检查会比较这些规则。

## 原版是怎么做的

喷气机有两个朝向：机身自己的，和它移动器自己的。移动期间，移动器的朝向每帧一步复制到机身上（`JumpjetLocomotionClass::Update_Coordinates_And_Altitude`，`0x0054D67B..0x0054D692`）。这会造成三次突兀的转向：

- **第一次起飞：** 单位刚造出来时，移动器的朝向是东（`Link_To_Object`，`0x0054AE19`），于是机身先猛地对齐到东，再转向自己的航线。
- **卸载：** Unload 任务一步就把机身转到出口方向（`Do_Turn`，`0x0054B6E0`），移动器的朝向却留在原处。
- **下一次起飞：** 移动器那个旧朝向又被复制回机身（`Process` 在 `0x0054AEF0` 处运行更新，早于 `0x0054B046` 处状态 0 把机身朝向交给移动器）。

## 这个选项改了什么

- 在地面上时，移动器的朝向不再复制到机身。起飞就从机身当前的朝向开始，机身再按 `JumpjetTurnRate=` 转向航线。
- 卸载时，喷气机机身按自己的 `ROT=` 转向出口方向，不再一步到位。乘客仍照旧下车，各自按下车那一刻的机身朝向离开。

开启 Phobos 时，即使不开本选项，卸载转向也是逐渐的，移动器的朝向会随机身一起转动（虚表项 `0x7ECDB4`），因此下次起飞会保持该朝向。

未作改动：飞行中的转向，以及其他命令在地面上让喷气机转向的情形（如简单部署器、小队脚本动作 42）。

代码：`src/sim/movement/jumpjet_flight.rs` 中的 `update_coordinates_and_altitude`，以及 `src/sim/transport_unload.rs` 中的 `unit_mission_unload`。
