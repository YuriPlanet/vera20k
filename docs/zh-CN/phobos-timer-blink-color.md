---
layout: default
title: "可选的 Phobos 计时器闪烁颜色"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 计时器闪烁颜色

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

每个构建都包含这个 Phobos 扩展，并由游戏数据通过 Phobos 开关启用。它决定超级武器计时器倒计时结束后闪烁所用的颜色。

当配置的颜色与原生第三条不同时，VERA 还会把同一颜色用于场景计时器和停电倒计时。gamemd 不向这两行传闪烁状态，Phobos 的 `PrintTimerOnTactical_BlinkColor` 钩子也只替换已有闪烁的颜色，所以原版与 Phobos 都让它们保持静止。这是 VERA 的扩展：原版数据、`none`、原生第三条或 Phobos 开关关闭时，两行仍按 gamemd 的静止样式绘制。

```ini
[AudioVisual]                  ; rulesmd.ini
TimerBlinkColorScheme=LightGrey ; [Colors] 中的某个名称
```

取值是 `[Colors]` 里的条目名，匹配时不区分大小写，与 `ColorScheme::FindIndex` 一致。默认是运行时方案 5，即 `[Colors]` 中列出的第三条：运行时方案 `R` 对应 `[Colors]` 的第 `R / 2` 条。

| 取值 | 效果 |
| --- | --- |
| `[Colors]` 中的某个名称 | 闪烁的时间用该条目的颜色显示 |
| 缺失、为空，或没有任何条目叫这个名字 | 沿用更早一层的选择，否则用第三条 |
| `none` 或 `<none>` | 方案 -1（见残留） |

每一层规则在读取该名称时就地解析，对照的是当时已加载的 `[Colors]` 条目（含本层自己的）。后面的层若点不到任何条目，就保留先前的选择。

## VERA20K 的归属

- `rules/native_processing.rs`：每一趟规则读取都在 Phobos `RulesExt::ExtData::LoadBeforeTypeData` 所处的时机读该键（钩子 `0x679A15`，即在 `RulesClass::Process` 读完该趟 `[Colors]` 之后），走共用的 `ValueableIdx<ColorScheme>` 读取器（`IniSection::read_ares_color_scheme_index`，2048 字节缓冲区）以及该趟自己的 `[Colors]` 查表。读取包在 `phobos_switch::phobos_read` 中，所以某一层出现该键本身就是 Phobos 输入。
- `rules/ruleset.rs`：`GeneralRules::timer_blink_color_scheme`，即这些读取趟次留下的运行时方案索引。
- `app/presentation/super_timers.rs`：当 `RuleSet::phobos()` 判定 Phobos 生效时，`blink_rgb` 改为显示第 `R / 2` 条，而不是原生的 `BLINK_SCHEME`（`PrintTimerOnTactical_BlinkColor`、`0x6D4CD9`）。`TimerBlinkKey` 给场景计时器和每个停电倒计时各自的闪烁状态，`step_countdown` 在它们第一次显示 `00:00` 时开始闪。

## 兼容说明

- `none` 会存成方案 -1，Phobos 随后把它读作 `ColorScheme::Array[-1]`，即数组之前的内存。VERA20K 改为显示原生的第三条，与遇到第 256 条之后的条目时相同。
- Phobos 开关关闭时，所有构建都无条件保留原生的第三条。原版数据没有 `TimerBlinkColorScheme=`，所以原版游戏仍显示原生条目。
- 颜色取该条目的基准 H、S、V 经 `HSV_To_RGB` 换算，与 `Fancy_Text_Print_Wide` 打印阵营文字时完全一致。成对出现的运行时方案共享同一组 H、S、V，所以一对中的任一半显示的颜色都相同。
