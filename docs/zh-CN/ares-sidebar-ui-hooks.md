---
layout: default
title: "Ares 侧边栏、字符串表和界面挂钩"
lang: zh-CN
---

# Ares 侧边栏、字符串表和界面挂钩 <a id="ares-sidebar-string-table-and-interface-hooks"></a>

[English](../ares-sidebar-ui-hooks.md) · **简体中文** · [Deutsch](../de/ares-sidebar-ui-hooks.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


这72个Ares 3.0钩子来自`Ext/Rules/Hooks.CameoList.cpp`、`Ext/Rules/Hooks.Selects.cpp`、`Misc/Gadgets.cpp`、`Misc/CSFLoader.cpp`、`Misc/Interface.cpp`和`Misc/Interface.PlayerColors.cpp`。其中大多数改变了 gamemd 自己的侧边栏、小工具和 Win32 对话框的行为方式。 VERA20K 绘制自己的侧边栏和外壳，因此每个钩子都列出了它为玩家所做的更改以及引擎在何处执行此操作。当 Ares 在游戏中玩时（`RuleSet::ares`、[Ares](ares.md)），标记为 Ported 的每一行在每个构建中都采用其 Ares 形式；其他游戏保持原版行为。

## 移植 <a id="ported"></a>

- **无客串限制和 Ares 自己的客串列表** (`SidebarClass_AddCameo_SkipSizeCheck` 0x6A63B7、`StripClass_AddCameo_ReplaceItAll` 0x6A8710、`SidebarClass_FlashCameo` 0x6AC6D9、`StripClass_RecheckCameos` 0x6AA600)：Ares 游戏从不拒绝其条带大小 (`strip_rejects_entry`) 的客串，当触发器闪烁时扫描整个条带客串 (`flash_scan_limit`)，使用`std::lower_bound` 插入（在现有客串 `cameo_lower_bound` 之后输入相同的键），并通过再次查找旧的顶部客串而不是本机 `TopRow` 调整 (`CameoStrips::retain`) 来重新计算顶行。全部在`src/ui/sidebar/cameo_order.rs`；保存的顺序界限位于`src/app/sidebar_projection.rs`中。
- **按住 Shift 键并单击队列五个** (`SelectClass_ProcessInput_ProduceUnsuspended` 0x6AB773)：`src/app/input/sidebar_eva.rs` 中的 `produce_copies`，由 `src/app/input/dispatch.rs` 中的 `sidebar_cameo_press` 使用。选项页面的 Shift-Click 批处理队列在勾选时会保留自己的计数；举行的构建、完成的构建和结构条保持其单一事件。

- **额外的字符串表和`NOSTR:`** (`CSF_LoadExtraFiles` 0x6BD886、`CSF_AddOrOverrideLabel` 0x734A5F、`CSF_LoadString_1` 0x734E83、`CSF_LoadString_2` 0x734EC2)：一个游戏，`ares.mix` 读取`ares.csf`、`ares_<language>.csf` 和`stringtable00.csf`到基表后的`stringtable99.csf`，每个标签替换之前的标签（`CsfFile::load_active`、`append_ares`）。游戏查找为标签的任何文本（例如 `UIName=`）都可以写成 `NOSTR:text` 以显示 `text` 本身，而 Ares 会将该文本和缺失的标签保留为 101 个字符 (GetDynamicString `100607C0`)。

- **单独小规模冲突**（`Ares_AllowSinglePlay` 0x6AD0ED，Ares.dll 10003AD0）：在前端 Ares 参与游戏时，Start 在容量检查后跳过“至少两名玩家”和“多于一支队伍”大门，就像`[VERA] SoloSkirmish=` 所做的那样（`src/ui/skirmish_shell/state/launch.rs` 中的`start_skips_side_gates`）。前端的规则决定了，所以一张地图，其自己的钥匙打开了Ares，保留了大门。

## 残差 <a id="residuals"></a>

- **R1，Ares 战役菜单配置。** 触发器：uimd.ini `[UISettings]` `CampaignList`、`CampaignListSize`、`ShowSummary`、`ShowDebugCampaigns`、`Campaign1` 到 `Campaign4` 以及 `.Image`、`.Palette`、`.Subline`、`.Tooltip` 和规则战役密钥`DebugOnly`、`HoverSound`、`Summary`。效果：最多四个带有自己的艺术、标题和战役的徽章（Ares默认为盟军和苏联，如引擎中所示，徽章击中区域的宽度为五分之四），或者每个战役的列表，带有摘要、悬停声音和播放按钮。为什么开放：它需要一个uimd.ini `[UISettings]` 阅读器、一个活动扩展、四个标志的 shell 状态（`CampaignSide` 通过七个文件有两个固定变体，包括捕获诊断）和一个列表页面；目前还不存在。
- **R2，无限的玩家颜色。** 触发：uimd.ini `[Colors]` `Count` 以上 8 个（最多 16 个）、`Slot%d.ColorScheme`、`.Tooltip`、`.DisplayColor` 和 `Observer.*` 键。效果：大厅提供按方案名称选择的`Count`颜色，从`Count`中随机抽取颜色，观察者采用颜色`Count`，`SessionClass`按名称将颜色槽映射到`[Colors]`方案。为什么打开：不存在uimd.ini阅读器，并且引擎自己的列表与Ares的编号不同。 VERA 的大厅从规则 `[SkirmishColors]` ([lobby player colours](skirmish-colors.md)) 中列出最多三十种颜色：前八种保留优先级 0..=7，观察者保留 8，其他采用 9..=30，并且随机颜色保留在前八种，而一种是空闲的。 Ares 将其插槽编号为 0..`Count`-1，为观察者提供 `Count` 并从所有插槽中绘制随机颜色。如果没有 uimd.ini `[Colors]` 部分，Ares 的默认值等于引擎的前八种颜色，下面的每个颜色行都适用它们。

## 处置 <a id="dispositions"></a>

| 钩 | Ares.dll | 名称 |来源 |处置 |原因或引擎位置|
|---|---|---|---|---|---|
| `0x6A4EA5` | `1002C1C0` | SidebarClass_CTOR_InitCameosList | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `CameoStrips::default()` is the constructor state (6A4E60); Ares only resets its vectors |
| `0x6A4FD8` | `1002C1C0` | SidebarClass_Load_InitCameosList | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | 负载取代了条带（`prepare_saved_order`、`src/app/sidebar_projection.rs`）； Ares 仅重置其向量 |
| `0x6A61B1` | `1002C230` | SidebarClass_SetFactoryForObject | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `SidebarClass::LinkFactory` 6A6140 finds the retained entry by identity (`src/app/sidebar_projection.rs`) |
| `0x6A63B7` | `1002C160` | SidebarClass_AddCameo_SkipSizeCheck | `Ext/Rules/Hooks.CameoList.cpp` | 移植 | `strip_rejects_entry`、`src/ui/sidebar/cameo_order.rs`（无 75 个条目限制）； `src/app/sidebar_projection.rs` 中的保存顺序绑定紧随其后 |
| `0x6A8D1C` | `1002C5C0` | StripClass_MouseMove_GetCameos1 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::AI` 0x6A8B30 runs over the retained strip (`CameoStrips`, `src/ui/sidebar/cameo_order.rs`), whatever its size |
| `0x6A8DB5` | `1002C5F0` | StripClass_MouseMove_GetCameos2 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::AI` 0x6A8B30 runs over the retained strip (`CameoStrips`, `src/ui/sidebar/cameo_order.rs`), whatever its size |
| `0x6A8F6C` | `1002C620` | StripClass_MouseMove_GetCameos3 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::AI` 0x6A8B30 runs over the retained strip (`CameoStrips`, `src/ui/sidebar/cameo_order.rs`), whatever its size |
| `0x6A9304` | `1002C590` | StripClass_GetTip_NoLimit | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::GetCameoTooltip` 6A92E0 reads the hovered view item (`cameo_tip_text`, `src/app/input/tooltips.rs`), no bound |
| `0x6A9747` | `1002C450` | StripClass_Draw_GetCameo1 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::Draw` 0x6A9540 reads each retained entry (`src/ui/sidebar/sidebar_view.rs`, `src/app/presentation/sidebar_build.rs`), no slot array or bound |
| `0x6A9866` | `1002C4C0` | StripClass_Draw_Status_1 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::Draw` 0x6A9540 reads each retained entry (`src/ui/sidebar/sidebar_view.rs`, `src/app/presentation/sidebar_build.rs`), no slot array or bound |
| `0x6A9886` | `1002C4F0` | StripClass_Draw_Status_2 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::Draw` 0x6A9540 reads each retained entry (`src/ui/sidebar/sidebar_view.rs`, `src/app/presentation/sidebar_build.rs`), no slot array or bound |
| `0x6A99BE` | `1002C430` | StripClass_Draw_BreakDrawLoop | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | draw-loop exit inside gamemd's `StripClass::Draw`; the engine draws the visible items |
| `0x6A9B4F` | `1002C550` | StripClass_Draw_TestFlashFrame | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::Draw` 0x6A9540 reads each retained entry (`src/ui/sidebar/sidebar_view.rs`, `src/app/presentation/sidebar_build.rs`), no slot array or bound |
| `0x6A9EBA` | `1002C520` | StripClass_Draw_Status_3 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `StripClass::Draw` 0x6A9540 reads each retained entry (`src/ui/sidebar/sidebar_view.rs`, `src/app/presentation/sidebar_build.rs`), no slot array or bound |
| `0x6AAD2F` | `1002C0E0` | SelectClass_ProcessInput_LoadCameoData1 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | 单击空槽不会执行任何操作，否则条目将决定 (`sync_cameos`, `cameo_click`) |
| `0x6AB0B0` | `1002C0B0` | SelectClass_ProcessInput_LoadCameo2 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | 右按请求状态是保留记录（`CameoRequestState`，`src/ui/sidebar/cameo_order.rs`） |
| `0x6AB49D` | `1002BF30` | SelectClass_ProcessInput_FixOffset1 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | offset into gamemd's per-tab record array; the engine keys the click by cameo identity (`sidebar_eva::cameo_click`) |
| `0x6AB4E8` | `1002BF50` | SelectClass_ProcessInput_FixOffset2 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | offset into gamemd's per-tab record array; the engine keys the click by cameo identity (`sidebar_eva::cameo_click`) |
| `0x6AB577` | `1002BF70` | SelectClass_ProcessInput_FixOffset3 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | 请求状态和预测进度：`pending_production_smoothed_stage`、`src/ui/sidebar/cameo_order.rs` |
| `0x6AB620` | `1002BFF0` | SelectClass_ProcessInput_FixOffset4 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | offset into gamemd's per-tab record array; the engine keys the click by cameo identity (`sidebar_eva::cameo_click`) |
| `0x6AB741` | `1002C010` | SelectClass_ProcessInput_FixOffset5 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | offset into gamemd's per-tab record array; the engine keys the click by cameo identity (`sidebar_eva::cameo_click`) |
| `0x6AB802` | `1002C030` | SelectClass_ProcessInput_FixOffset6 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | the Started request is a retained record (`CameoRequestState::Started`) |
| `0x6AB825` | `1002C060` | SelectClass_ProcessInput_FixOffset7 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | offset into gamemd's per-tab record array; the engine keys the click by cameo identity (`sidebar_eva::cameo_click`) |
| `0x6AB92F` | `1002C0A0` | SelectClass_ProcessInput_FixOffset9 | `Ext/Rules/Hooks.CameoList.cpp` | Not applicable | offset into gamemd's per-tab record array; the engine keys the click by cameo identity (`sidebar_eva::cameo_click`) |
| `0x6ABBCB` | `1002C2A0` | StripClass_AbandonCameosFromFactory_GetPointer1 | `Ext/Rules/Hooks.CameoList.cpp` | 同等 | `Sidebar6ABAD0` -> `Strip6ABB60` 清除保留的工厂链接 (`src/app/sidebar_projection.rs`) |
| `0x6AC6D9` | `1002C1D0` | SidebarClass_FlashCameo | `Ext/Rules/Hooks.CameoList.cpp` | 移植 | `flash_scan_limit`, `CameoStrips::flash_type_index`, `src/ui/sidebar/cameo_order.rs`: the match covers the whole strip |
| `0x6A64C9` | `1002CDE0` | SidebarClass_AddCameo_Strip | `Ext/Rules/Hooks.Selects.cpp` | 同等 | adding a cameo to an empty sidebar selects its tab (`CameoTransitions::active_tab_destination`, `src/ui/sidebar/cameo_order.rs`) |
| `0x6A75B9` | `1002CE00` | SidebarClass_SetActiveTab_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A7619` | `1002CE30` | SidebarClass_SetActiveTab_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A793F` | `1002CE60` | SidebarClass_Update_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A79A0` | `1002CE90` | SidebarClass_Update_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A7EEE` | `1002D080` | sub_6A7D70_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | sub_6A7D70_Strip1 `Ext/Rules/Hooks.Selects.cpp` | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A801C` | `1002D0B0` | sub_6A7D70_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | sub_6A7D70_Strip2 `Ext/Rules/Hooks.Selects.cpp` | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A96D9` | `1002CF30` | StripClass_Draw_Strip | `Ext/Rules/Hooks.Selects.cpp` | Not applicable | 为插槽绘制的共享选择按钮的索引；引擎绘制并命中测试相同的项目列表 |
| `0x6ABF44` | `1002D0E0` | sub_6ABD30_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | sub_6ABD30_Strip1 `Ext/Rules/Hooks.Selects.cpp` | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6ABFB2` | `1002D100` | sub_6ABD30_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见客串汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6AC02F` | `1002D130` | sub_6ABD30_Strip3 | `Ext/Rules/Hooks.Selects.cpp` | Not applicable | 选择按钮的工具提示注册；引擎从可见项目构建工具提示区域（`in_game_regions`，`src/app/input/tooltips.rs`） |
| `0x7346D0` | `10060DD0` | CSF_LoadBaseFile | `Misc/CSFLoader.cpp` | 同等 | marks the table loaded and resets the count of extra files before the base table loads; `CsfFile::load_active` (`src/assets/csf_file.rs`) loads the base table, then appends the extra files |
| `0x734823` | `10060D60` | CSF_AllocateMemory | `Misc/CSFLoader.cpp` | 同等 | 分配 20,000 个标签槽 (`MaxEntries`) 而不是基表的计数，因此额外的文件可以添加标签；随着标签到达，Ares 表会增长 (`append_ares`)。 Ares 在其数组之外写入过去 20,000 个标签，VERA 保留它们 |
| `0x7349CF` | `10060F20` | StringTable_ParseFile_Buffer | `Misc/CSFLoader.cpp` | Not applicable | 在解析器的小读取之前将整个文件读入内存，速度发生变化； VERA 解析内存中已有的 CSF 字节 |
| `0x734A97` | `10060EE0` | CSF_SetIndex | `Misc/CSFLoader.cpp` | 移植 | 如果有额外的文件，该值将转到槽 CSF_AddOrOverrideLabel (`0x734A5F`, `10060C80`) 选择的位置：现有标签或新标签； `append_ares`、`src/assets/csf_file.rs` |
| `0x734E83` | `10060E80` | CSF_LoadString_1 | `Misc/CSFLoader.cpp` | 移植 | a label starting `NOSTR:` shows the rest of itself, before the table search; `CsfFile::get`/`text` (`ares_literal`), `src/assets/csf_file.rs` |
| `0x734EC2` | `10060EC0` | CSF_LoadString_2 | `Misc/CSFLoader.cpp` | 移植 | the `MISSING:'label'` text becomes a dynamic string per label instead of a fresh buffer per call; same text, kept to 101 characters (`ares_dynamic_text`, `CsfFile::text`) |
| `0x6AB773` | `10064520` | SelectClass_ProcessInput_ProduceUnsuspended | `Misc/Gadgets.cpp` | 移植 | `produce_copies`、`src/app/input/sidebar_eva.rs`，由 `sidebar_cameo_press`、`src/app/input/dispatch.rs` 调用：轮班队列五个 PRODUCE 事件 |
| `0x4E42A0` | `10067000` | GameSetup_GetColorTooltip | `Misc/Interface.PlayerColors.cpp` | 同等 | 八种颜色和观察者的工具提示是`STT:PlayerColor*` (`src/ui/skirmish_shell/state/hit_test.rs`)； `Slot%d.Tooltip` 是残差 R2 |
| `0x4E4556` | `10067200` | hWnd_GetSlotColorIndex | `Misc/Interface.PlayerColors.cpp` | Not applicable | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4580` | `10067250` | hWnd_IsAvailableColor | `Misc/Interface.PlayerColors.cpp` | Not applicable | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E46BB` | `10067270` | hWnd_PopulateWithColors | `Misc/Interface.PlayerColors.cpp` | Not applicable | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4A41` | `10067340` | hWnd_SetPlayerColor_A | `Misc/Interface.PlayerColors.cpp` | Not applicable | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4B47` | `10067380` | hWnd_SetPlayerColor_B | `Misc/Interface.PlayerColors.cpp` | Not applicable | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4C9D` | `100673A0` | hWnd_UpdatePlayerColors_A | `Misc/Interface.PlayerColors.cpp` | Not applicable | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4D67` | `100673E0` | hWnd_UpdatePlayerColors_B | `Misc/Interface.PlayerColors.cpp` | Not applicable | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x69B69B` | `10066FC0` | GameModeClass_PickRandomColor_Unlimited | `Misc/Interface.PlayerColors.cpp` | 同等 | `ColorCount` 是 8，除非 uimd.ini 说更多，所以平局是 `RandomRanged(0, 7)` 作为 `draw_collision_free_color`，`src/skirmish_launch.rs`；计数 > 8 为残差 R2 |
| `0x69B7FF` | `100671D0` | Session_SetColor_Unlimited | `Misc/Interface.PlayerColors.cpp` | 同等 | 相同抽签，`resolve_local_color` -> `draw_collision_free_color`，`src/skirmish_launch.rs`；计数 > 8 为残差 R2 |
| `0x69B949` | `10067090` | Game_ProcessRandomPlayers_ColorsA | `Misc/Interface.PlayerColors.cpp` | 同等 | 人类排的抽签相同，`resolve_human_color`，`src/skirmish_launch.rs`；计数 > 8 为残差 R2 |
| `0x69B97D` | `100670F0` | Game_ProcessRandomPlayers_ObserverColor | `Misc/Interface.PlayerColors.cpp` | 同等 | 观察者的颜色为 8 = `ColorCount` (`human.slot.color_index = 8`, `src/skirmish_launch.rs`)；计数 > 8 为残差 R2 |
| `0x69BA13` | `100670C0` | Game_ProcessRandomPlayers_ColorsB | `Misc/Interface.PlayerColors.cpp` | 同等 | AI 行同样抽签，`src/skirmish_launch.rs`；计数 > 8 为残差 R2 |
| `0x52EC18` | `10066CF0` | CampaignMenu_hDlg_PreHandleGeneral | `Misc/Interface.cpp` | 剩余 | R1：活动列表模式（[UISettings] CampaignList），选择更改和摘要文本 |
| `0x52ED21` | `10066BA0` | CampaignMenu_hDlg_ClickedPlay | `Misc/Interface.cpp` | 剩余 | R1：活动列表模式，播放开始选定的列表项 |
| `0x52EE04` | `10066DE0` | CampaignMenu_hDlg_SelectHoverSound | `Misc/Interface.cpp` | 同等 | hover voice: `CampaignSide::voice` equals the ALL1/SOV1 `HoverSound` defaults; configured campaigns and `HoverSound=` are R1 |
| `0x52EF39` | `10066BE0` | CampaignMenu_hDlg_ImageMouseDown | `Misc/Interface.cpp` | 同等 | emblem press 是外壳的按下/释放处理(`CampaignShellState`)；只有第三个和第四个徽章是R1 |
| `0x52F00B` | `10066C40` | CampaignMenu_hDlg_PopulateCampaignList | `Misc/Interface.cpp` | 剩余 | R1：活动列表模式从规则的活动中填充列表框 |
| `0x52F191` | `100669E0` | CampaignMenu_InitializeMoreButtons | `Misc/Interface.cpp` | 同等 | 默认 [UISettings] 给出盟军 + 苏联，如 `CampaignSide` (`src/ui/campaign_shell/mod.rs`)；配置的活动是剩余 R1 |
| `0x52F232` | `10066EA0` | CampaignMenu_hDlg_StartCampaign | `Misc/Interface.cpp` | 同等 | default Battle names ALL1 and SOV1 are `CampaignSide::campaign_name`; configured Battle names are R1 |
| `0x60357E` | `10066B20` | CampaignMenu_SetAnimationDuration | `Misc/Interface.cpp` | Residual | R1：第三个和第四个标志的动画计时器 |
| `0x60378B` | `10066970` | CampaignMenu_ChooseButtonPalette | `Misc/Interface.cpp` | 剩余 | R1：`CampaignN.Palette` 用于标志（默认为 FSALG.PAL、FSSLG.PAL、FSBCLG.PAL） |
| `0x603A2E` | `10066910` | CampaignMenu_ChooseButtonImage | `Misc/Interface.cpp` | 剩余 | R1：`CampaignN.Image` 用于标志（默认为 FSALG.SHP、FSSLG.SHP） |
| `0x6041ED` | `10066F20` | DialogFunc_SubText_CampaignIconA | `Misc/Interface.cpp` | 同等 | emblem tooltip defaults to its Subline, as `CampaignSide::caption_key`; `CampaignN.Tooltip` is R1 |
| `0x6041F5` | `10066F10` | DialogFunc_CampaignMenu_CampaignIconB | `Misc/Interface.cpp` | Not applicable | 6041ED 之后跳过 gamemd 自己的战役图标工具提示；没有对应的发动机 |
| `0x60A90A` | `10066B60` | CampaignMenu_StaticButtonImage | `Misc/Interface.cpp` | 剩余 | R1：每个活动按钮的背景图像 |
| `0x62267F` | `10066F90` | Dialog_Show_GetTemplate | `Misc/Interface.cpp` | 不适用 | Win32对话框模板id缓存；引擎打开它自己的shell页面 |
| `0x6226EE` | `10066FA0` | Dialog_Show_UpdateControls | `Misc/Interface.cpp` | Not applicable | Win32 `updateMenu` 对话框创建后（控件移动和隐藏）；活动布局部分是 R1，主菜单按钮操作属于 Interface.Buttons |
