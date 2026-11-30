---
layout: default
title: "Ares第四面默认值"
lang: zh-CN
---

# Ares第四面默认值 <a id="ares-fourth-side-defaults"></a>

[English](../ares-side-defaults.md) · **简体中文** · [Deutsch](../de/ares-side-defaults.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


搭载 `ares.mix` 的游戏会在每个版本中读取这些键 ([Ares](ares.md))。其他游戏保留其三边行为。

`[Sides]` 已经注册了任意数量的 Side 身份；一个国家/地区的`Side=` 选择一个。 Ares 3.0 为每个分配的 Side 附加一个`SideExt`。对于第四方或之后的一方，吸气剂会回落到盟军库存值，而一方自己的部分可以替换它们：

|关键|第四面默认（Ares3.0） |消费者 |
| --- | --- | --- |
| `Crew` | `[General] AlliedCrew` | `sim::crew_survival` |
| `Engineer` | `[General] Engineer` | 建筑幸存者工程师 |
| `Technician` | `[General] Technician` | 武装幸存者技术员卷 |
| `DefaultDisguise` | `[General] AlliedDisguise` | 间谍/永久伪装结构，GetDisguise |
| `SurvivorDivisor` | `[General] AlliedSurvivorDivisor` | 建筑幸存者计数 |
| `AI.BaseDefenses` | `[AI] AlliedBaseDefenses` | 人工智能基地防御候选人 |
| `AI.BaseDefenseCounts` | `[General] AlliedBaseDefenseCounts` | 基本计划重新计算/预检 |
| `ParaDrop.Types` + `ParaDrop.Num` | `[General] AllyParaDropInf/Num`（需要两把钥匙） | 后面 |
| `ParaDrop.Aircraft` | `PDPLANE` resolved at SideExt initialization; `none` falls back to `PDPLANE` | 伞降飞机 |
| `Parachute.Anim` | 取消设置：现有`[General] Parachute=` / NPSE `VehicleParachute=` 所有者； `none`：`PARACH` | 附顶篷 |
| `ToolTipColor` | `164,210,255` | 游戏内工具提示文本/边框 |
| `GraphicalText.Image` + `GraphicalText.Palette` | 未设置：InitGame 的文字 `GRFXTXT.SHP` / `.PAL` | victory/defeat banner (`app::presentation::outcome_banner`) |
| `CampaignScore.Background` / `.Transition` / `.Animation` / `.Palette` | the side's row of `SideExt::initialize` (Allied `ASCRBKMD/ASCRTMD/ASCRAMD` + `ASCORE.PAL`, Soviet `SSCRBKMD…` + `SSCORE.PAL`, Yuri and later sides `SYCRBKMD…` + `YSCORE.PAL`) | Campaign StandaloneScore art (`render::main_menu_shell_chrome::build_campaign_score_art`) |
| `MultiplayerScore.Background` / `.Palette` | `MPASCRNL.SHP` + `MPASCRN.PAL`, `MPSSCRNL.SHP` + `MPSSCRN.PAL`, `MPYSCRNL.SHP` + `MPYSCRN.PAL` | 小冲突得分屏幕艺术 (`build_score_art`) |
| `MultiplayerScore.Bars` | `mpascrnlbar~~.pcx` / `mpsscrnlbar~~.pcx` / `mpyscrnlbar~~.pcx` | 十个分数段；第一个 `~~` 采用两位数的乐队编号 |
| `CampaignScore.UnderParTheme` / `.OverParTheme` | `SCORE` | 活动对话框`0x103` 主题从`WM_INIT` 开始，通过与排名字符串相同的`0x6C9231` 比较来选择 |
| `DialogBackground.Image` + `.Palette` | 未设置：股票`PUDLGBGN/A/S/Y.SHP`与`DIALOG(N/Y).PAL`并排 | shell 对话框 chrome 的三个侧面插槽 |
| `MultiplayerScore.WinTheme` / `.LoseTheme` | `SCORE` | 主题小冲突对话框`0x108`开始，选择本地玩家的`HouseClass+0x1F5`击败旗帜 |
| `MessageTextColor` | 运行时 ColorScheme 21（`[Colors]` 条目 10） | 地图操作 11 消息 |
| `Sidebar.MixFileIndex` | 1 | 侧边栏 MIX |
| `Sidebar.YuriFileNames` | 没有 | 侧边栏文件名 |
| `EVA.Tag` | 索引 0（盟军） | EVA队列 |

每个乐谱名称都会自行替换，就像 `0x1002F270` 将每个 SideExt 字段复制到 gamemd 缓冲区上一样，因此 Ares 游戏永远不会选择 640 宽的 `*SM.SHP` 形状：`SideExt::initialize` 始终保留中等名称。 SideExt 读取器还保留 `HunterSeeker`，Hunter Seeker 启动时读取的内容是 ([ares-hunter-seeker.md](ares-hunter-seeker.md))。 `DialogBackground.*` 为 shell 对话框 chrome 提供信息：`0x622223` (body `0x1002FB50`) 处的钩子将侧面的图像和调色板替换为三个侧面选择的背景，同时两个加载的插槽均非空，并在 `0x62226A` 处恢复； `0x62225F` 处的无会话分支仍保留为 `PUDLGBGN.SHP`，因为挂钩不会对其进行修补。游戏加载编写器 `0x1002ECC0` 仅在设置其名称且加载文件时才填充每个槽，因此丢失或不可加载的文件会保留库存选择。 `GraphicalText.*`被胜利/失败横幅消耗：`Game_LoadUI_LoadSideData`（`0x1002F4A0`）通过`0x1002ECC0`处的写入器将本地侧的两个文件加载到覆盖槽中，并且绘制钩子`0x1002FAD0`（补丁站点`0x6D4E79`）通过`0x1002DF00` / `0x1002DF10`读取每个槽，这回落到InitGame的文字`GRFXTXT` 每个槽的表面。

## 读者语义 <a id="reader-semantics"></a>

`SideExt::constructor @ 0x1002D9F0` 将字段保留为零/`-1` 成员默认值。 `SideExt::initialize @ 0x1002E190` 在第一个到达的通道上应用上面的 ID 默认值。 `0x1002E450..0x1002EA4C` 处的读取器然后按本机顺序读取当前 INI：

`AI.BaseDefenseCounts`、`AI.BaseDefenses`、`Crew`、`Engineer`、`Technician`、`DefaultDisguise`、`EVA.Tag`、`Parachute.Anim`、`ParaDrop.Aircraft`、`ParaDrop.Types`、`ParaDrop.Num`、`Sidebar.MixFileIndex`、`Sidebar.YuriFileNames`、 `ToolTipColor`、`SurvivorDivisor`、`MessageTextColor`、`HunterSeeker`，然后是乐谱/图形/对话键。

当 ReadString 返回 0 时，每个读取器都会保留其当前字段，因此会保留缺失的或空的键，未知的类型或方案名称也会保留。只有 `none`/`<none>` (`0x10003950`) 存储 null：类型引用显式取消设置，索引（`ParaDrop.Aircraft`、`MessageTextColor`）变为 -1，0x20 固定字符串变为空。注册的类型名称设置该字段。向量遵循 `NullableVector` (`0x1002EB00`/`0x1002EB60`)：`<default>` 返回 getter 回退，任何其他非空值替换向量，跳过未知类型名称。 `ParaDrop.Types` 仅保留 InfantryType 和 UnitType 身份。固定字符串保留其前 31 个字节。 `MessageTextColor` 通过国家/地区颜色读取器使用的相同 kind-1 ColorScheme 查找 (`0x1001BB30`) 解析迄今为止保留的每个 `[Colors]` 条目。

## 证据 <a id="evidence"></a>

本机跨度从已安装的 Ares 3.0 DLL 读取（NPSE `Ares.dll`，与`tools/rules_oracle/ares_side_sidebar.py` 相同的版本）：

- 默认吸气剂：乘员`0x1002DE60`、伪装`0x1002DEA0`、工程师`0x1002DEE0`、SurvivorDivisor `0x1002E130`、技术员`0x1002E170`、BaseDefenses `0x1002DDD0`、BaseDefenseCounts `0x1002DD40`、ParaDrop.Num `0x1002DFB0`、ParaDrop.Types `0x1002E060`，降落伞.动画`0x1002E0F0`；
- 消费者：建筑人员数量`0x1004C6E0`，建筑人员`0x1004C650`，技术人员`0x1004C780`，伪装`0x52267D`/`0x6F422F`，基地防御选择`0x507BCA`/`0x507DBA`/`0x507FAA`，通过国家吸气剂的伞降飞机和冠层`0x1001BCB0`/`0x1001BBC0`，工具提示`0x72F440`，消息颜色`0x6DE0D3`，触发侧`0x1002F2D0`；
- SideExt 状态保留在现有 `ProcessedType` 所有者 (`src/rules/native_processing.rs`) 上，一次投影到 `RuleSet` (`src/rules/ruleset.rs`) 中，并由上面的使用者共享。

## 残差 <a id="residuals"></a>

- 当构建分数模型时，小冲突主题名称会被解析一次，而本机会在每次 `0x5C9B75` 调用时重新读取一方的字段；本地播放器，其 `HouseClass+0x1F5` 在终端快照保持主题已启动后发生变化。
- 每个游戏负载都会解析一次对话框对：外壳镀铬图集保留三个侧面插槽，并在负载解析不同的对时被丢弃，因此在比赛之间更改其 `DialogBackground.*` 的侧面会在下一次绘制时重建。插槽 0 (`PUDLGBGN`) 是工艺美术，从未重建。
- 比难度行短的自定义 `AI.BaseDefenseCounts` 向量会被预检视为缺失难度而拒绝；通过向量的本机读取是未定义的数据。
- 保存保存新字段；无法加载具有已停用 `ares` 功能的旧版本的保存。
- 在使用 Ares 并编译 NPatch 的情况下，`Parachute.Anim` 优先于 NPSE `VehicleParachute=` 和 Stock canopy。共享 `0x5F5ADD` 站点上安装的 DLL 的钩子顺序没有单独得到证明。
- 第四面的侧边栏几何形状使用现有的非零（苏联）布局，而其文件来自`Sidebar.MixFileIndex` / `Sidebar.YuriFileNames`。 Ares 没有添加第四个几何族。
- 没有保留侧边栏配置的一方（Ares仅通过其按键玩游戏，请阅读常用方式）绘制三个常用侧边栏，而不是停止比赛负载（`build_sidebar_chrome_set`）。
