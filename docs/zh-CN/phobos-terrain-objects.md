---
layout: default
title: "地形对象的损伤帧、倒塌动画与可通行/可建造"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 地形对象的损伤帧、倒塌动画与可通行/可建造

这些 `TerrainType` 键是 Phobos 读取的；任一键都会为本局打开 Phobos 开关。开关关闭时，游戏仍只显示原版的一血损伤帧，并在致命伤害调用内立即 UnInit。

## 损伤帧与倒塌动画

```ini
[AudioVisual]
ConditionYellow.Terrain=  ; 浮点数，默认取 [AudioVisual] ConditionYellow

[SOMETERRAINTYPE]         ; TerrainType
HasDamagedFrames=false    ; 布尔值
HasCrumblingFrames=false  ; 布尔值
CrumblingSound=           ; 音效条目
AnimationLength=          ; 整数，可选
```

`HasDamagedFrames` 把原版 `Health < 2` 的绘制判定换成 `Health / Strength <= ConditionYellow.Terrain`（`TerrainClass_Draw_PickFrame @ 0x0071C1FE`）。静态地形使用损伤帧 1；动画地形绘制 `Stage + AnimationLength * HasDamagedFrames`，并在 `AnimationLength`，或缺省时的 `Frames / (2 * (HasDamagedFrames + 1))` 处重置 Stage（`TerrainClass_AI_Animated @ 0x0071C84D`）。

`HasCrumblingFrames` 让零血对象保留在 Logic 中，而不是在伤害调用里执行普通的致命 UnInit（`TerrainClass_TakeDamage_NowDead_Add @ 0x0071BB2C`）。倒塌从 `Stage = 0` 和两帧计时开始（`TerrainClass::Start_To_Crumble @ 0x0071C8E0`）；`TerrainClass_AI_Crumbling @ 0x0071C812` 每两帧推进一次 Stage，当 `Stage + 1 == Frames / 2` 时移除对象。`CrumblingSound` 在倒塌开始时播放一次；摧毁动画和摧毁音效在倒塌帧结束后才播放。

倒塌期间，静态绘制为 `1 + Stage`，动画绘制为 `AnimationLength * (HasDamagedFrames + 1) + 1 + Stage`（`0x0071C1FE`）。VERA 的终点判定用 `>=` 而不是 Phobos 的精确 `==`，这样显式 `AnimationLength` 已越过中点时，零血对象不会永远卡在 Logic 里。

## 可通行与可建造

```ini
[General]
Terrain.IsPassable=false      ; 布尔值
Tibtree.IsPassable=false      ; 布尔值
Terrain.CanBeBuiltOn=false    ; 布尔值
Tibtree.CanBeBuiltOn=false    ; 布尔值

[SOMETERRAINTYPE]             ; TerrainType
IsPassable=                   ; 布尔值
CanBeBuiltOn=                 ; 布尔值
```

类型键缺省时，`SpawnsTiberium=yes` 取 `Tibtree.*` 一对，否则取 `Terrain.*` 一对。

`IsPassable=true` 跳过占位位写入（`TerrainClass_SetOccupyBit_PassableTerrain @ 0x0071C110`），因此格子投影出的地形占位位保持为零，单位可以进入。未强制攻击时，移动光标取代攻击光标（`TechnoClass_WhatAction_PassableTerrain @ 0x007002E9`）；地面移动准入会跳过该对象（`CellClass_CheckPassability_PassableTerrain @ 0x00483DDF`、`UnitClass_CanEnterCell_PassableTerrain @ 0x0073FB71`）。

`CanBeBuiltOn=true` 允许在放置建筑时忽略该对象，普通建筑和墙都适用；建筑放下后会把对象从格子里移除（`0x0047C640`、`0x005684B1`、`0x005FD2B6`）。对象在移除前保留自己的身份。

## 残留

- Phobos 的静态倒塌绘制就是字面上的 `1 + Stage`，即使设置了 `HasDamagedFrames`。因此倒塌第一帧会与静态损伤帧重叠；VERA 复刻这一布局，没有另造偏移。
- VERA 没有移植 Phobos `FindBuildLocation` 的 `EvaluatingBuildLocation` 标志。玩家和 AI 放置共用的 `is_clear_to_build` 已处理可建造地形，但绕过该所有者的 AI 选址路径仍会把地形对象当作阻挡。
- 建筑放下时 Phobos 先用 `TerrainTypeExt::FindCustomFoundationTerrain` 定位与地基匹配的 `HasCustomFoundation` 地形，回退分支只移除不带该标志的格首地形（`0x005684B1`、`0x005FD2B6`）。VERA 按地基覆盖的格子移除格首的可建造地形，因此当地形带 `HasCustomFoundation` 时被移除的对象可能与 Phobos 不同。
- 激光栅栏的放置预览没有绘制可建造地形（Phobos `TacticalClass_DrawLaserFencePlacement_BuildableTerrain @ 0x006D57C1` 未移植），预览仍把该格当作被占据。
- 倒塌开始时 Phobos 还会 `Mark(Change)` 并 `Disappear(true)`（`0x71BB2C`）。VERA 保留对象的格子占用位和可选中性直到倒塌结束，因为本仓库没有可核对的 `Disappear` 语义；如果该调用其实会清掉占位，单位在倒塌期间就应该能穿过这一格。
- Phobos `TerrainClass_FireOut_Crumbling @ 0x0071C6EE` 会在最后一帧火焰动画离开时，为尚未倒塌的 `HasCrumblingFrames` 地形启动倒塌；VERA 只在致命伤害里启动，所以烧完却仍活着的地形会留在原地。

这些字段保留在规则所有者上，并且只在 Phobos 开关打开时进入模拟配置哈希。存档记录运行时开关，而不是构建能力。
