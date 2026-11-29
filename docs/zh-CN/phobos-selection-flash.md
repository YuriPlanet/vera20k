---
layout: default
title: "可选 Phobos 选择闪光灯"
lang: zh-CN
---

# 可选 Phobos 选择闪光灯 <a id="optional-phobos-selection-flash"></a>

[English](../phobos-selection-flash.md) · **简体中文** · [Deutsch](../de/phobos-selection-flash.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`构建，当本地玩家选择一个单位时，它会短暂闪烁。

```ini
[AudioVisual]                  ; rulesmd.ini
SelectionFlashDuration=15      ; flash length in frames, 0 = off

[Phobos]                       ; RA2MD.INI, imported into the VERA profile
ShowFlashOnSelecting=yes       ; client switch, default no
```

当两个设置都允许时，选择会闪烁：客户端开关必须为`yes`且持续时间大于0，并且所选对象必须由当前玩家（`GetOwningHouse()->IsControlledByCurrentPlayer()`）控制。计算机拥有的单位从不闪烁。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_selection_flash.rs`：[AudioVisual] SelectionFlashDuration（RulesExt::LoadBeforeTypeData，构造函数默认0）。
- `app/persistence/phobos_settings.rs`：[Phobos] ShowFlashOnSelecting，从导入的玩家配置文件中读取（Phobos 直接读取`RA2MD.INI [Phobos]`；VERA 将该文件导入`VERA.INI`）。
- `app/presentation/state.rs`：选择边缘将闪光灯配置在每个本地选择上，与 Phobos 的 `ObjectClass_Select` 挂钩` (``0x5F46AE`/`0x5F4718`) 相匹配。
