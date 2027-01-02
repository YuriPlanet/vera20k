---
layout: default
title: "可选的 Phobos 侧边栏坐标"
lang: zh-CN
---

# 可选的 Phobos 侧边栏坐标

Phobos 可以为各个阵营单独选择侧边栏坐标，不受 SIDE 美术资源的限制。VERA20K 暂未支持此设置。

```ini
[SOMESIDE]                    ; rulesmd.ini 的阵营节
Sidebar.GDIPositions=         ; boolean
```

`[Sides]` 中的第一个阵营默认 `yes`（GDI 坐标），其余阵营默认 `no`（NOD 坐标），与 Phobos `SideExt` 构造函数里的 `ArrayIndex == 0` 一致。该键只改页签、建造图标、维修/出售、顶部按钮、滚动与电力条的坐标；阵营的 SIDE MIX 美术与边框高度仍随阵营主题。

来源：`SideExt::Sidebar_GDIPositions` 与 `SideExt::Initialize`（`src/Ext/Side/Body.cpp`）；`src/Ext/Side/Hooks.SidebarGDIPositions.cpp` 中的钩子 `0x534FA7`（`Prep_For_Side`）、`0x652EAB`（雷达）、`0x6A5090`/`0x6A51E9`（侧边栏位置/GUI）与 `0x63FB5D`/`0x6403DF`（电力条）。

## 雷达

`RadarClass::Init_For_House @ 0x00652E90` 读取同一标志，并在 `0x00652EB9` 分支。两条分支都写入 MapAreaX 16（`0x00652ECF`、`0x00652F13`），区别只在两个顶部按钮：DIPLOBTN 位于形状 X + `0xB` / `0xE`，OPTBTN 位于形状 X + `0x53` / `0x56`，顶部形状 Y + `4` / `5`。两张表下的雷达视口相同（MapAreaX 16、MapAreaY 49，来自 `One_Time @ 0x00652CF0`）；`RebuildRadarSurfaces`（`0x006546FD`）与 `RadarClass::Draw`（`0x00653427`）据此摆放雷达图。

## 尚未启用的实现

以下代码在当前版本中尚未启用，启动选项和地图设置都无法开启这些功能。

- `rules/ruleset.rs` — `side_gdi_positions`，按 `[Sides]` 顺序从各阵营的节读取，含第一阵营的默认值与配置哈希。
- `ui/sidebar/layout_spec.rs` — `for_theme_and_positions`，把美术主题与 GDI/NOD 坐标选择分开。
- `app/presentation/sidebar_render.rs` — 经由现有的主题/阵营所有者解析当前阵营，并装入选定的布局。

## 兼容说明

- 外观随所配置的阵营；对局中途换阵营时，侧边栏沿用现有的主题切换流程重建。
