---
layout: default
title: "可选的 Phobos 侧边栏位置"
lang: zh-CN
---

# 可选的 Phobos 侧边栏位置 <a id="optional-phobos-sidebar-positions"></a>

[English](../phobos-sidebar-gdi.md) · **简体中文** · [Deutsch](../de/phobos-sidebar-gdi.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 构建以选择每侧的硬编码侧边栏坐标表，独立于 SIDE MIX 图稿。

```ini
[SOMESIDE]                    ; side section in rulesmd.ini
Sidebar.GDIPositions=         ; boolean
```

`[Sides]` 中的第一边默认为`yes`（GDI 位置）；每一边默认为 `no`（NOD 位置），与 Phobos `SideExt` 的构造函数 `ArrayIndex == 0` 匹配。该按键仅更改选项卡、浮雕、修复/销售、顶部按钮、滚动条和电源栏坐标；侧面的 SIDE MIX 艺术和镀铬高度仍然遵循侧面主题。

来源：`SideExt::Sidebar_GDIPositions` 和 `SideExt::Initialize` (`src/Ext/Side/Body.cpp`)； `src/Ext/Side/Hooks.SidebarGDIPositions.cpp` 中的钩子 `0x534FA7` (`Prep_For_Side`)、`0x652EAB` (雷达)、`0x6A5090`/`0x6A51E9` (侧边栏位置/GUI) 和 `0x63FB5D`/`0x6403DF` (电源栏)。

## 雷达 <a id="the-radar"></a>

`RadarClass::Init_For_House @ 0x00652E90` 读取相同的标志并在 `0x00652EB9` 处分支。双臂写入MapAreaX 16(`0x00652ECF`,`0x00652F13`)；它们的区别仅在于两个顶部按钮，形状为 X + `0xB` / `0xE` 的 DIPLOBTN 和形状为 X + `0x53` / `0x56` 的 OPTBTN，顶部形状为 Y + `4` / `5`。两个表的雷达孔径（来自 `One_Time @ 0x00652CF0` 的 MapAreaX 16、MapAreaY 49）相同； `RebuildRadarSurfaces` (`0x006546FD`) 和`RadarClass::Draw` (`0x00653427`) 放置其中的图片。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` — `side_gdi_positions`，以 `[Sides]` 顺序从每一侧的部分读取，并带有第一侧的默认值和配置哈希。
- `ui/sidebar/layout_spec.rs` — `for_theme_and_positions`，使艺术主题与 GDI/NOD 坐标选择分开。
- `app/presentation/sidebar_render.rs` — 通过现有主题/侧所有者解析活动侧并安装所选布局。

## 残差 <a id="residuals"></a>

- 样式遵循配置侧；比赛中换边会在现有主题转换上重建侧边栏。
