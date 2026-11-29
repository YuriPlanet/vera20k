---
layout: default
title: "可选的Phobos超级武器侧边栏"
lang: zh-CN
---

# 可选的Phobos超级武器侧边栏 <a id="optional-phobos-superweapon-sidebar"></a>

[English](../phobos-superweapon-sidebar.md) · **简体中文** · [Deutsch](../de/phobos-superweapon-sidebar.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用`--features phobos` 进行构建，并在`uimd.ini` 中设置`[Sidebar] SuperWeaponSidebar=yes`，以将超级武器客串放置在左边缘列中，如C&C3。默认为`no`。

```ini
[Sidebar]
SuperWeaponSidebar=false            ; boolean, default no
SuperWeaponSidebar.Pyramid=true     ; boolean, default yes
SuperWeaponSidebar.Interval=0       ; pixels between columns, default 0
SuperWeaponSidebar.LeftOffset=0     ; cameo offset from the column's left edge
SuperWeaponSidebar.CameoHeight=48   ; cameo pitch, clamped to at least 48
SuperWeaponSidebar.Max=0            ; first-column cap, 0 derives it from resolution
SuperWeaponSidebar.MaxColumns=      ; column cap, default unlimited
```

`Interval` 添加到固定的 60 像素浮雕宽度以形成列背景宽度。 `CameoHeight - 48`是客串之间的差距。 `Max` 被固定到 `(screen height - 96) / CameoHeight`，源的 96 像素垂直保留。

在`rulesmd.ini`中：

```ini
[GlobalControls]
ToggleSuperWeaponSidebarKeyEnabled=true ; boolean, default yes
SuperWeaponSidebarKeysEnabled=false     ; boolean, default no

[AudioVisual]
SuperWeaponSidebar.AllowByDefault=false ; boolean, default no

[SOMESIDE]                              ; Side
SuperWeaponSidebar.OnPCX=               ; expanded-state collapse button
SuperWeaponSidebar.OffPCX=              ; collapsed-state expand button
SuperWeaponSidebar.TopPCX=              ; column top frame
SuperWeaponSidebar.CenterPCX=           ; per-cameo background and side frames
SuperWeaponSidebar.BottomPCX=           ; column bottom frame

[SOMESW]                                ; SuperWeaponType
SuperWeaponSidebar.Allow=               ; unset falls back to AllowByDefault
SuperWeaponSidebar.PriorityHouses=      ; owners in the list sort first
SuperWeaponSidebar.RequiredHouses=      ; empty means every owner
SuperWeaponSidebar.Significance=0       ; integer, default 0
SW.ShowCameo=true                       ; boolean, left-sidebar membership gate
SW.UseAITargeting=false                 ; boolean, Ares constraint gate
SidebarPCX=                             ; Ares PCX cameo, wins over the SHP
SW.AITargeting=                         ; Ares mode, default from the Type's handler
SW.AITargeting.Constraints=             ; overrides the mode's default gate
```

在`RA2MD.INI`（VERA通过其导入的客户端设置读取它）：

```ini
[Phobos]
SuperWeaponSidebar.RequiredSignificance=0 ; integer, default 0
```

仅显示带有 `Significance >= RequiredSignificance` 的超级武器。使用`SuperWeaponSidebarKeysEnabled=yes`，第一列的前十个客串获得位置命令`FireTacticalSW1..10`；指定的键会替换浮雕上的现成文本。使用`TXT_FIRE_TACTICAL_SW_XX` 和`TXT_FIRE_TACTICAL_SW_XX_DESC` 对其进行本地化（`%d` 接收1..10），并使用`TXT_TOGGLE_SW_SIDEBAR` 和`TXT_TOGGLE_SW_SIDEBAR_DESC` 进行切换。

列无法容纳的超级武器保留其普通的右侧栏客串。单击左侧浮雕使用与右侧浮雕相同的启动/选择路径和声音；右键单击清除选定的超级武器。单击切换按钮会折叠或展开列并播放 GUI 主按钮声音，并且折叠状态会在保存时覆盖本地侧边栏信封。将鼠标悬停在浮雕上会绘制工具提示颜色的单像素轮廓以及与右侧浮雕相同的名称/成本工具提示。当游戏玩Ares ([Ares](ares.md)) 时，`SidebarPCX=` 图像取代了 SHP 客串，而带有 `SW.UseAITargeting=yes` 的超级武器，其 `SW.AITargeting.Constraints` 失败后会变暗并拒绝发射，位于左侧，一旦可以发射，则位于右侧。

左侧边栏以本机屏幕像素布局，因此客户端的边栏大小不会缩放或调整其大小。键盘设置页面仅在`SuperWeaponSidebarKeysEnabled=yes`时列出`FireTacticalSW1..10`，仅在`ToggleSuperWeaponSidebarKeyEnabled=yes`时列出切换命令。

来源：`SWSidebarClass::AddButton`/`AddColumn`/`SortButtons` (`src/Ext/Sidebar/SWSidebar/SWSidebarClass.cpp`)、`SWColumnClass::Draw`/`AddButton`/`SetHeight` (`src/Ext/Sidebar/SWSidebar/SWColumnClass.cpp`)、`SWButtonClass::Draw`/`Action`/`LaunchSuper` (`src/Ext/Sidebar/SWSidebar/SWButtonClass.cpp`)、`ToggleSWButtonClass::{Draw,Action,UpdatePosition,SwitchSidebar}`、`[Sidebar]`读取`src/Phobos.INI.cpp`、`RulesExt`/`SWTypeExt` 主体读取以及`src/Commands/FireTacticalSW.h`。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/phobos_sw_sidebar.rs` — `uimd.ini`，全局开关和侧面图稿名称。
- `rules/superweapon_type.rs` — 每个类型允许、房屋列表、重要性和`SW.ShowCameo`。
- `ui/sw_sidebar.rs` — `AddColumn` 容量和 `SortButtons` 几何形状。
- `app/presentation/sw_sidebar.rs` — 成员资格、排序、切换状态、每帧绘制状态和命中测试。
- `app/presentation/sw_sidebar_build.rs` 和`render/sw_sidebar_art.rs` — PCX 图集和五个绘制层。
- `app/input/sw_sidebar.rs` 和 `app/input/dispatch.rs` — 指针输入和位置/切换命令。

## 原始项目和作者 <a id="original-project-and-authors"></a>

Phobos 的“独家超级武器侧栏”归功于 Phobos `CREDITS.md` 中的 **NetsuNegi** 和 **CrimRecya**。 VERA20K 实现 Rust 中的行为，并且不加载或重新分发 Phobos DLL。

## 残差 <a id="residuals"></a>

- Ares 约束拒绝会播放客串咔嗒声，但不显示 `Message.CannotFire` 线；仅保留发射。
- 允许单击 `SW.UseAITargeting=yes` 类型时，可以在任一侧栏上选择它进行手动定位。 Phobos 的 `LaunchSuper` 和 Ares 的右侧栏点击钩 (10034EB7..10034EE4) 相反，会立即向细胞 Ares 的 AI 瞄准选择发射它。
- Phobos用 `DARKEN.SHP` 和变暗闪光使浮雕变暗；左侧边栏将浮雕的颜色减半。
- VERA 从未写入众议院的第二个防御单元 (+0x54F8)，因此 `defensive_cell_set` 总是拒绝，而 `defensive_cell_clear` 从不这样做。
- 在没有 Ares 的游戏中，Phobos 构建不会读取 Phobos 自己的 `SidebarPCX`、`Money.Amount` 和 `SW.UseAITargeting` 副本：左侧边栏绘制 SHP 客串，永远不会为了钱而变暗，并启动没有 Ares 的 Phobos 拒绝的 `SW.UseAITargeting` 类型。
- Phobos 从 `RULESMD.INI` 读取两个 `[GlobalControls]` 开关一次； VERA 从每个场景的分层规则中读取它们。
- 左侧边栏悬停在没有艺术品的浮雕上，仍然显示工具提示和轮廓，与没有艺术品的本机按钮的存在相匹配。
