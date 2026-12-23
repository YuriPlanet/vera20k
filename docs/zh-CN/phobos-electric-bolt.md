---
layout: default
title: "自定义电弧"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义电弧

该 Phobos 功能包含在每次构建中，随 Phobos 开关启用。它允许 `IsElectricBolt=`
武器选择绘制哪些电弧分支、细分转折数、持续时间、起点是否跟随开火位置，以及
Z 深调整值。

```ini
[AudioVisual]
EBoltZAdjust=                     ; 整数，默认 0
EBoltZAdjust.ClampInitialDepthForBuilding= ; 布尔，默认 yes

[WeaponType]
Bolt.Disable1=                    ; 布尔，默认 no（第一条电弧）
Bolt.Disable2=                    ; 布尔，默认 no（第二条电弧）
Bolt.Disable3=                    ; 布尔，默认 no（第三条电弧）
Bolt.Arcs=                        ; 整数，默认 8（0 绘制直线）
Bolt.Duration=                    ; 游戏帧 1..31，默认 17
Bolt.FollowFLH=                   ; 布尔，载具默认 yes，其他默认 no
EBoltZAdjust=                     ; 整数，默认取 [AudioVisual] EBoltZAdjust
EBoltZAdjust.ClampInitialDepthForBuilding= ; 布尔，默认取全局开关
```

## 电弧分支、转折数与持续时间

`Bolt.Disable1/2/3` 分别跳过原版三条电弧分支中的一条的绘制。仅跳过绘制，几何、
随机数抽取和电弧寿命都不变。

`Bolt.Arcs` 设置原版细分循环递归细分的中点数。`0`（或负值）会完全跳过细分并
直接绘制直线；`1..7` 只减少细分层数。大于 Phobos 固定 8 项栈上限的值在 VERA20k
中钳制为 8，避免像原生数组那样越界写入。

`Bolt.Duration` 会被截取到 `1..=31` 并换算为原生 EBolt 生命周期
`1 << (duration - 1)`，即电弧恰好被绘制该帧数后由管理器移除。

## 起点跟随开火位置

`Bolt.FollowFLH=yes` 时，电弧每帧重新读取所属单位的开火位置（并带上记录的连发
索引）。`Bolt.FollowFLH=no` 时电弧停留在出生点。未设置该键时，载具默认 `yes`，
其他单位默认 `no`。Phobos 下同一单位可同时拥有多条电弧；原版每个单位只保留一个
电弧槽，且只关联存活载具。

`Bolt.Disable*`、`Bolt.Arcs`、`Bolt.Duration` 与 `Bolt.FollowFLH` 不适用于 Ares
光棱塔递光电弧。空爆子武器模拟发射的电弧会应用这些设置（但不会设置所属单位，
因此 `FollowFLH` 没有可跟随的对象）。

## Z 深调整

`EBoltZAdjust` 会加算到电弧的屏幕深度上；武器上的值覆盖 `[AudioVisual]` 的
`EBoltZAdjust`。对建筑创建的电弧，若 `EBoltZAdjust.ClampInitialDepthForBuilding`
为 true（默认），原版计算出的初始深度差会先被钳位到 0；设为 `no` 时保留正的深度
差。调整值在此之后加算，且负的调整值永远不会被钳位。建筑所属方触发的空爆电弧同样
对自身的正调整值应用这一钳位。武器键覆盖 `[AudioVisual]` 开关。