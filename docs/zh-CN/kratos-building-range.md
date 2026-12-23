---
layout: default
title: "可建造范围"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 可建造范围（BuildingRange）

Kratos 在放置建筑时按建筑类型绘制一段围绕地基的可建造范围：

```ini
[AudioVisual]
BuildingRange.Mode=LINE
BuildingRange.Color=254,254,254
BuildingRange.Dashed=yes
BuildingRange.SHP=placerange.shp
BuildingRange.ZeroFrameIndex=0

[YARD]
BuildingRange.Mode=SHP
BuildingRange.ZeroFrameIndex=2
```

- `[AudioVisual] BuildingRange.*` 是全局默认值；每个建筑类型先继承它，再读取本节中的同名键。只有 `BuildingType` 会读取这些键；写在步兵、车辆或飞机 section 里的同名键无效，也不会单独启用 Kratos。
- `Mode=` 接受 `LINE`、`CELL` 或 `SHP`，按首字母（大小写不敏感）解析；默认 `NONE`（不绘制），无法识别的值保留之前的值。`NONE` 只是构造函数默认值，解析器并不识别它，因此全局开启后单个建筑写 `BuildingRange.Mode=NONE` 不能关闭绘制。范围覆盖地基四周 `Adjacent + 1` 格；四角格坐标按原生 `CellStruct` 的 16 位有符号回绕。
- `LINE` 在地基矩形四角之间绘制四条线。角点取该格中心的地面高度（格不存在时取高度 0），再按原生 ±128 lepton 偏移到网格顶点，投影到战术视图。
- `CELL` 逐格绘制菱形边框，跳过有坡度的格（`SlopeIndex != 0`）；格中心高度使用桥面高度（若有）。只访问位于战术可视区域内的有效地图格。
- `SHP` 在每个可见有效格中心以 `palette.pal` 居中绘制 `SHP=`（默认 `placerange.shp`，大小写不敏感；`none` 表示不绘制，空值按未设置处理并保留之前的值）。帧序号为 `ZeroFrameIndex + SlopeIndex + 2`：先绘制平地帧，再随坡度取后续帧。锚点随该格的有符号高度升降。
- `Color=` 为 `LINE`/`CELL` 的线条颜色，默认 `252,252,252`（Kratos 源码 `Colors::White`；说明书写的 `254,254,254` 与其打包为同一 RGB565 色）。`Dashed=` 默认 `yes`，使用原生 `0x84310C` 的 1 像素亮灭交替虚线；`no` 时为 1 像素实线。
- 范围只在放置预览存在且光标位于战场时绘制，顺序在原版 PLACE 格之后、Phobos 放置虚影之前；`RuleSet::kratos()` 关闭时不绘制。这些键都是 Kratos 读取，Auto 下会启用 Kratos；自定义值会加入规则配置摘要，仍使用默认值的游戏保持原有摘要。

RESIDUAL：`LINE`/`CELL` 线条和 `SHP` 图案走 VERA 的世界坐标通道，滚轮缩放时会随战场缩放，而原版在固定分辨率的临时表面上绘制；原版把临时表面矩形高度减 34，VERA 战术区域按底部条 32px 扣除，底边约 2px 范围内格是否入选及线段裁切可能不同；`CELL`/`SHP` 的格顺序按行主序访问，原版用 `std::set<CellClass*>` 依赖指针分配顺序；`SHP` 文件在每局开始且 Kratos 启用时预载一次，缺文件会记录警告并跳过该类型；视觉功能，不进入存档或模拟状态。