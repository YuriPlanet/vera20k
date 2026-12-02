---
layout: default
title: "泰伯利亚之日附着雷"
lang: zh-CN
---

# 泰伯利亚之日附着雷

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

Firestorm 的附着雷无人机（Limpet Drone）会部署成一枚雷，夹住第一辆经过的敌方车辆：车辆减速，攻击者能看到它所看到的，直到一次治疗或维修站把雷取下。尤里的复仇删掉了这段代码及其键。VERA 按 Firestorm 2.0 的方式读取它们。原版 INI 没有设置这些键，所以原版游戏照旧。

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

- 弹头带非零 `LimpetFactor=` 的射击打向单位、步兵、飞机或建筑时，什么也不会发射。射击者的阵营被加入目标的附着雷列表，武器的 `Report=` 在没有位置的情况下播放，射击者被删除：没有死亡、爆炸、碎片或击杀记功。如果该阵营在目标上已有一枚雷，这次射击不产生任何效果，射击者会在下一次射击时再试。
- `LimpetFactor=` 按数字读取并向零截断，所以 `35` 是 35，`35%`（0.35）是 0，即一次普通射击。
- 被附着的车辆速度为 `Speed=` 乘以 `(100 - LimpetFactor) / 100` 再截断；有多枚雷时只有最后一枚的系数生效。步兵、飞机和建筑保持原速。负系数会让车辆加速，与 Firestorm 相同。超过 100 时车辆停住：Firestorm 让数字回绕，然后以荒谬的速度驱动它。
- 每个其阵营附着过某物体的玩家，都能看到该物体所看到的。他们的盟友不能，除非盟友也附着了它。
- 任何治疗（负伤害）或维修站的修理都会取下所有雷，即使满血也一样。部署或取消部署会把雷带到新物体上。
- 维修站接收满血的被附着车辆，就像接收受损车辆一样，与 Firestorm 相同：送到忙碌的维修站就排队等待，已经接触的维修站不会把它拒之门外。维修车与 Firestorm 一样，只能被命令去修受损车辆。
- `AV=yes` 让武器自身的目标搜索只找车辆。
- 车辆可以驶入附着雷地雷的格子，而玩家不能命令雷去攻击：它自己选择目标。
- `IsLimpetDrone=yes` 的车辆把车身绘制成十帧循环，每个游戏帧一帧，无论朝向如何，并且不绘制炮塔。

Firestorm 2.0 证据：`TechnoClass::Fire_At` `0x006301A0`（分支 `0x006301EB..0x0063032A`）；`UnitClass::Get_Max_Speed` `0x00659710` 及其读取者，即 gamemd 的 vt+0x38C 读取者（`FootClass::GetCurrentSpeed` `0x004DB1C3`、`Drive` 制动 `0x004B10AC`、基地防御威胁分数 `0x004D985F`）；`TechnoClass::Look` `0x00638160`（`0x0063829A..0x006382B8`）；`TechnoClass::Take_Damage` `0x006325A0`（`0x006326E1`）；`TechnoClass::Receive_Message` 的 RADIO_REPAIR（`0x0062ABE1`）；维修站的准入 `BuildingClass::Receive_Message`（`0x00426B4A`）与 `UnitClass::Assign_Destination`（`0x00657EA5`），以及维修车在 `UnitClass::What_Action`（`0x00656127`）里的点击测试；无人机用到 `UnitClass::Unlimbo`（`0x0064F83D`）、`UnitClass::AI`（`0x0064E205`）和 Unit SHP 绘制（`0x00652F2D`）；`UnitClass::Try_To_Deploy`（`0x00650D9E`）与 `BuildingClass::Mission_Deconstruction`（`0x004309E1`）；`UnitClass::Can_Enter_Cell`（`0x0065570A`）；`BuildingClass::What_Action`（`0x0042ECC6`、`0x0042EF65`）；`WeaponTypeClass::Allowable_Threat` `0x00681150`；读取者 `WarheadTypeClass::Read_INI` `0x0066EE30`、`BulletTypeClass::Read_INI`（`0x00448027`）、`BuildingTypeClass::Read_INI` `0x00440A40` 与 `UnitTypeClass::Read_INI` `0x0065BBA0`。代码：`sim::limpet`。

VERA 如何映射它：

- Firestorm 每个阵营只保留一位，超过 32 个阵营就用完；VERA 直接保存阵营。
- Firestorm 只有一张地图，即本地玩家的；VERA 让每个玩家的地图获得其阵营所附着物体的视野，并在雷取下时收回。
- 部署或取消部署会在新物体出现之前带走雷，所以它第一次现身就已经包含附着它的玩家。Firestorm 稍后才复制，那个玩家要到下一次视野更新才能透过新物体观察。
- 附着雷分支在 gamemd 于 FireAt 中自己的第一次测试之后运行，因此处于 limbo 的目标不会中雷。普通命令不会向它开火。

未移植：

- 触发事件 55：Firestorm 在雷附着到带标签物体时引发。尤里的复仇的事件 55 是另一个事件，所以泰伯利亚之日地图上的该触发器不会触发。
- 被附着物体的选择提示。Firestorm 给被附着车辆的选择括号帧加 8（车辆为 3，`0x0062C3D3..0x0062C409`），该形状是 SELECT.SHP（在 `0x005879D0` 加载），而不是 PIPBRD.SHP——泰伯利亚之日没有 PIPBRD.SHP。Firestorm 的 SELECT.SHP 有 16 帧，泰伯利亚之日有 8 帧：同样四种括号尺寸重复。它还会用颜色 5 绘制被附着建筑的选择框，其他建筑用 15（`0x0062B122..0x0062B14B`、`0x0062BED0`）。gamemd 不加载 SELECT.SHP，也不绘制建筑选择框；它的血条对车辆取 PIPBRD.SHP 第 0 帧、对步兵取第 1 帧（`DrawHealthBar` `0x006F693F`、`0x006F68AB`），没有附着雷相关项。两种提示都没有可落点，所以被附着的物体看起来和其他物体一样。
- 附着雷地雷上的 EMP。Firestorm 给它一个自己的调用（`0x0042AA70`）来代替 EMP 禁用；VERA 把它当作普通建筑。
- 满血被附着建筑上的修理光标，Firestorm 允许（`TechnoClass::Can_Repair` `0x006321D0`）。修理建筑从不会取下雷。
- 步兵只有 gamemd 允许时才会穿过地雷的格子：Firestorm 的跳过只在车辆的格子测试里，其步兵测试未读取。
