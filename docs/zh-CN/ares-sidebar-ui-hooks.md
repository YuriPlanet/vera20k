---
layout: default
title: "Ares 侧边栏、字符串表和界面钩子"
lang: zh-CN
---

# Ares 侧边栏、字符串表与界面钩子

这 72 个 Ares 3.0 钩子来自 `Ext/Rules/Hooks.CameoList.cpp`、`Ext/Rules/Hooks.Selects.cpp`、`Misc/Gadgets.cpp`、`Misc/CSFLoader.cpp`、`Misc/Interface.cpp` 与 `Misc/Interface.PlayerColors.cpp`。它们大多改变 gamemd 自带侧边栏、小工具与 Win32 对话框的行为。VERA20K 自绘侧边栏与外壳，因此每个钩子都注明它对玩家改变了什么、以及引擎在哪实现。标为“已移植”的行，在对局运行 Ares 时（`RuleSet::ares`，[Ares](ares.md)）于每个构建里都采用 Ares 的行为；其他对局保留原版行为。

## 已移植

- **取消图标数量限制，改用 Ares 自己的图标列表**（`SidebarClass_AddCameo_SkipSizeCheck` 0x6A63B7、`StripClass_AddCameo_ReplaceItAll` 0x6A8710、`SidebarClass_FlashCameo` 0x6AC6D9、`StripClass_RecheckCameos` 0x6AA600）：运行 Ares 的对局不会因条带容量拒绝建造图标（`strip_rejects_entry`），触发器闪烁图标时会扫描整条条带（`flash_scan_limit`），插入用 `std::lower_bound`（相同键排在已有图标之后，`cameo_lower_bound`），顶行重算改为重新查找原顶行图标，而不是原版的 `TopRow` 调整（`CameoStrips::retain`）。全部在 `src/ui/sidebar/cameo_order.rs`；存档顺序的上界在 `src/app/sidebar_projection.rs`。
- **按住 Shift 点击排五个**（`SelectClass_ProcessInput_ProduceUnsuspended` 0x6AB773）：`src/app/input/sidebar_eva.rs` 的 `produce_copies`，由 `src/app/input/dispatch.rs` 的 `sidebar_cameo_press` 调用。选项页的“Shift 点击批量排队”勾选后用自己的计数；持续建造、已完成建造与建筑条仍只发一个事件。

- **额外的字符串表与 `NOSTR:`**（`CSF_LoadExtraFiles` 0x6BD886、`CSF_AddOrOverrideLabel` 0x734A5F、`CSF_LoadString_1` 0x734E83、`CSF_LoadString_2` 0x734EC2）：随包提供 `ares.mix` 的对局会在基础表之后读取 `ares.csf`、`ares_<language>.csf` 与 `stringtable00.csf` 到 `stringtable99.csf`，后读的标签覆盖先前的（`CsfFile::load_active`、`append_ares`）。游戏按标签查找的任何文本（例如 `UIName=`）都可以写成 `NOSTR:text`，直接显示 `text` 本身；Ares 会把该文本和缺失标签的文本都截到 101 个字符（`GetDynamicString` `100607C0`）。

- **允许单人遭遇战**（`Ares_AllowSinglePlay` 0x6AD0ED，Ares.dll `10003AD0`）：在运行 Ares 的前端里，开始游戏在容量检查之后跳过“至少两名玩家”和“不止一支队伍”两道门，效果与 `[VERA] SoloSkirmish=` 相同（`src/ui/skirmish_shell/state/launch.rs` 的 `start_skips_side_gates`）。判定用前端的规则，因此靠地图自身的键打开 Ares 时仍保留这两道门。

## 残留

- **R1，Ares 战役菜单配置。** 触发条件：uimd.ini `[UISettings]` 的 `CampaignList`、`CampaignListSize`、`ShowSummary`、`ShowDebugCampaigns`、`Campaign1` 到 `Campaign4` 及其 `.Image`、`.Palette`、`.Subline`、`.Tooltip`，以及规则里的战役键 `DebugOnly`、`HoverSound`、`Summary`。影响：最多四个徽章，各有自己的美术、说明与战役（Ares 默认是盟军与苏军，与引擎一致，点击区宽度为五分之四）；或改为列出全部战役的列表，带摘要、悬停音与“开始”按钮。为何未做：需要 uimd.ini `[UISettings]` 读取器、战役扩展、支持四个徽章的外壳状态（`CampaignSide` 目前只有两个固定变体，横跨七个文件，包含截图诊断）以及一个列表页；这些都还不存在。
- **R2，不限玩家颜色。** 触发条件：uimd.ini `[Colors]` 的 `Count` 大于 8（最多 16）、`Slot%d.ColorScheme`、`.Tooltip`、`.DisplayColor` 与 `Observer.*` 键。影响：大厅提供 `Count` 种按方案名选择的颜色，随机色从 `Count` 中抽取，观战者取第 `Count` 号，`SessionClass` 按名称把颜色槽映射到 `[Colors]` 方案。为何未做：没有 uimd.ini 读取器，且引擎自己的列表编号与 Ares 不同。VERA 的大厅从规则的 `[SkirmishColors]` 列出最多三十种颜色（[大厅玩家颜色](skirmish-colors.md)）：前八个保留优先级 0..=7，观战者保留 8，其余取 9..=30；只要前八个里还有空位，随机色就落在其中。Ares 把槽位编号为 0..`Count`-1，观战者取 `Count`，并从全部槽位中抽随机色。没有 uimd.ini `[Colors]` 段时，Ares 的默认值等于引擎的前八种颜色，下面每一行颜色行为都成立。

## 处置


| 钩子 | Ares.dll | 名称 |来源 |状态 |原因或引擎位置|
|---|---|---|---|---|---|
| `0x6A4EA5` | `1002C1C0` | SidebarClass_CTOR_InitCameosList | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `CameoStrips::default()` 即构造状态（6A4E60）；Ares 只是重置自己的向量 |
| `0x6A4FD8` | `1002C1C0` | SidebarClass_Load_InitCameosList | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | 负载取代了条带（`prepare_saved_order`、`src/app/sidebar_projection.rs`）； Ares 仅重置其向量 |
| `0x6A61B1` | `1002C230` | SidebarClass_SetFactoryForObject | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `SidebarClass::LinkFactory` 6A6140 按身份查找保留的条目（`src/app/sidebar_projection.rs`） |
| `0x6A63B7` | `1002C160` | SidebarClass_AddCameo_SkipSizeCheck | `Ext/Rules/Hooks.CameoList.cpp` | 已移植 | `strip_rejects_entry`、`src/ui/sidebar/cameo_order.rs`（无 75 个条目限制）； `src/app/sidebar_projection.rs` 中的保存顺序绑定紧随其后 |
| `0x6A8D1C` | `1002C5C0` | StripClass_MouseMove_GetCameos1 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::AI` 0x6A8B30 在保留的条带上运行（`CameoStrips`、`src/ui/sidebar/cameo_order.rs`），无论其大小 |
| `0x6A8DB5` | `1002C5F0` | StripClass_MouseMove_GetCameos2 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::AI` 0x6A8B30 在保留的条带上运行（`CameoStrips`、`src/ui/sidebar/cameo_order.rs`），无论其大小 |
| `0x6A8F6C` | `1002C620` | StripClass_MouseMove_GetCameos3 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::AI` 0x6A8B30 在保留的条带上运行（`CameoStrips`、`src/ui/sidebar/cameo_order.rs`），无论其大小 |
| `0x6A9304` | `1002C590` | StripClass_GetTip_NoLimit | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::GetCameoTooltip` 6A92E0 读取悬停的视图项（`cameo_tip_text`、`src/app/input/tooltips.rs`），没有边界 |
| `0x6A9747` | `1002C450` | StripClass_Draw_GetCameo1 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::Draw` 0x6A9540 读取每个保留条目（`src/ui/sidebar/sidebar_view.rs`、`src/app/presentation/sidebar_build.rs`），没有槽位数组或边界 |
| `0x6A9866` | `1002C4C0` | StripClass_Draw_Status_1 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::Draw` 0x6A9540 读取每个保留条目（`src/ui/sidebar/sidebar_view.rs`、`src/app/presentation/sidebar_build.rs`），没有槽位数组或边界 |
| `0x6A9886` | `1002C4F0` | StripClass_Draw_Status_2 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::Draw` 0x6A9540 读取每个保留条目（`src/ui/sidebar/sidebar_view.rs`、`src/app/presentation/sidebar_build.rs`），没有槽位数组或边界 |
| `0x6A99BE` | `1002C430` | StripClass_Draw_BreakDrawLoop | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | gamemd `StripClass::Draw` 内部的绘制循环出口；引擎只绘制可见条目 |
| `0x6A9B4F` | `1002C550` | StripClass_Draw_TestFlashFrame | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::Draw` 0x6A9540 读取每个保留条目（`src/ui/sidebar/sidebar_view.rs`、`src/app/presentation/sidebar_build.rs`），没有槽位数组或边界 |
| `0x6A9EBA` | `1002C520` | StripClass_Draw_Status_3 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `StripClass::Draw` 0x6A9540 读取每个保留条目（`src/ui/sidebar/sidebar_view.rs`、`src/app/presentation/sidebar_build.rs`），没有槽位数组或边界 |
| `0x6AAD2F` | `1002C0E0` | SelectClass_ProcessInput_LoadCameoData1 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | 单击空槽不会执行任何操作，否则条目将决定 (`sync_cameos`, `cameo_click`) |
| `0x6AB0B0` | `1002C0B0` | SelectClass_ProcessInput_LoadCameo2 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | 右按请求状态是保留记录（`CameoRequestState`，`src/ui/sidebar/cameo_order.rs`） |
| `0x6AB49D` | `1002BF30` | SelectClass_ProcessInput_FixOffset1 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | gamemd 按标签页记录数组的偏移；引擎按建造图标身份确定点击（`sidebar_eva::cameo_click`） |
| `0x6AB4E8` | `1002BF50` | SelectClass_ProcessInput_FixOffset2 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | gamemd 按标签页记录数组的偏移；引擎按建造图标身份确定点击（`sidebar_eva::cameo_click`） |
| `0x6AB577` | `1002BF70` | SelectClass_ProcessInput_FixOffset3 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | 请求状态和预测进度：`pending_production_smoothed_stage`、`src/ui/sidebar/cameo_order.rs` |
| `0x6AB620` | `1002BFF0` | SelectClass_ProcessInput_FixOffset4 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | gamemd 按标签页记录数组的偏移；引擎按建造图标身份确定点击（`sidebar_eva::cameo_click`） |
| `0x6AB741` | `1002C010` | SelectClass_ProcessInput_FixOffset5 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | gamemd 按标签页记录数组的偏移；引擎按建造图标身份确定点击（`sidebar_eva::cameo_click`） |
| `0x6AB802` | `1002C030` | SelectClass_ProcessInput_FixOffset6 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | Started 请求是一条保留记录（`CameoRequestState::Started`） |
| `0x6AB825` | `1002C060` | SelectClass_ProcessInput_FixOffset7 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | gamemd 按标签页记录数组的偏移；引擎按建造图标身份确定点击（`sidebar_eva::cameo_click`） |
| `0x6AB92F` | `1002C0A0` | SelectClass_ProcessInput_FixOffset9 | `Ext/Rules/Hooks.CameoList.cpp` | 不适用 | gamemd 按标签页记录数组的偏移；引擎按图标身份确定点击（`sidebar_eva::cameo_click`） |
| `0x6ABBCB` | `1002C2A0` | StripClass_AbandonCameosFromFactory_GetPointer1 | `Ext/Rules/Hooks.CameoList.cpp` | 等价 | `Sidebar6ABAD0` -> `Strip6ABB60` 清除保留的工厂链接 (`src/app/sidebar_projection.rs`) |
| `0x6AC6D9` | `1002C1D0` | SidebarClass_FlashCameo | `Ext/Rules/Hooks.CameoList.cpp` | 已移植 | `flash_scan_limit`、`CameoStrips::flash_type_index`、`src/ui/sidebar/cameo_order.rs`：匹配覆盖整条条带 |
| `0x6A64C9` | `1002CDE0` | SidebarClass_AddCameo_Strip | `Ext/Rules/Hooks.Selects.cpp` | 等价 | 向空侧边栏添加图标会选中其标签页（`CameoTransitions::active_tab_destination`、`src/ui/sidebar/cameo_order.rs`） |
| `0x6A75B9` | `1002CE00` | SidebarClass_SetActiveTab_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A7619` | `1002CE30` | SidebarClass_SetActiveTab_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A793F` | `1002CE60` | SidebarClass_Update_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A79A0` | `1002CE90` | SidebarClass_Update_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A7EEE` | `1002D080` | sub_6A7D70_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A801C` | `1002D0B0` | sub_6A7D70_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6A96D9` | `1002CF30` | StripClass_Draw_Strip | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | 为插槽绘制的共享选择按钮的索引；引擎绘制并命中测试相同的项目列表 |
| `0x6ABF44` | `1002D0E0` | sub_6ABD30_Strip1 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6ABFB2` | `1002D100` | sub_6ABD30_Strip2 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | gamemd gadget-list 共享 SelectClass 按钮的管道；引擎为每个可见图标汇集一个命中区域，按需增长（`write_cameos`、`src/app/input/chrome_input.rs`） |
| `0x6AC02F` | `1002D130` | sub_6ABD30_Strip3 | `Ext/Rules/Hooks.Selects.cpp` | 不适用 | 选择按钮的工具提示注册；引擎从可见项目构建工具提示区域（`in_game_regions`，`src/app/input/tooltips.rs`） |
| `0x7346D0` | `10060DD0` | CSF_LoadBaseFile | `Misc/CSFLoader.cpp` | 等价 | 在基础表加载前标记表已加载并重置额外文件计数；`CsfFile::load_active`（`src/assets/csf_file.rs`）加载基础表，然后追加额外文件 |
| `0x734823` | `10060D60` | CSF_AllocateMemory | `Misc/CSFLoader.cpp` | 等价 | 分配 20,000 个标签槽 (`MaxEntries`) 而不是基表的计数，因此额外的文件可以添加标签；随着标签到达，Ares 表会增长 (`append_ares`)。 Ares 在其数组之外写入过去 20,000 个标签，VERA 保留它们 |
| `0x7349CF` | `10060F20` | StringTable_ParseFile_Buffer | `Misc/CSFLoader.cpp` | 不适用 | 在解析器的小读取之前将整个文件读入内存，速度发生变化； VERA 解析内存中已有的 CSF 字节 |
| `0x734A97` | `10060EE0` | CSF_SetIndex | `Misc/CSFLoader.cpp` | 已移植 | 如果有额外的文件，该值将转到槽 CSF_AddOrOverrideLabel (`0x734A5F`, `10060C80`) 选择的位置：现有标签或新标签； `append_ares`、`src/assets/csf_file.rs` |
| `0x734E83` | `10060E80` | CSF_LoadString_1 | `Misc/CSFLoader.cpp` | 已移植 | 以 `NOSTR:` 开头的标签在表查找之前显示自身其余部分；`CsfFile::get`/`text`（`ares_literal`）、`src/assets/csf_file.rs` |
| `0x734EC2` | `10060EC0` | CSF_LoadString_2 | `Misc/CSFLoader.cpp` | 已移植 | `MISSING:'label'` 文本按标签变成动态字符串，而不是每次调用新建缓冲区；文本相同，保留到 101 个字符（`ares_dynamic_text`、`CsfFile::text`） |
| `0x6AB773` | `10064520` | SelectClass_ProcessInput_ProduceUnsuspended | `Misc/Gadgets.cpp` | 已移植 | `produce_copies`、`src/app/input/sidebar_eva.rs`，由 `sidebar_cameo_press`、`src/app/input/dispatch.rs` 调用：轮班队列五个 PRODUCE 事件 |
| `0x4E42A0` | `10067000` | GameSetup_GetColorTooltip | `Misc/Interface.PlayerColors.cpp` | 等价 | 八种颜色和观战者的工具提示是`STT:PlayerColor*` (`src/ui/skirmish_shell/state/hit_test.rs`)； `Slot%d.Tooltip` 是残留 R2 |
| `0x4E4556` | `10067200` | hWnd_GetSlotColorIndex | `Misc/Interface.PlayerColors.cpp` | 不适用 | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4580` | `10067250` | hWnd_IsAvailableColor | `Misc/Interface.PlayerColors.cpp` | 不适用 | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E46BB` | `10067270` | hWnd_PopulateWithColors | `Misc/Interface.PlayerColors.cpp` | 不适用 | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4A41` | `10067340` | hWnd_SetPlayerColor_A | `Misc/Interface.PlayerColors.cpp` | 不适用 | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4B47` | `10067380` | hWnd_SetPlayerColor_B | `Misc/Interface.PlayerColors.cpp` | 不适用 | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4C9D` | `100673A0` | hWnd_UpdatePlayerColors_A | `Misc/Interface.PlayerColors.cpp` | 不适用 | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x4E4D67` | `100673E0` | hWnd_UpdatePlayerColors_B | `Misc/Interface.PlayerColors.cpp` | 不适用 | Win32彩色组合框记账； shell 跟踪每一行本身的声明 (`available_color_choices`, `color_claimed_by_other_row`, `src/ui/skirmish_shell/state/combos.rs`) |
| `0x69B69B` | `10066FC0` | GameModeClass_PickRandomColor_Unlimited | `Misc/Interface.PlayerColors.cpp` | 等价 | `ColorCount` 是 8，除非 uimd.ini 说更多，因此抽签是 `RandomRanged(0, 7)` 作为 `draw_collision_free_color`，`src/skirmish_launch.rs`；计数 > 8 为残留 R2 |
| `0x69B7FF` | `100671D0` | Session_SetColor_Unlimited | `Misc/Interface.PlayerColors.cpp` | 等价 | 相同抽签，`resolve_local_color` -> `draw_collision_free_color`，`src/skirmish_launch.rs`；计数 > 8 为残留 R2 |
| `0x69B949` | `10067090` | Game_ProcessRandomPlayers_ColorsA | `Misc/Interface.PlayerColors.cpp` | 等价 | 人类排的抽签相同，`resolve_human_color`，`src/skirmish_launch.rs`；计数 > 8 为残留 R2 |
| `0x69B97D` | `100670F0` | Game_ProcessRandomPlayers_ObserverColor | `Misc/Interface.PlayerColors.cpp` | 等价 | 观战者的颜色为 8 = `ColorCount` (`human.slot.color_index = 8`, `src/skirmish_launch.rs`)；计数 > 8 为残留 R2 |
| `0x69BA13` | `100670C0` | Game_ProcessRandomPlayers_ColorsB | `Misc/Interface.PlayerColors.cpp` | 等价 | AI 行同样抽签，`src/skirmish_launch.rs`；计数 > 8 为残留 R2 |
| `0x52EC18` | `10066CF0` | CampaignMenu_hDlg_PreHandleGeneral | `Misc/Interface.cpp` | 残留 | R1：活动列表模式（[UISettings] CampaignList），选择更改和摘要文本 |
| `0x52ED21` | `10066BA0` | CampaignMenu_hDlg_ClickedPlay | `Misc/Interface.cpp` | 残留 | R1：活动列表模式，播放开始选定的列表项 |
| `0x52EE04` | `10066DE0` | CampaignMenu_hDlg_SelectHoverSound | `Misc/Interface.cpp` | 等价 | 悬停语音：`CampaignSide::voice` 等于 ALL1/SOV1 的 `HoverSound` 默认值；配置的战役与 `HoverSound=` 属于 R1 |
| `0x52EF39` | `10066BE0` | CampaignMenu_hDlg_ImageMouseDown | `Misc/Interface.cpp` | 等价 | emblem press 是外壳的按下/释放处理(`CampaignShellState`)；只有第三个和第四个徽章是R1 |
| `0x52F00B` | `10066C40` | CampaignMenu_hDlg_PopulateCampaignList | `Misc/Interface.cpp` | 残留 | R1：活动列表模式从规则的活动中填充列表框 |
| `0x52F191` | `100669E0` | CampaignMenu_InitializeMoreButtons | `Misc/Interface.cpp` | 等价 | 默认 [UISettings] 给出盟军 + 苏联，如 `CampaignSide` (`src/ui/campaign_shell/mod.rs`)；配置的活动是剩余 R1 |
| `0x52F232` | `10066EA0` | CampaignMenu_hDlg_StartCampaign | `Misc/Interface.cpp` | 等价 | 默认 Battle 名称 ALL1 与 SOV1 由 `CampaignSide::campaign_name` 提供；配置的 Battle 名称属于 R1 |
| `0x60357E` | `10066B20` | CampaignMenu_SetAnimationDuration | `Misc/Interface.cpp` | 残留 | R1：第三个和第四个标志的动画计时器 |
| `0x60378B` | `10066970` | CampaignMenu_ChooseButtonPalette | `Misc/Interface.cpp` | 残留 | R1：`CampaignN.Palette` 用于标志（默认为 FSALG.PAL、FSSLG.PAL、FSBCLG.PAL） |
| `0x603A2E` | `10066910` | CampaignMenu_ChooseButtonImage | `Misc/Interface.cpp` | 残留 | R1：`CampaignN.Image` 用于标志（默认为 FSALG.SHP、FSSLG.SHP） |
| `0x6041ED` | `10066F20` | DialogFunc_SubText_CampaignIconA | `Misc/Interface.cpp` | 等价 | 徽章提示默认使用其 Subline，即 `CampaignSide::caption_key`；`CampaignN.Tooltip` 属于 R1 |
| `0x6041F5` | `10066F10` | DialogFunc_CampaignMenu_CampaignIconB | `Misc/Interface.cpp` | 不适用 | 6041ED 之后跳过 gamemd 自己的战役图标工具提示；没有对应的发动机 |
| `0x60A90A` | `10066B60` | CampaignMenu_StaticButtonImage | `Misc/Interface.cpp` | 残留 | R1：每个活动按钮的背景图像 |
| `0x62267F` | `10066F90` | Dialog_Show_GetTemplate | `Misc/Interface.cpp` | 不适用 | Win32对话框模板id缓存；引擎打开它自己的shell页面 |
| `0x6226EE` | `10066FA0` | Dialog_Show_UpdateControls | `Misc/Interface.cpp` | 不适用 | Win32 `updateMenu` 对话框创建后（控件移动和隐藏）；活动布局部分是 R1，主菜单按钮操作属于 Interface.Buttons |
