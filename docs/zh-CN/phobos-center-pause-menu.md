---
layout: default
title: "可选的 Phobos 中心暂停菜单背景"
lang: zh-CN
---

# 可选的 Phobos 中心暂停菜单背景 <a id="optional-phobos-centred-pause-menu-background"></a>

[English](../phobos-center-pause-menu.md) · **简体中文** · [Deutsch](../de/phobos-center-pause-menu.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos`构建并在`uimd.ini`中设置`[Sidebar] CenterPauseMenuBackground=yes`，将活动场景模态背景以其自己的大小放置在战场的中心。默认为`no`，VERA 将艺术延伸到整个战场，因为 VERA 的框架可以采用任何尺寸 (`InGameShellLayout::with_battlefield_background`)。

```ini
[Sidebar]
CenterPauseMenuBackground=false  ; boolean, default no
```

`0x0072FC60` 根据分辨率调整背景大小并将其作为`(0, 0, canvas)` 发布到`0x00B0FC30`。开关将该矩形的角移动到战场的中心：框架减去 168 像素的右列和 32 像素的底部条带。 Retail `BKGDSM/MD/LG[Y].SHP` 以 640x480、800x600 和 1024x768 精确填充该区域，因此库存尺寸既不会移动也不会拉伸；该开关在其他框架尺寸或艺术尺寸与框架不同的情况下很重要，其中画布保持其尺寸并在两侧均匀地被裁剪或用黑色框住。

来源：`[Sidebar]` 读入`src/Phobos.INI.cpp`（默认`false`），`InitSideRectangles_CenterBackground` 钩子位于`0x72FCB5` (`src/Ext/Sidebar/Hooks.cpp`)。该地址是`mov [0x00B0FC30], eax`，它存储刚刚填充的矩形`0x0072FC60`；该钩子在存储运行之前重写 `eax` 所指向的矩形的 X/Y。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_pause_menu.rs` — 从加载的`UIMD.INI` 读取密钥。
- `ui/shell/in_game_shell.rs` — `InGameShellLayout::with_centered_background`，钩子的算术，应用于`0x0072FC60` 生成的布局。
- `app/loading/init_helpers.rs` — 从同一文件中读取超级武器侧边栏设置旁边的开关。
- `app/frontend/skirmish_shell_render/in_game_shell.rs` - 当活动游戏 shell 布局时应用它，因此暂停菜单、游戏控制、中止和外交都共享放置 `0x72F540` 油漆。

## 残差 <a id="residuals"></a>

- 背景仍然剪裁到整个框架，正如`0x72F540`绘制的那样：比战场更宽的艺术在右栏下方运行，在它之后绘制，而不是在栏的边缘被切割。
