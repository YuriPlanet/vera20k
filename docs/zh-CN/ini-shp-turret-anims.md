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

未开启 Phobos 时，动画不会播放。建筑每帧把对应朝向的帧写进去，并停住自己的帧步进。设 `bucket` 为 32 档朝向（0 = 北，8 = 东，16 = 南，24 = 西）：

```
frame = (28 - bucket) & 31
```

因此第 0 帧朝西北（在屏幕上就是正上方），环逆时针推进：28 为北，20 为东，12 为南，4 为西。SHP 若带阴影帧，阴影帧排在 32 个朝向帧之后。

## Phobos 多帧动画块

开启 Phobos 后，六个 BuildingType 键把朝向帧环分成最多四个动画块。SHP 必须按以下顺序排列，每个朝向在每个块中占 32 帧：

1. 空闲
2. 低电空闲
3. 开火
4. 低电开火

```ini
[SOMEBASE]
TurretAnim.IdleFrames=1              ; 每个朝向的空闲帧数，默认 1
TurretAnim.LowPowerIdleFrames=0      ; 默认 0
TurretAnim.FiringFrames=0            ; 默认 0
TurretAnim.LowPowerFiringFrames=0    ; 默认 0
TurretAnim.IdleRate=1                ; 空闲帧之间的游戏帧数，默认 1
TurretAnim.FiringRate=1              ; 开火帧之间的游戏帧数，默认 1
```

帧数为 0 的块不占帧，直接跳过。`LowPowerIdleFrames=0` 时回退到普通空闲块；
`FiringFrames=0` 时高电攻击不会启动开火块。给定朝向的帧索引
（同上文的 `(28 - bucket) & 31`）和所选块的帧数，SHP 帧为：

```
frame = block_start + facing * frames_in_block + block_frame
```

块起点依次累加：空闲块从 0 开始，低电空闲块在 `32 * IdleFrames` 之后，开火块在
`32 * (IdleFrames + LowPowerIdleFrames)` 之后，低电开火块在前三个块之后。空闲块
只有多于 1 帧时才推进；开火块每个速率计 tick 推进一次。速率小于 1 时按 1 个游戏帧处理。

建筑攻击且武器通过开火检查时启动开火块，位置在原版 `FireAt` 调用之前。即使武器被
延迟开火计时器挡住，开火帧仍会循环，因此把 `FiringFrames` 设为延迟时长可以做出
“预开火动画”。开火块播完最后一帧后回到空闲。

低电指建筑的 Stuff 标志关闭或建筑离线。开火块进行中遇到低电时使用
`LowPowerFiringFrames`；该块为 0 时回退到低电空闲块，低电空闲块也为 0 时回退到
普通空闲块。

## 原生位置

- `BuildingTypeClass::ReadINI` `0x00464450..0x00464647` 从规则 INI 读取原版的
  `TurretAnim`、`TurretAnimDamaged`、`TurretAnimX`、`TurretAnimY`、
  `TurretAnimZAdjust`、`TurretAnimYSort` 和 `TurretAnimIsVoxel`。
- Phobos `BuildingTypeExt::ExtData::LoadFromINIFile` 读取六个
  `TurretAnim.*` 帧块与速率键。
- Grand_Opening `0x00446580..0x004466D5` 在建筑第一次打开时，为带炮塔、且不是 `TurretAnimIsVoxel` 的建筑创建 9 号槽动画。
- 帧取自 `0x007F4890` 处的表，写入点是 `0x004466BE`（Grand_Opening）、`0x0045127F`（每帧）和 `0x0044FE10`（地图加载）。
- 开启 Phobos 后，`0x00451242` 把每帧写入交给 `BuildingExt::GetTurretFrame`；`0x0044B6C7` 在原版 `FireAt`（`0x0044B6D0`）之前启动开火块。

在 VERA20K 中，读取行的是 `rules::art_data::building_turret_anim_config`，打开动画的是
`sim::building_art::open_turret_anim`，写帧的是
`sim::building_art::aim_building_turret_anim`，启动开火块的是
`sim::building_art::begin_building_turret_anim_firing`。六个 Phobos 字段位于
`rules::object_type::ObjectType`。

## 未完成

- 不读取 `TurretAnimGarrisoned=`；驻军建筑仍用常规炮塔动画。
- 地图加载时的那次写入不是单独步骤；首帧的逐帧写入会设成同一帧。
- Phobos 会保存炮塔动画阶段。VERA 把它当作绘制缓存，不写入存档布局，因此在
  开火块进行中存档再读档会从空闲块重新开始。触发：开火中存档/读档；影响：开火
  循环重新开始；没有任何游戏规则读取该状态。
