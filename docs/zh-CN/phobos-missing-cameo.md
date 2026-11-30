---
layout: default
title: "可选的Phobos缺少客串"
lang: zh-CN
---

# 可选的Phobos缺少客串 <a id="optional-phobos-missing-cameo"></a>

[English](../phobos-missing-cameo.md) · **简体中文** · [Deutsch](../de/phobos-missing-cameo.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行构建，以替换侧边栏为缺少浮雕艺术的类型显示的占位符。

```ini
[AudioVisual]                 ; rulesmd.ini
MissingCameo=XXICON.SHP       ; filename, including the .shp or .pcx extension
```

默认为库存`XXICON.SHP`，游戏会为其自己的客串不加载的类型加载该库存。 `none` 或`<none>` 清除名称，从而保留库存文件。 Phobos 的两个钩子由小写名称决定：

|名称 |路径|
| --- | --- |
| 不是`XXICON.SHP`，包含`.shp` | 当该文件加载时，配置的 SHP 会替换加载的 `XXICON.SHP` 句柄 (`Replace_XXICON_With_New`: `0x715A4D`, `0x716D13`, `0x6CEE31`, `0x6CE8AA`) |
| 包含`.pcx` | 在库存 `XXICON.SHP` 上，`StripClass_Draw_DrawMissing` (`0x6A99F3`) 在 PCX 加载时将 PCX 位块传输到 60x48 单元中 |
| 其他任何内容，或无法加载的文件 | 股票`XXICON.SHP` |

PCX臂拉过库存手柄，因此需要`XXICON.SHP`来加载；没有它，该类型就不会绘制任何内容。带有两个扩展名的名称首先尝试`.shp` 臂，然后尝试`.pcx` 臂。

该密钥适用于 TechnoType 浮雕和 SuperWeaponType 图标； Phobos 挂钩 `ReadINI`/`Load` 对。具有自己的客串艺术的类型不受影响。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/native_processing.rs`：每个规则传递在其类型主体之前读取`MissingCameo`，就像`RulesExt::ExtData::LoadBeforeTypeData` (`0x679A15`) 一样，通过32 字节`PhobosFixedString` 缓冲区。值为空的后面的传递会保留较早的传递，而场景重置会保留该值。
- `rules/ruleset.rs`：`GeneralRules::missing_cameo`，从保留标量发布并默认为`DEFAULT_MISSING_CAMEO`。公开为`RuleSet::missing_cameo`。
- `render/sidebar_cameo_atlas.rs`：`render_cameo`首先尝试声明的、图像派生的和遗留的SHP候选者，然后`render_missing_cameo`； `render_superweapon_cameo` 对没有 `SidebarImage=` 的图标执行相同的操作。 `render_missing_cameo`应用上面的两个手臂，`render_pcx_cameo`由Ares `CameoPCX`和这个密钥共享。

## 残差 <a id="residuals"></a>

- 没有该功能的构建会保留以前的行为：没有浮雕艺术的类型没有图集条目，并且单元格保持背景状态。库存 `XXICON.SHP` 后备本身并不是在 Phobos 构建之外建模的。
- SHP 臂在类型的客串加载时运行，并且 gamemd 在以后的传递中保留该句柄 (`+0x6F0`)。因此，仅后面的层（模式 INI 或映射）设置的 `MissingCameo=` 可能会错过较早加载的浮雕类型。 VERA20K 绘制每种类型的最终值。
- 其自己的 `Cameo=` 名称为 `XXICON` 的类型也会加载库存手柄，因此 Phobos 的拉臂也会在其上放置一个配置好的 `.pcx`。 VERA20K 绘制该类型的`XXICON.SHP`。
- `AltCameo=` 保持自己的查找，没有回退，匹配本地 `+0x1F8` 字段，该钩子不会触及该字段。
- 每种没有艺术的类型都会在客串图集中获得自己的占位符副本。
- PCX 手臂采用了 Ares 的 60x48 画布约定，而不是从表面重新派生目的地，因为 VERA 合成了侧边栏图集，而不是直接传输到本机 `SidebarSurface` 中。
