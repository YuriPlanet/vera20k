---
layout: default
title: "可选的 Phobos 居中暂停菜单背景"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 居中暂停菜单背景

每个 VERA20K 构建都包含此 Phobos 功能。在 `uimd.ini` 中设 `[Sidebar] CenterPauseMenuBackground=yes`，即可把活动场景的模态背景按自身尺寸摆在战场正中。默认 `no`，此时 VERA 改为把美术拉伸铺满整个战场，因为 VERA 的外框可以取任意尺寸（`InGameShellLayout::with_battlefield_background`）。

`uimd.ini` 是客户端表现层，因此该键独立生效：它不需要、也不会开启对局的 Phobos 开关；后者由规则在 UI 文件加载之前决定。

```ini
[Sidebar]
CenterPauseMenuBackground=false  ; boolean, default no
```

`0x0072FC60` 按分辨率算出背景尺寸，并以 `(0, 0, canvas)` 发布到 `0x00B0FC30`。开关把该矩形的角移到战场中心：战场即外框减去 168 像素宽的右列和 32 像素高的底部条带。原版 `BKGDSM/MD/LG[Y].SHP` 在 640x480、800x600 和 1024x768 下正好填满该区域，因此原版尺寸下既不移动也不拉伸；开关只对其他外框尺寸、或美术尺寸与外框不符时才有意义——此时画布保持自身尺寸，要么被裁掉，要么两侧均匀地衬上黑边。

来源：`src/Phobos.INI.cpp` 中对 `[Sidebar]` 的读取（默认 `false`）与 `0x72FCB5` 处的 `InitSideRectangles_CenterBackground` 钩子（`src/Ext/Sidebar/Hooks.cpp`）。该地址是 `mov [0x00B0FC30], eax`，负责存下 `0x0072FC60` 刚填好的矩形；钩子在存储执行前改写 `eax` 所指矩形的 X/Y。

## VERA20K 的归属

- `rules/phobos_pause_menu.rs` — 从加载的 `UIMD.INI` 读取该键。
- `ui/shell/in_game_shell.rs` — `InGameShellLayout::with_centered_background`，即钩子的算术，作用在 `0x0072FC60` 生成的布局上。
- `app/loading/init_helpers.rs` — 与超级武器侧边栏设置一起，从同一文件读取该开关。
- `app/frontend/skirmish_shell_render/in_game_shell.rs` — 活动对局外框布局时应用，使暂停菜单、游戏控制、中止与外交共用 `0x72F540` 绘制出的位置。

## 兼容说明

- 背景仍按 `0x72F540` 的绘制方式裁剪到整个外框：比战场更宽的美术会压到右列下方（右列后画），而不是在列的边缘被切断。
