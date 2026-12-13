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
