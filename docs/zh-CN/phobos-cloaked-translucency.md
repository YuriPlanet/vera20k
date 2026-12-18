---
layout: default
title: "隐形附着动画透明度与关键帧"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 隐形附着动画透明度与关键帧

启用 Phobos 时读取；Phobos 关闭时，既有 `Translucency=` 与 `Translucent=` 行为保持不变。

在 `artmd.ini` 中：

```ini
[Animation]                         ; AnimationType
Translucency=                       ; 原版整数；Phobos 按动画透明度级别求值
Translucency.Cloaked=               ; 0、25、50 或 75；仅用于附着在隐形对象上的动画
Translucency.Interpolation=         ; none | linear，默认 none
Translucency.Keyframe0.Percentage=  ; End 的比例，0..1
Translucency.Keyframe0.Absolute=    ; 动画帧号；End > 0 时优先于 Percentage
Translucency.Keyframe0.Value=       ; 0、25、50 或 75
Translucency.Cloaked.Interpolation=
Translucency.Cloaked.Keyframe0.Percentage=
Translucency.Cloaked.Keyframe0.Absolute=
Translucency.Cloaked.Keyframe0.Value=
```

## Translucency.Cloaked

Phobos 的 `AnimClass_DrawIt_Translucency` 钩子（`0x00423183`，位于原版 `Translucent=yes` 分支之后、原版 `Translucency=` 分支之前）在 Phobos 开启时代替显式透明度分支。它先检查 `Translucency.Cloaked` 是否有值，且动画的附着对象是处于隐形状态 1（正在隐形）或 2（已隐形）的 Techno；只有这时才用隐形值或其关键帧曲线替代普通 `Translucency` 求值。状态 3（解除隐形中）、非 Techno 附着对象以及无所属对象的动画都不使用 `Translucency.Cloaked`。附着在建筑、单位或地形上的动画都遵循这一所属对象判定；建筑槽动画读取所属建筑的实时隐形状态，而附着地形或非 Techno 的动画没有 Techno 所属对象，保持普通曲线。所属对象的实时隐形状态属于模拟状态，因此存读档后行为保持，无需新增存档字段。

只有精确整数 `0`、`25`、`50`、`75` 映射到对应级别，其他整数均映射为 `None` 级别（0），与 Phobos `TranslucencyLevel` 一致；非整数文本视为未设置。

选定级别后仍会应用引擎的建筑淡入淡出级别（动画实例上的 `TranslucencyLevel`）：级别为 0（或无可用值）时按实例 ramp 映射，1..5 为 25%，6..15 为 50%，大于 15 不绘制；级别为 25/50/75 时设置相应透明度标志，且实例 ramp 达到 15 及以上时不绘制。

## 关键帧

`Translucency` 与 `Translucency.Cloaked` 都是 Phobos 的 `Animatable<TranslucencyLevel>` 值。每个关键帧的 `Percentage=` 是动画 `End` 的比例；`Absolute=` 表示动画帧号，`End > 0` 时优先使用因而忽略 `Percentage=`。关键帧来源在图像绑定之前读取，随后 `Absolute=` 关键帧会按最终绑定的 `End` 重新解析，包括省略 `End=`、由 SHP 帧数提供 End 的情况。缺失或为负的百分比会终止关键帧列表。`Translucency.Keyframe.ResetValues=` 为兼容而读取；新的 ART 读取本来就从空关键帧开始。VERA 将关键帧数量上限设为 256，并跳过非法百分比而不是终止游戏（Phobos 遇到非法关键帧数据会停止读取后续关键帧）。

曲线按动画自身的 `Animation.Value` 帧求值，自由动画与建筑槽动画均如此；建筑槽 9 炮塔动画绘制其他帧时，不使用炮塔单独的绘制帧。

`Translucency.Interpolation=linear` 启用相邻关键帧间的线性插值；其他值或缺失时直接使用关键帧数值。当前帧除以 `End` 得到百分比并选择区间。Phobos 用 `lower_bound` 查找后回退一个关键帧，因此百分比位于首个关键帧处或之前时使用默认级别 0，唯一例外是单个位于 `0.0` 的关键帧回退快捷方式会直接返回其值。线性插值作用于 0/25/50/75 数值，先向零截断为整数，再按阈值夹取到 0/25/50/75（`>=75 -> 75`、`>=50 -> 50`、`>=25 -> 25`，否则 `0`）；例如 `1.5 -> 0`、`56.525 -> 50`。只有未定义关键帧时才使用基础标量。

关键帧数值随 ART 类型保存并在读取游戏数据时重新解析，因此不需要新的存档字段。ART 中出现这些键会启用 Phobos 开关；单独的 stock `Translucency=` 不会。