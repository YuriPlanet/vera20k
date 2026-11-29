---
layout: default
title: "SHP 建筑炮塔"
lang: zh-CN
---

# SHP 建筑炮塔 <a id="shp-building-turrets"></a>

[English](../ini-shp-turret-anims.md) · **简体中文** · [Deutsch](../de/ini-shp-turret-anims.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当建筑炮塔的类型设置为 `TurretAnimIsVoxel=yes` 时，它就是体素模型。如果没有该键，`TurretAnim=` 会命名一个具有 32 个面向帧的普通动画，如建筑物的动画槽 9 中所示。这是原始的 `gamemd` 行为；没有零售建筑使用它，因此只有模组和地图才能到达它。

```ini
[SOMEBASE]                    ; rules: a BuildingType
Turret=yes
TurretAnim=SOMETUR            ; a name from [Animations]
TurretAnimDamaged=SOMETURD    ; optional; the normal name when left out
TurretAnimX=0                 ; pixel offsets from the building's draw origin
TurretAnimY=0
TurretAnimZAdjust=-15
TurretAnimYSort=0
```

所有这些都是从建筑物的规则部分读取的。艺术文件中的`TurretAnim`未被读取。未在 `[Animations]` 中列出的名称，或者其 SHP 档案中没有保存的名称，离开建筑物时将没有炮塔图片。

## 帧顺序 <a id="frame-order"></a>

动画不播放。建筑物的每一帧都会将其标题的帧写入其中并停止其帧步骤。使用 `bucket` 32 步航向（0 = 北，8 = 东，16 = 南，24 = 西）：

```
frame = (28 - bucket) & 31
```

因此，第 0 帧指向西北（屏幕上正上方），环逆时针旋转：28 为北，20 为东，12 为南，4 为西。阴影框，如果 SHP 有的话，遵循 32 个面对框。

## 本地站点 <a id="native-sites"></a>

- `BuildingTypeClass::ReadINI` `0x00464450..0x00464647` 从规则 INI 中读取密钥。
- Grand_Opening `0x00446580..0x004466D5` 会在建筑物第一次打开时为具有炮塔且不是 `TurretAnimIsVoxel` 的建筑物构建 slot-9 动画。
- 该帧来自 `0x007F4890` 处的表格，写在`0x004466BE` (Grand_Opening)、`0x0045127F` (每一帧) 和`0x0044FE10` (地图加载)。

在VERA20K中，行是`rules::art_data::building_turret_anim_config`，开口是`Simulation::open_turret_anim`，帧写入是`Simulation::aim_building_turret_anim`。

## 未完成 <a id="not-done"></a>

- `TurretAnimGarrisoned=` 未读取；驻防建筑保持其正常的炮塔动画。
- 映射加载写入不是一个单独的步骤；每帧写入都会在第一个游戏帧上设置相同的帧。
