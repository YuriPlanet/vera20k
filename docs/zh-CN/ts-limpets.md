---
layout: default
title: "泰伯利亚太阳帽贝"
lang: zh-CN
---

# 泰伯利亚太阳帽贝 <a id="tiberian-sun-limpets"></a>

[English](../ts-limpets.md) · **简体中文** · [Deutsch](../de/ts-limpets.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


火风暴的帽贝无人机部署到地雷中，夹住第一辆通过的敌方车辆：车辆减速，攻击者看到它所看到的东西，直到治疗或服务站将帽贝取下。尤里的复仇掉落了密码和钥匙。 VERA 像 Firestorm 2.0 一样读取它们。没有零售 INI 设置它们，所以库存游戏像以前一样玩。

```ini
; RULESMD.INI (or a map), Firestorm's own values
[LIMPY]                  ; a warhead
LimpetFactor=35          ; nonzero: every shot with this warhead is a limpet
Verses=0%,100%,100%,100%,100%

[LimpetBullet]           ; a projectile
Inviso=yes
AV=yes                   ; its weapon looks for vehicles only

[LIMP]
Damage=1
Range=2
Projectile=LimpetBullet
Warhead=LIMPY
Report=LIMPBOM1

[DLIMPET]                ; a building
Primary=LIMP
IsLimpetMine=yes
UndeploysInto=LIMPET

[LIMPET]                 ; a vehicle
DeploysInto=DLIMPET
IsLimpetDrone=yes
```

- 弹头具有非零 `LimpetFactor=` 的射击对单位、步兵、飞机或建筑物不会发射任何子弹。射击者的房子被添加到目标的帽盖上，武器的`Report=`在没有位置的情况下播放，并且射击者被删除：没有死亡，爆炸，碎片或杀戮信用。如果该房子的目标上已经有帽贝，则射击不会产生任何作用，射击者会再次尝试进行下一次射击。
- `LimpetFactor=` 被读取为数字并被截断为零，因此 `35` 是 35，`35%` (0.35) 是 0，一个普通的镜头。
- 受限车辆的速度是其 `Speed=` 乘以 `(100 - LimpetFactor) / 100`，截断；如果有多个帽贝，则最后一个帽贝的因素才重要。步兵、飞机和建筑物保持速度。负面因素会加速车辆加速，如《火焰风暴》中那样。超过 100 时，车辆停止：Firestorm 环绕数字并以荒谬的速度驾驶它。
- 每个房子里有一个物体的玩家都会看到该物体所看到的东西。他们的盟友不会这样做，除非他们也限制了它。
- 任何治疗（负面伤害）或服务站的修理都会使所有帽贝脱落，即使是在完全健康的情况下。部署或取消部署会将帽盖带到新对象。
- 服务站接收一辆完全健康的受限车辆，就像接收一辆损坏的车辆一样，就像火风暴的做法一样：被发送到一个繁忙的站点，等待轮到它，而它已经接触过的站点不会将其拒之门外。就像《火焰风暴》中那样，维修车只能被排序到损坏的车辆上。
- `AV=yes` 使武器自身的目标搜索仅寻找车辆。
- 车辆可以驶入帽贝地雷的牢房，玩家不能命令地雷进行攻击：它会选择自己的目标。
- `IsLimpetDrone=yes` 车辆将其车身绘制为十帧循环，每个游戏帧一帧，无论它面向哪个方向，并且不绘制炮塔。

Firestorm 2.0证据：`TechnoClass::Fire_At` `0x006301A0`（手臂`0x006301EB..0x0063032A`）； `UnitClass::Get_Max_Speed` `0x00659710` 及其读取器，即gamemd 的 vt+0x38C 读取器（`FootClass::GetCurrentSpeed` `0x004DB1C3`、驱动制动`0x004B10AC`、基地防御威胁分数`0x004D985F`）； `TechnoClass::Look` `0x00638160` (`0x0063829A..0x006382B8`); `TechnoClass::Take_Damage` `0x006325A0` (`0x006326E1`); `TechnoClass::Receive_Message` RADIO_REPAIR (`0x0062ABE1`);车厂入场、`BuildingClass::Receive_Message`（`0x00426B4A`）和`UnitClass::Assign_Destination`（`0x00657EA5`），以及`UnitClass::What_Action`（`0x00656127`）维修车辆的点击测试； `UnitClass::Unlimbo` (`0x0064F83D`)、`UnitClass::AI` (`0x0064E205`) 和无人机的单位 SHP 抽签 (`0x00652F2D`)； `UnitClass::Try_To_Deploy` (`0x00650D9E`) 和`BuildingClass::Mission_Deconstruction` (`0x004309E1`)； `UnitClass::Can_Enter_Cell` (`0x0065570A`); `BuildingClass::What_Action` (`0x0042ECC6`, `0x0042EF65`); `WeaponTypeClass::Allowable_Threat``0x00681150`;读者`WarheadTypeClass::Read_INI` `0x0066EE30`、`BulletTypeClass::Read_INI` (`0x00448027`)、`BuildingTypeClass::Read_INI` `0x00440A40` 和`UnitTypeClass::Read_INI` `0x0065BBA0`。代码：`sim::limpet`。

VERA 如何映射它：

- Firestorm 每栋房子保留 1 位，超过 32 栋房子就用完；维拉负责保管房屋。
- Firestorm 有一张地图，是本地玩家的。 VERA 让每个玩家的地图都能看到该玩家的房子所覆盖的东西，并在帽盖脱落时收回视线。
- 在新对象出现之前，部署或取消部署会携带帽贝，因此其第一次显示已经包括帽贝玩家。火焰风暴随后复制了它们，并且该玩家在下一次视野更新中看到了新对象。
- 帽贝手臂在 gamemd 在 FireAt 中进行的第一次测试后运行，因此处于边缘状态的目标不会采取帽贝。普通命令不会向任何人开火。

未移植：

- 触发事件 55，当帽贝附着到带有标签的对象时，Firestorm 将引发该事件。尤里的复仇的事件 55 是一个不同的事件，因此泰伯利亚之日地图上的触发器不会触发。
- 受限的选择提示。 Firestorm 在带帽载具的选择括号框架中添加了 8 个（载具为 3 个，`0x0062C3D3..0x0062C409`），并且该形状是 SELECT.SHP（在 `0x005879D0` 加载），而不是 PIPBRD.SHP，而泰伯利亚之日没有 PIPBRD.SHP。 Firestorm 的 SELECT.SHP 有 16 个框架，Tiberian Sun 有 8 个：重复相同的四个支架尺寸。它还以颜色 5 绘制带帽建筑物的选择框，而其他人则使用 15（`0x0062B122..0x0062B14B`、`0x0062BED0`）。 gamemd 不加载 SELECT.SHP 并且不绘制建筑物选择框；其生命条采用 PIPBRD.SHP 框架 0 表示车辆，1 表示步兵 (`DrawHealthBar` `0x006F693F`, `0x006F68AB`)，没有帽贝术语。两个球杆都没有任何可以着陆的物体，因此带帽物体看起来与其他物体没有什么不同。
- 贝壳地雷上的电磁脉冲。 Firestorm 给它一个自己的调用 (`0x0042AA70`) 来代替 EMP 禁用； VERA 将其视为任何建筑。
- 修复光标位于完全健康的受限制建筑物上，这是 Firestorm 允许的 (`TechnoClass::Can_Repair` `0x006321D0`)。修复建筑物永远不会移除帽贝。
- 只有在 gamemd 允许的情况下，步兵才会穿过地雷的单元：Firestorm 的翻斗仅在车辆的单元测试中，并且未读取其步兵测试。
