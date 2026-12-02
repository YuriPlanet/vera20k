---
layout: default
title: "可选的 Phobos 超级武器侧边栏"
lang: zh-CN
---

# 可选的 Phobos 超级武器侧边栏

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

用 `--features phobos` 构建，并在 `uimd.ini` 中设 `[Sidebar] SuperWeaponSidebar=yes`，就能把超级武器的建造图标排进左边缘的一列，类似 C&C3。默认值为 `no`。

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

`Interval` 加到固定的 60 像素建造图标宽度上，构成列背景宽度。`CameoHeight - 48` 是图标之间的间隙。`Max` 会被钳制到 `(屏幕高度 - 96) / CameoHeight`，即源码预留的 96 像素垂直空间。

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
SW.UseAITargeting=false                 ; 布尔，Ares 约束门
SidebarPCX=                             ; Ares PCX 图标，优先于 SHP
SW.AITargeting=                         ; Ares 模式，默认取自该类型的处理程序
SW.AITargeting.Constraints=             ; 覆盖该模式的默认门
```

`RA2MD.INI` 中（VERA 经导入的客户端设置读取）：

```ini
[Phobos]
SuperWeaponSidebar.RequiredSignificance=0 ; 整数，默认 0
```

只有 `Significance >= RequiredSignificance` 的超级武器才会显示。设 `SuperWeaponSidebarKeysEnabled=yes` 时，第一列的前十个图标获得位置命令 `FireTacticalSW1..10`；已分配的按键会替换图标上的就绪文本。用 `TXT_FIRE_TACTICAL_SW_XX` 与 `TXT_FIRE_TACTICAL_SW_XX_DESC` 本地化（`%d` 接收 1..10），切换按钮用 `TXT_TOGGLE_SW_SIDEBAR` 与 `TXT_TOGGLE_SW_SIDEBAR_DESC`。

列里放不下的超级武器仍保留普通的右侧边栏图标。点击左侧图标使用与右侧相同的发射/选择路径和音效；右键会清除已选中的超级武器。点击切换按钮会折叠或展开各列并播放 GUI 主按钮音效，折叠状态随存档内的本地侧边栏记录一起保存。悬停图标会绘制提示色的一像素轮廓，以及与右侧图标相同的名称/费用提示。游戏按 Ares 运行时（[Ares](ares.md)），`SidebarPCX=` 图像会取代 SHP 图标；`SW.UseAITargeting=yes` 的超级武器若 `SW.AITargeting.Constraints` 不通过，会变暗并拒绝发射——左侧如此，能发射之后右侧也如此。

左侧边栏按原生屏幕像素布局，客户端的边栏尺寸不会缩放或改变它。键盘设置页只在 `SuperWeaponSidebarKeysEnabled=yes` 时列出 `FireTacticalSW1..10`，只在 `ToggleSuperWeaponSidebarKeyEnabled=yes` 时列出切换命令。

来源：`SWSidebarClass::AddButton`/`AddColumn`/`SortButtons`（`src/Ext/Sidebar/SWSidebar/SWSidebarClass.cpp`）、`SWColumnClass::Draw`/`AddButton`/`SetHeight`（`src/Ext/Sidebar/SWSidebar/SWColumnClass.cpp`）、`SWButtonClass::Draw`/`Action`/`LaunchSuper`（`src/Ext/Sidebar/SWSidebar/SWButtonClass.cpp`）、`ToggleSWButtonClass::{Draw,Action,UpdatePosition,SwitchSidebar}`、`src/Phobos.INI.cpp` 中的 `[Sidebar]` 读取、`RulesExt`/`SWTypeExt` 主体读取，以及 `src/Commands/FireTacticalSW.h`。

## VERA20K 的归属

- `rules/phobos_sw_sidebar.rs` —— `uimd.ini`、全局开关与侧面美术名。
- `rules/superweapon_type.rs` —— 逐类型的 Allow、阵营列表、Significance 与 `SW.ShowCameo`。
- `ui/sw_sidebar.rs` —— `AddColumn` 容量与 `SortButtons` 几何。
- `app/presentation/sw_sidebar.rs` —— 成员资格、排序、切换状态、逐帧绘制状态与命中测试。
- `app/presentation/sw_sidebar_build.rs` 与 `render/sw_sidebar_art.rs` —— PCX 图集与五个绘制层。
- `app/input/sw_sidebar.rs` 与 `app/input/dispatch.rs` —— 指针输入与位置/切换命令。

## 原始项目与作者

Phobos 的“Exclusive SuperWeapon Sidebar”在 Phobos 的 `CREDITS.md` 中归功于 **NetsuNegi** 与 **CrimRecya**。VERA20K 用 Rust 实现该行为，不加载也不重新分发 Phobos DLL。

## 残留

- Ares 约束拒绝会播放图标点击音效，但不显示 `Message.CannotFire` 行；只是不发射。
- 对 `SW.UseAITargeting=yes` 类型的允许点击会在任一侧边栏把它选为手动目标。Phobos 的 `LaunchSuper` 与 Ares 的右侧边栏点击钩（10034EB7..10034EE4）则会立刻向 Ares AI 瞄准选定的单元格发射。
- Phobos 用 `DARKEN.SHP` 与 Darken 混合器让图标变暗；左侧边栏改为把图标颜色减半。
- VERA 从不写入阵营的第二个防御单元格（+0x54F8），所以 `defensive_cell_set` 总是拒绝，`defensive_cell_clear` 从不生效。
- 在没有 Ares 的游戏中，Phobos 构建不会读取 Phobos 自己的 `SidebarPCX`、`Money.Amount` 与 `SW.UseAITargeting` 副本：左侧边栏绘制 SHP 图标，永不因金额变暗，并会发射没有 Ares 的 Phobos 所拒绝的 `SW.UseAITargeting` 类型。
- Phobos 从 `RULESMD.INI` 一次性读取两个 `[GlobalControls]` 开关；VERA 从每个场景的分层规则中读取。
- 悬停左侧边栏中没有美术的图标时，仍会显示提示与轮廓——对应原生按钮即使无美术也依然存在。
