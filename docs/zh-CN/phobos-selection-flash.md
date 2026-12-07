---
layout: default
title: "可选的 Phobos 选中闪光"
lang: zh-CN
---

# 可选的 Phobos 选中闪光

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建后，本地玩家选中某个单位时，该单位会短暂闪一下。

```ini
[AudioVisual]                  ; rulesmd.ini
SelectionFlashDuration=15      ; 闪光时长，单位帧，0 = 关闭

[Phobos]                       ; RA2MD.INI，会导入 VERA 配置
ShowFlashOnSelecting=yes       ; 客户端开关，默认 no
```

两项设置都允许时，选中才会闪光：客户端开关须为 `yes`，且时长大于 0；被选中的对象还必须由当前玩家控制（`GetOwningHouse()->IsControlledByCurrentPlayer()`）。电脑控制的单位从不闪光。

## VERA20K 的归属

- `rules/phobos_selection_flash.rs`：`[AudioVisual] SelectionFlashDuration`（`RulesExt::LoadBeforeTypeData`，构造函数默认 0）。
- `app/persistence/phobos_settings.rs`：`[Phobos] ShowFlashOnSelecting`，从导入的玩家配置里读取（Phobos 直接读 `RA2MD.INI [Phobos]`；VERA 会把该文件导入 `VERA.INI`）。
- `app/presentation/state.rs`：每次本地选中时，选中的边沿会触发这次闪光，对应 Phobos 的 `ObjectClass_Select` 钩子（`0x5F46AE`/`0x5F4718`）。
