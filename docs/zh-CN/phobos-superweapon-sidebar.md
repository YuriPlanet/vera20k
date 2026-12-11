---
layout: default
title: "可选的 Phobos 超级武器侧边栏"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 超级武器侧边栏

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

每个 VERA20K 构建都包含这个 Phobos 功能；在游戏启用 Phobos 之前它保持休眠。规则带有 `[General] Phobos=yes`，或带有任意 Phobos 专属规则键（包括下面的侧边栏键）时，Phobos 就会启用。随后在 `uimd.ini` 中设 `[Sidebar] SuperWeaponSidebar=yes`，超级武器的建造图标就会排进左边缘的一列，类似 C&C3。默认值为 `no`。

```ini
[Sidebar]
SuperWeaponSidebar=false            ; 布尔，默认 no
SuperWeaponSidebar.Pyramid=true     ; 布尔，默认 yes
SuperWeaponSidebar.Interval=0       ; 列间距像素，默认 0
SuperWeaponSidebar.LeftOffset=0     ; 建造图标相对列左缘的偏移
SuperWeaponSidebar.CameoHeight=48   ; 图标步距，至少钳制为 48
SuperWeaponSidebar.Max=0            ; 首列上限，0 表示按分辨率推导
SuperWeaponSidebar.MaxColumns=      ; 列上限，默认不限
```

`Interval` 加到固定的 60 像素建造图标宽度上，构成列背景宽度，也是相邻列之间的间隔。`CameoHeight - 48` 是图标之间的间隙，`LeftOffset` 会被钳制到 `Interval`。`Pyramid=yes` 让之后的每一列少一个图标：首列放下容量，下一列少一个，依此类推；`no` 则每列都放下首列的容量。正的 `Max` 会被钳制到 `(屏幕高度 - 96) / CameoHeight`，即源码预留的 96 像素垂直空间；`Max=0` 时按该容量推导，`MaxColumns` 限制创建的列数（默认不限）。

`rulesmd.ini` 中：

```ini
[GlobalControls]
ToggleSuperWeaponSidebarKeyEnabled=true ; 布尔，默认 yes
SuperWeaponSidebarKeysEnabled=false     ; 布尔，默认 no

[AudioVisual]
SuperWeaponSidebar.AllowByDefault=false ; 布尔，默认 no

[SOMESIDE]                              ; Side
SuperWeaponSidebar.OnPCX=               ; 展开状态的折叠按钮
SuperWeaponSidebar.OffPCX=              ; 折叠状态的展开按钮
SuperWeaponSidebar.TopPCX=              ; 列顶部框
SuperWeaponSidebar.CenterPCX=           ; 每个图标的背景与侧框
SuperWeaponSidebar.BottomPCX=           ; 列底部框

[SOMESW]                                ; SuperWeaponType
SuperWeaponSidebar.Allow=               ; 未设置时回退到 AllowByDefault
SuperWeaponSidebar.PriorityHouses=      ; 列表中的所有者优先排序
SuperWeaponSidebar.RequiredHouses=      ; 空表示每个所有者
SuperWeaponSidebar.Significance=0       ; 整数，默认 0
SW.ShowCameo=true                       ; 布尔，左侧边栏成员资格门
SW.UseAITargeting=false                 ; 布尔，手动选择门
SidebarPCX=                             ; PCX 图标，优先于 SHP
SW.AITargeting=                         ; Ares 模式，默认取自该类型的处理程序
SW.AITargeting.Constraints=             ; 覆盖该模式的默认门
```

`RA2MD.INI` 中，首次启动时由档案加载器导入到 `VERA.INI`（此后游戏读的是 `VERA.INI`）：

```ini
[Phobos]
SuperWeaponSidebar.RequiredSignificance=0 ; 整数，默认 0
```

只有 `Significance >= RequiredSignificance` 的超级武器才会显示。设 `SuperWeaponSidebarKeysEnabled=yes` 时，第一列的前十个图标获得位置命令 `FireTacticalSW1..10`；已分配的按键会替换图标上的就绪文本。用 `TXT_FIRE_TACTICAL_SW_XX` 与 `TXT_FIRE_TACTICAL_SW_XX_DESC` 本地化（`%d` 接收 1..10），切换按钮用 `TXT_TOGGLE_SW_SIDEBAR` 与 `TXT_TOGGLE_SW_SIDEBAR_DESC`。

列里放不下的超级武器仍保留普通的右侧边栏图标。点击左侧图标使用与右侧相同的发射/选择路径和音效；右键会清除已选中的超级武器。点击切换按钮会折叠或展开各列并播放 GUI 主按钮音效。切换状态随本地侧边栏顺序一起存档：载入会恢复折叠状态；没有该字段的旧存档从展开状态开始。悬停图标会绘制提示色的一像素轮廓，以及与右侧图标相同的名称/费用提示。

没有 Ares 时，Phobos 读取自己的 `SidebarPCX`、`Money.Amount` 与 `SW.UseAITargeting`：`SidebarPCX=` 图像会取代 SHP 图标；负的 `Money.Amount` 是该次发射的信用点花费，所有者付不起时图标才会变暗并拒绝发射（正值则改为发放信用点）；`SW.UseAITargeting=yes` 会让点击进入手动目标选择。游戏按 Ares 运行时（[Ares](ares.md)），这三个字段仍用 Ares 的读取；`SW.UseAITargeting=yes` 的超级武器若 `SW.AITargeting.Constraints` 不通过，会变暗并拒绝发射——左侧如此，能发射之后右侧也如此。

左侧边栏按原生屏幕像素布局，客户端的边栏尺寸不会缩放或改变它。Phobos 生效时，键盘设置页只在 `SuperWeaponSidebarKeysEnabled=yes` 时列出 `FireTacticalSW1..10`，只在 `ToggleSuperWeaponSidebarKeyEnabled=yes` 时列出切换命令；Phobos 关闭时这些命令仍会列出，但不起作用。

VERA 自己的 `LeftSupportPowerBar` 选项（位于选项的实验性主开关之后）开启时会占据左边缘：此时 Phobos 列不绘制，两个栏不会重叠。

两个 `[GlobalControls]` 开关来自每个场景的分层规则，而不是从 `RULESMD.INI` 一次性读取：VERA 按场景、模式和地图读取规则，因此地图或模式也能像设置其他规则键一样设置它们。这是 VERA 的规则分层，不是侧边栏的行为差异。

来源：`SWSidebarClass::AddButton`/`AddColumn`/`SortButtons`（`src/Ext/Sidebar/SWSidebar/SWSidebarClass.cpp`）、`SWColumnClass::Draw`/`AddButton`/`SetHeight`（`src/Ext/Sidebar/SWSidebar/SWColumnClass.cpp`）、`SWButtonClass::Draw`/`Action`/`LaunchSuper`（`src/Ext/Sidebar/SWSidebar/SWButtonClass.cpp`）、`ToggleSWButtonClass::{Draw,Action,UpdatePosition,SwitchSidebar}`、`src/Phobos.INI.cpp` 中的 `[Sidebar]` 读取、`RulesExt`/`SWTypeExt` 主体读取，以及 `src/Commands/FireTacticalSW.h`。

## 测试地图

`tests/maps/sw-sidebar.map` 是已提交的场景：一名人类 MCV 与六名工程师，紧邻四座中立超级武器建筑和两座电厂。占领这四座建筑后，列中会有四个就绪图标。布局、它无法设置的 `UIMD.INI` 开关与重建命令写在 `tests/maps/sw-sidebar.md`。

```powershell
python -m tools.run_test_map sw-sidebar --interactive
```

`python -m tools.run_test_map list` 会把它和其他测试地图一起列出，`--ticks 1` 是无头加载检查。地图保留短句柄 `sw-sidebar`；本页的 `phobos-superweapon-sidebar` 是文档 URL，不是测试地图句柄。

## VERA20K 的归属

- `rules/phobos_sw_sidebar.rs` —— `uimd.ini`、全局开关与侧面美术名。
- `rules/superweapon_type.rs` —— 逐类型的 Allow、阵营列表、Significance、`SW.ShowCameo`，以及无 Ares 时 Phobos 自己的 `SidebarPCX`/`Money.Amount`/`SW.UseAITargeting` 副本。
- `ui/sw_sidebar.rs` —— `AddColumn` 容量与 `SortButtons` 几何。
- `app/presentation/sw_sidebar.rs` —— 成员资格、排序、切换状态、逐帧绘制状态与命中测试。
- `app/presentation/sw_sidebar_build.rs` 与 `render/sw_sidebar_art.rs` —— PCX 图集及其绘制层。
- `app/input/chrome_input.rs`、`app/input/dispatch.rs` 与 `app/input/tooltips.rs` —— 指针输入、侧边栏动作与悬停提示。
- `app/in_game_dispatch.rs` 与 `app/in_game_dispatch/hotkeys.rs` —— 点击路径与位置/切换命令。
- `app/persistence/phobos_settings.rs` —— `[Phobos] SuperWeaponSidebar.RequiredSignificance`，由 `RA2MD.INI` 播种。

## 残留差异

VERA 按界面框的高度居中这一列（布局移动侧边栏时则按战场高度），并把列锚定在 Powers 字段的角加上布局偏移；Phobos 按 `DSurface::ViewBounds.Height` 居中，并锚定在桌面左缘。步距、间隙、容量、排序与绘制层次均与源码一致。

## 原始项目与作者

Phobos 的“Exclusive SuperWeapon Sidebar”在 Phobos 的 `CREDITS.md` 中归功于 **NetsuNegi** 与 **CrimRecya**。VERA20K 用 Rust 实现该行为，不加载也不重新分发 Phobos DLL。
