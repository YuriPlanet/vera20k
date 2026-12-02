---
layout: default
title: "SHP 建筑炮塔"
lang: zh-CN
---

# SHP 建筑炮塔

当建筑类型设了 `TurretAnimIsVoxel=yes` 时，建筑炮塔是体素模型。没有该键时，`TurretAnim=` 指定的是一个含 32 个朝向帧的普通动画，显示在建筑的 9 号动画槽里。这是 `gamemd` 原有的行为；没有原版建筑用到它，只有模组和地图会走到这条路径。

```ini
[SOMEBASE]                    ; rules: a BuildingType
Turret=yes
TurretAnim=SOMETUR            ; a name from [Animations]
TurretAnimDamaged=SOMETURD    ; 可选；省略时用普通名称
TurretAnimX=0                 ; 相对建筑绘制原点的像素偏移
TurretAnimY=0
TurretAnimZAdjust=-15
TurretAnimYSort=0
```

以上键全部从建筑的规则段读取，美术文件里的 `TurretAnim` 不被读取。名字未列入 `[Animations]`，或其 SHP 不被任何 MIX 收录，建筑就没有炮塔图像。

## 帧顺序

动画不会播放。建筑每帧把对应朝向的帧写进去，并停住自己的帧步进。设 `bucket` 为 32 档朝向（0 = 北，8 = 东，16 = 南，24 = 西）：

```
frame = (28 - bucket) & 31
```

因此第 0 帧朝西北（在屏幕上就是正上方），环逆时针推进：28 为北，20 为东，12 为南，4 为西。SHP 若带阴影帧，阴影帧排在 32 个朝向帧之后。

## 原生位置

- `BuildingTypeClass::ReadINI` `0x00464450..0x00464647` 从规则 INI 读取这些键。
- Grand_Opening `0x00446580..0x004466D5` 在建筑第一次打开时，为带炮塔、且不是 `TurretAnimIsVoxel` 的建筑创建 9 号槽动画。
- 帧取自 `0x007F4890` 处的表，写入点是 `0x004466BE`（Grand_Opening）、`0x0045127F`（每帧）和 `0x0044FE10`（地图加载）。

在 VERA20K 中，读取行的是 `rules::art_data::building_turret_anim_config`，打开动画的是 `Simulation::open_turret_anim`，写帧的是 `Simulation::aim_building_turret_anim`。

## 未完成

- 不读取 `TurretAnimGarrisoned=`；驻军建筑仍用常规炮塔动画。
- 地图加载时的那次写入不是单独步骤；首帧的逐帧写入会设成同一帧。
