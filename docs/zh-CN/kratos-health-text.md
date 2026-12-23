---
layout: default
title: "血量文字"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 血量文字（HealthText）

Kratos 用可按单位类别与血量颜色配置的血量文字替代原版血条上的数字，可用 GAME.FNT 位图字体绘制，也可使用自定义 SHP 数字：

```ini
[AudioVisual]
HealthText.Hidden=no
HealthText.Unit.ShowEnemy=no
HealthText.Unit.Offset=0,0
HealthText.Unit.Align=LEFT
HealthText.Unit.Style=FULL
HealthText.Unit.HoverStyle=SHORT
HealthText.Unit.Green.Color=0,252,0
HealthText.Unit.UseSHP=no
HealthText.Unit.SHP=pipsnum.shp

[TANK]
HealthText.Yellow.Style=PERCENT
```

- `[AudioVisual] HealthText.*` 设置全局值；`HealthText.<类别>.*` 将其限定到 `Building`、`Infantry`、`Unit` 或 `Aircraft`。类别可省略。颜色后缀 `Green`、`Yellow` 或 `Red` 覆盖单一血量档的通用值（如 `HealthText.Infantry.Yellow.Color=255,255,0`）。每个类别先读取不带类别前缀的键及其颜色覆盖，再读取带类别前缀的键及其颜色覆盖，后读取的生效。
- 每个 `[TechnoType]` 先继承该类别已解析的 `[AudioVisual]` 值，再读取本节中的 `HealthText.*` 和颜色覆盖。颜色覆盖在逐类型通用键之后读取。
- `Hidden=`（默认 no）停用该功能；位于 `[AudioVisual]` 时停用全部类别，位于颜色层时只隐藏该颜色档。`ShowEnemy=`（默认 no）允许敌方显示；`ShowHover=`（默认 no）在未选中但鼠标悬停时显示；`Offset=x,y`（默认 `0,0`）调整锚点偏移。
- 选中时使用 `Style=`，仅悬停时使用 `HoverStyle=`。样式有 `FULL`、`SHORT`、`PERCENT`：`FULL` 为 `血量/上限`（建筑为 `血量|上限`），`SHORT` 为当前血量，`PERCENT` 为截断后的百分比。`Building`、`Unit`、`Aircraft` 的 `Style` 默认 `FULL`，`Infantry` 默认 `SHORT`；所有类别的 `HoverStyle` 默认 `SHORT`。
- 文字模式使用 `Color=`（绿、黄、红默认 `0,252,0`、`252,212,0`、`252,0,0`）、`ShadowOffset=`（默认 `1,1`）和 `ShadowColor=`（默认 `82,85,82`）。`Align=` 支持 `LEFT`、`CENTER`、`RIGHT`（默认 `LEFT`）；按规范建筑固定左对齐。
- `UseSHP=yes`（默认 no）时使用 `SHP=`（默认 `pipsnum.shp`）的数字帧代替位图字体，`ImageSize=`（默认 `5,8`）决定字间距与布局。帧顺序为 `0123456789+-*/|%`，从 `ZeroFrameIndex=` 开始，绿、黄、红默认分别为 `0`、`15`、`30`。读盘时以 `palette.pal` 装载，并以原版血量格的居中素材绘制。
- 只有原版血条会绘制时才显示血量文字，沿用相同的选中、悬停、永久血条和可见性判定（`HealthBar.Hide=` 仍会关闭它）；绿黄红分段与原版血条一致。`HealthText.*` 键都是 Kratos 读取并可在 Auto 下打开 Kratos；自定义值进入联机规则摘要，保持默认值的游戏维持原摘要。

RESIDUAL：VERA 用原版 `BitFont`（零售 GAME.FNT 字格高 17）测量文字，并复现原生 RGB565 的文字颜色往返；与 `BitFont__MeasureText` 可能存在的 1 px 偏差未追查。滚轮缩放时状态绘制通道会让血量文字与 SHP 数字随战场视角缩放，而原版血量格保持固定像素。`PrintOffset=`（本地 KratosPP 源码读取的键）与说明书中的 `Offset=` 都接受，同时出现时 `Offset=` 生效。`IsHouseColor`、`MaxFrameIndex`、`Wrap` 与 `NoNumbers` 未移植。