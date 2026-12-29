---
layout: default
title: "自定义兵营出兵格"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义兵营出兵格

原版 `BuildingClass::GetDockCellForObject` 调用
`BuildingClass::FindExitCell`（`0x0044EFB0` / `0x0044EFD8..0x0044F13B`）。
当生产建筑带有 `GDIBarracks=yes`、`NODBarracks=yes` 或 `YuriBarracks=yes`
时，它会在海军、请求格和地基扫描之前先尝试对应标志的固定格：

| 标志 | 相对建筑地图坐标的格偏移 |
| --- | --- |
| `GDIBarracks=yes` | `(1, 2)` |
| `NODBarracks=yes` | `(2, 2)` |
| `YuriBarracks=yes` | `(2, 1)` |

Phobos 增加了一个按建筑设置的偏移；不写该键时保留全部原版分支。

```ini
[BuildingType]                 ; rulesmd.ini，或地图自带的类型数据
BarracksExitCell=1,0           ; X,Y 偏移，不写则沿用原版
```

| 键 | 默认 | 作用 |
| --- | --- | --- |
| `[BuildingType] BarracksExitCell` | 未设置（原版） | 相对建筑地图坐标的首选停靠格偏移 |

设置该键后：

- `FindExitCell` 只尝试 `(map_x + X, map_y + Y)`。若该格合法，且移动对象的
  `IsCellOccupied(..., true)` 返回 `Move::OK`，搜索直接采用该格。
- 若该格非法或已被占用，搜索会从三个原版标志格之后继续（`0x44F13B`），
  接着走海军、请求格和地基扫描；**不会**回落到 `GDIBarracks`、
  `NODBarracks` 或 `YuriBarracks`。
- `BuildingClass::ExitObject` 的步兵出口会把类型的 `ExitCoord` 加到搜索实际选中的
  停靠格（`0x444B83`），不再只对原版首选格生效；通用和陆地出口仍按原版条件
  判断 `ExitCoord`。
- Jumpjet 状态 1 的工厂接触判定（`0x54BC99`）会在接触类型设置了
  `BarracksExitCell=` 时发送 `INotifyProc::Notify(0x117B, 0)`，即使它没有
  `WeaponsFactory=`、`GDIBarracks=`、`NODBarracks=` 或 `YuriBarracks=`。

值类型是 `Point2D`：两个整数都解析成功才会生效；`<default>` 和 `none`
清除该值。这个键只从 `[BuildingType]` 读取；写在其他类型上的同名键会被忽略，
也不会打开 Phobos。`[General] Phobos=no` 与玩家端的 Phobos 设置都会保持原版
行为。

原生钩子：`BuildingClass_FindExitCell_BarracksExitCell` `0x44EFD8`
（`SkipGameCode 0x44F13B`、`ReturnFromFunction 0x44F037`）；
`BuildingClass_ExitObject_BarracksExitCell` `0x444B83`
（`SkipGameCode 0x444C7C`）；
`JumpjetLocomotionClass_Ascending_BarracksExitCell` `0x54BC99`
（`Continue 0x54BCA3`）。

## 卡在战车工厂里的载具

Phobos 还会让载具离开战车工厂（`WeaponsFactory=yes`）。这些规则都没有对应的键，开启 Phobos 即生效。它们依据 Phobos 的 `develop` 分支；0.4.0.2 版的做法是每 15 帧查找一次卡住的载具。

- 仍在建造动画中的战车工厂不放出载具（`0x004444A0`）。造好的载具改从另一座空闲战车工厂离开，没有则等待。那座工厂须为同一类型；使用 Ares 时，`Factory=`、`Naval=` 相同且载具的 `CanBeBuiltAt` 允许的类型也可以。原版会把它放进未建成的建筑，使其卡在里面。
- 战车工厂放完载具、关好门后，会在门与出口格之间查找静止的己方载具（`0x0044E260`），为最靠近门的一辆重新开门，让它开到门口，然后再查一次。原版中，在开门前就被命令离开的坦克会留在工厂里，之后也不再听从命令。有 Phobos 时它能出来，但第一次的命令会丢失。如果玩家恰好在工厂查找的那一帧给它下命令，它要等到下一次放车。超时空矿车仍会留在里面：它的移动方式总会报告一个目的地，工厂不认为它卡住。
- 正在离开的载具如果在仍与工厂相连时停下，工厂会再次清空门前的格子并让它继续前进（`0x0044E202`）。原版会一直开着门等待。
- 只有当载具即将驶过门前的格子时，工厂才会让那里的单位让开（`0x0044955D`）。载具已被命令离开时不清，`JumpJet=yes` 且 `BalloonHover=yes` 的类型也不清。

卡住的载具如果被派往维修厂或精炼厂，会与那座建筑建立联系，并拒绝工厂的联系。与 Phobos 相同，工厂随后会反复开关门，放不出任何载具，直到这辆载具收到移动命令。

在 [RA2 模式](ra2-mode.md)下，`0x0044E202` 这条规则不能让载具动起来：那里的工厂只允许载具驶向再往外一格。

工厂在开门途中被占领时，留在里面的载具仍属于原来的所有者，Phobos 不处理它。

第一条的实现位于 `sim/production/production_queue.rs`，其余位于 `sim/world/techno_ai/building_missions.rs`。[修正原版游戏性 bug](original-bug-fixes.md) 对未建成和被占领的战车工厂另有修正。两者同时开启时，未建成的工厂会把载具留到自己建成，不会转给另一座工厂。
