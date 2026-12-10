---
layout: default
title: "可选的 Phobos 按所属方雷达隐形"
lang: zh-CN
---

# 可选的 Phobos 按所属方雷达隐形

`RadarInvisible=` 会隐藏某类型的实时雷达像素，但原版总是只对所属方及其盟友之外的所有所属方隐藏。这个 Phobos 键指定哪些所属方对它保持不可见：`enemies` 只对敌人隐藏，`none` 对所有人显示，依此类推。它在每个构建中都生效：规则、模式或地图里的这个键会为整局打开 Phobos（见 [Phobos 开关](phobos.md#the-phobos-switch)）。

```ini
[SOMETECHNO]                    ; TechnoType
RadarInvisible=yes              ; 必需：没有它，这个键不起作用
RadarInvisibleToHouse=enemies   ; none、owner/self、allies/ally、team、
                                ; enemies/enemy、others、all
```

值是以逗号分隔的所属方列表；每个标记增加一项：

- `owner` / `self`：对象自己的所属方，因此所属方也看不到这个点。
- `allies` / `ally`：与对象所属方结盟的所属方。
- `team`：`owner` 与 `allies`。
- `enemies` / `enemy`：既非所属方也未结盟的所有所属方。
- `neutral`：规则中设置 `MultiplayPassive=` 的所属方（游戏的中立与特殊所属方）；Phobos 在结盟判断前先检查它。
- `others`：`allies` 与 `enemies`，即除所属方以外的所有所属方。
- `all`：所有所属方，包括中立所属方。
- `none`：没有所属方，因此像素始终绘制。

没有任何规则层提供可读值时，默认是 `enemies`，也就是原版 `RadarInvisible` 的表现。`<default>` 会清空该值；空值或无法识别的标记则被忽略（保留原值）。

判断方向是从对象所属方指向查看的玩家，与 Phobos 的
`EnumFunctions::CanTargetHouse(flags, pTechno->Owner, HouseClass::CurrentPlayer)`
一致。原版的 `PlayerPtr->Is_Ally_ByObject` 方向相反，所以在单向结盟时两者答案不同；游戏设置的互相结盟下两者一致。`RadarVisible=` 无法恢复这个判断隐藏的像素；战争迷雾和“无足轻重”判断保持不变。

来源：`TechnoTypeExt::RadarInvisibleToHouse`（`src/Ext/TechnoType/Body.cpp`、
`Body.h`）读取该键；`RadarClass_ProcessPoint_RadarInvisible`
（`src/Ext/Techno/Hooks.cpp`）在 `0x655DDD`（六个字节）处挂钩，覆盖
`RenderCellPixel` 的整个 `RadarInvisible` 判断，隐藏像素时返回 `0x655E66`，否则返回 `0x655E19` 继续后续检查。

## VERA20K 的实现位置

- `src/rules/object_type.rs` 与 `src/rules/object_type/reader.rs` —— 按类型读取
  `RadarInvisibleToHouse`，并登记为 Phobos 输入。
- `src/render/radar/tracker.rs` —— 应用该键的实时像素门。

## 残余差异

- 本页只覆盖 Phobos 的 `TechnoType` 键。Phobos 另有 `TerrainType` 的
  `RadarInvisible` 构造/小地图修复（`TerrainTypeExt` 构造与 `CellClass`
  地形颜色挂钩），属于另一项移植，这里没有改动。
- Phobos 在结盟判断前用 `HouseClass::IsNeutral` 检查中立查看者；VERA 从查看者所属方读取同一个 `MultiplayPassive=` 事实，因此 `neutral` 和 `all` 会对中立与特殊所属方隐藏。
- 该值会为每个 `ObjectType`（建筑、步兵、载具和飞行器）读取；只有实时像素门使用它，注册与发现路径保持原版行为。
