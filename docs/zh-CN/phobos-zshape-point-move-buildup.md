---
layout: default
title: "建筑建造中的 ZShapePointMove"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 建筑建造中的 ZShapePointMove

建筑在显示建造（放置）或出售（变卖、反部署）动画时，原版会丢弃
`ZShapePointMove=`。`ZShapePointMove.OnBuildup` 让这两种过程继续使用该偏移，
因此需要 Z 形修正的建筑在生长和出售过程中也能保持正确的景深位置。

```ini
[BuildingType]                         ; artmd.ini
ZShapePointMove.OnBuildup=             ; 布尔值，默认 false
```

该键从建筑的 ART 段读取，所有构建都会解析。为 true 时，建造和出售期间照常应用
该类型自己的 `ZShapePointMove=`；为 false、缺失或无效时，原版行为保持不变。
ART 键本身不决定 Phobos 开关，因此只设置此键的模组还需要
`[General] Phobos=yes`（或其他 Phobos 规则键）。该键不会额外增加偏移。

## 原生位置

- `BuildingClass::DrawIt` 在 `0x0043D6DB` 读取任务。`0x0043D6E5` 比较建造
  （Construction，`0x12`），`0x0043D6EA` 比较出售（Selling，`0x13`）；两者都会
  跳到 `0x0043D712` 的 Skip。其他任务都到达 `0x0043D6EF` 的 Apply，把
  `BuildingType+0x1530`（即 `ZShapePointMove` 的 X/Y 对）加到 BUILDNGZ 原点。
- Phobos 的 `BuildingClass_Draw_ZShapePointMove` 在 `0x0043D6E5` 挂钩五个字节
  （`src/Ext/Building/Hooks.cpp:364-379`）。它询问
  `ZShapePointMove_OnBuildup`：true 从 `0x0043D6EF` 的 Apply 继续，false 从
  `0x0043D712` 的 Skip 继续。`Body.cpp:375` 读取
  `"ZShapePointMove.OnBuildup"`，`Body.h:64` 将默认值设为 false。
- VERA 把该键读入 `ArtEntry::z_shape_point_move_on_buildup`
  （`src/rules/art_data.rs`）。`building_zshape_point_move`
  （`src/app/presentation/instances/shp.rs`）只在 `RuleSet::phobos()` 开启、类型
  带有该键、且建筑处于建造或出售任务时保留 ART 偏移。原版、或 Phobos 未开该键
  时，这两个任务仍返回零。

该键只影响绘制。与 `ZShapePointMove` 本身一样，它不进入 `config_hash`，也不进入
多人规则摘要。
