---
layout: default
title: "可选的 Phobos 定时器闪烁颜色"
lang: zh-CN
---

# 可选的 Phobos 定时器闪烁颜色 <a id="optional-phobos-timer-blink-colour"></a>

[English](../phobos-timer-blink-color.md) · **简体中文** · [Deutsch](../de/phobos-timer-blink-color.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行构建，以选择超级武器计时器倒计时结束后闪烁的颜色。

```ini
[AudioVisual]                  ; rulesmd.ini
TimerBlinkColorScheme=LightGrey ; a name from [Colors]
```

该值是`[Colors]`条目名称，与`ColorScheme::FindIndex`一样不区分大小写地匹配。默认为运行时方案 5，`[Colors]` 中列出的第三个条目：运行时方案`R` 地址`[Colors]` 条目`R / 2`。

|价值|效果|
| --- | --- |
| `[Colors]` 中的一个名字 | 闪烁时间以该条目的颜色打印 |
| 不存在、为空或没有条目包含的名称 | 前一层的选择，否则第三个条目 |
| `none` or `<none>` | 方案-1（参见残差） |

每个规则层在读取时都会根据迄今为止加载的 `[Colors]` 条目（包括该层自己的条目）解析名称。后面的层没有命名任何条目，会保留之前的选择。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/native_processing.rs`：每个规则传递通过共享 `ValueableIdx<ColorScheme>` 读取器（`IniSection::read_ares_color_scheme_index`，2048 字节缓冲区）和传递的 `[Colors]` 查找来读取 Phobos 的 `RulesExt::ExtData::LoadBeforeTypeData` 执行的密钥（在 `RulesClass::Process` 读取该传递的 `[Colors]` 之后挂钩 `0x679A15`）。
- `rules/ruleset.rs`：`GeneralRules::timer_blink_color_scheme`，运行时方案索引这些通道离开。
- `app/presentation/super_timers.rs`：`blink_rgb` 打印条目`R / 2` 而不是本机`BLINK_SCHEME`（`PrintTimerOnTactical_BlinkColor`、`0x6D4CD9`）。

## 残差 <a id="residuals"></a>

- 在 VERA20K 中，只有超级武器计时器线会闪烁，因此场景计时器和停电线永远不会采用这种颜色。 Phobos 将按键描述为涵盖“超级武器、任务等”计时器，但未硬编码的挂钩取代了游戏已经闪烁的颜色。
- `none` 存储方案 -1，然后 Phobos 将其读取为 `ColorScheme::Array[-1]`，即数组之前的内存。 VERA20K 打印本机第三个条目，就像打印第 256 个之后的条目一样。
- 不具备此功能的构建将无条件保留本机第三个条目。
- 颜色是条目的基本 H、S、V 到 `HSV_To_RGB`，与 `Fancy_Text_Print_Wide` 打印房屋的文本完全相同。双倍运行时间方案对共享一个 H、S、V，因此条目的任一半都会打印相同的颜色。
