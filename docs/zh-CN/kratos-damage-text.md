---
layout: default
title: "伤害数字"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 伤害数字（DamageText）

Kratos 在受到伤害的目标上方滚动显示伤害或修复数字，可在 `[AudioVisual]` 全局配置、按 `InfDeath` 分组，并在弹头节中单独覆盖：

```ini
[AudioVisual]
DamageText.Hidden=no
DamageText.Color=252,0,0
DamageText.Detail=yes
DamageText.RollSpeed=1
DamageText.Duration=75
DamageText.4.Color=255,128,0

[HE]
DamageText.Detail=no
DamageText.Rate=10
DamageText.Damage.Color=255,0,0
DamageText.UseSHP=yes
DamageText.Damage.SHP=pipsnum.shp
```

- `[AudioVisual] DamageText.*` 是全局值；`DamageText.<InfDeath>.*` 覆盖某一 `InfDeath` 值（缺省为 `0`）；弹头节中的 `DamageText.*` 再覆盖两者。每层都先读取通用键到 Damage 与 Repair 两种状态，再用 `Damage.` 或 `Repair.` 覆盖。`[AudioVisual]` 上的 `DamageText.Hidden=yes` 会关闭整局游戏的该功能。
- 实际伤害显示为 `-N`，使用 `Damage` 状态（默认颜色 `252,0,0`）；治疗显示为 `+N`，使用 `Repair` 状态（默认 `0,252,0`）。
- `Detail=`（默认 yes）每次伤害都生成一个数字；`Detail=no` 时，同一目标、弹头与状态在 `Rate=` 帧内累加，到期后在目标当前位置显示总数字。`Rate=` 默认 `0`。
- `XOffset=`（默认 `-15,15`）、`YOffset=`（默认 `-12,12`，另按原版逻辑再上移 15 px）、`RollSpeed=`（默认 `1`）和 `Duration=`（默认 `75` 帧）控制随机偏移、滚动速度与存在时间。
- 文字模式使用 `Color=`、`ShadowOffset=`（默认 `1,1`）、`ShadowColor=`（默认 `82,85,82`），通过零售 GAME.FNT 图集绘制。`UseSHP=yes`（默认 no）改用 `SHP=`（默认 `pipsnum.shp`）的数字与运算符帧，`ImageSize=`（默认 `5,8`）决定字间距，`ZeroFrameIndex=` 指定首帧（Damage 默认 `30`，Repair 默认 `0`）。`NoNumbers=yes` 会隐藏纯数字标签。
- 扩展状态图（`HIT`、`MISS`、`CRIT`、`GLANCING`、`BLOCK`）接受 `SHP=` 与 `Index=` 键（默认 `pipstext.shp`，帧号 `1`、`2`、`3`、`4`、`5`；Repair 的 `HIT` 为 `0`），已解析并提供长文本标签的绘制路径；由于长文本生产者尚未移植，这些状态 SHP 目前不会预加载。
- 本地 KratosPP 源码还会读取 `PrintOffset=`、`Align=`、`Wrap=`、`MaxFrameIndex=` 与 `IsHouseColor=`；这些键会被接受并保存，但滚动数字路径不使用它们。规范化后的自定义 SHP 文件在读盘时以共用的 `palette.pal` 装载。

RESIDUAL：随机偏移使用仅用于表现的确定性 LCG，而非 Kratos 每个进程用 `std::random_device` 播种的 `std::mt19937`，因此具体抖动值可能与 Kratos 不同（不会消耗模拟随机数）。标签寿命按原生帧钟计算，每个渲染帧执行一次可见性检查（寿命、屏幕范围、玩家视角下的战争迷雾，观察者视角跳过玩家迷雾检查）；检查失败即删除标签，并在底部 34 像素禁区之外裁剪绘制。该检查与滚动跟随 `GScreenClass_Render_Late` 每渲染帧执行，时空超武画面与暂停期间标签仍会滚动。`Detail=no` 且 `Rate=0` 的合并数字在伤害提交后的 tick 末刷新显示（原版 `OnUpdate` 与伤害提交的先后可能使其延后到下一帧）。SHP 标签与位图文字分两个绘制批次，不同类型标签重叠时绘制顺序可能互换。`HIT`、`MISS`、`CRIT`、`GLANCING`、`BLOCK` 文本的生产者属于 Kratos 伤害反应状态，尚未移植，当前伤害/治疗只会生成数字标签（因此长文本的状态 SHP 也暂不预加载）；Kratos 的 `SkipDrawDamageText`（`DestroySelf`）也尚无 VERA 挂点。