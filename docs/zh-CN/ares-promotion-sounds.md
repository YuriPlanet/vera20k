---
layout: default
title: "可选的 Ares 按类型晋升音效"
lang: zh-CN
---

# 可选的 Ares 按类型晋升音效

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏启用 Ares（[Ares](ares.md)）时，每个构建都允许 TechnoType 自行选择它晋升为老手或精英时播放的音效。

```ini
[HERO]                         ; rulesmd.ini 的 TechnoType 段
Promote.VeteranSound=HeroVet   ; SoundDialogList 名称，或 `none` 静默
Promote.EliteSound=HeroElite
```

未设置覆盖时沿用全局晋升提示音；显式写 `none` 会让该类型静默，但晋升与 EVA 派发的其余部分照旧。其他游戏忽略这两个标签，始终播放全局提示音。

## VERA20K 的归属

- `rules/object_type.rs`：两个键都经共用的可空固定目录读取器、按规则层分别读取，因此生效的绑定保留了层的历史，并计入规则集的配置标识。原生：TypeExt `LoadFromINI 1003F0C5/1003F0DB`，复用 `NullableIdx<Voc> 1000E9D0`（2048 字节读取、固定目录查找、未知名称保留）。
- `sim/world/techno_ai.rs`：晋升事件在出队时经既有的晋升所有者解析出生效音效。
