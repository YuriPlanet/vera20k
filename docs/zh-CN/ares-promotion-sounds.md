---
layout: default
title: "可选的Ares每种类型的促销声音"
lang: zh-CN
---

# 可选的Ares每种类型的促销声音 <a id="optional-ares-per-type-promotion-sounds"></a>

[English](../ares-promotion-sounds.md) · **简体中文** · [Deutsch](../de/ares-promotion-sounds.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个版本都会让 TechnoType 选择将其升级为老手或精英游戏的声音。

```ini
[HERO]                         ; rulesmd.ini TechnoType section
Promote.VeteranSound=HeroVet   ; SoundDialogList name, or `none` to silence
Promote.EliteSound=HeroElite
```

未设置的覆盖会保留全局促销提示；明确的 `none` 会静音该类型的提示，同时保留促销/EVA 调度的其余部分。其他游戏会忽略这两个标签并始终播放全局提示。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs`：两个键都通过每个规则层的共享可空固定目录读取器进行读取，因此有效绑定保留层历史记录并加入规则集的配置标识。本机：TypeExt `LoadFromINI 1003F0C5/1003F0DB` 重用 `NullableIdx<Voc> 1000E9D0`（2048 字节读取，固定目录查找，未知保留）。
- `sim/world/techno_ai.rs`：促销活动通过现有促销所有者解决出队时的有效声音。
