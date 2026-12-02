---
layout: default
title: "Ares 第四阵营默认值"
lang: zh-CN
---

# Ares 第四阵营默认值

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

附带 `ares.mix` 的游戏会在每个构建中读取这些键（[Ares](ares.md)）。其他游戏保持各自的三阵营行为。

`[Sides]` 本就注册任意数量的 Side 身份，国家的 `Side=` 从中选一个。Ares 3.0 给每个分配到的 Side 附加一个 `SideExt`。第四及之后的阵营，取值函数会回退到盟军的原版值，而各阵营自己的节可以覆盖它们：

| 键 | 第四阵营默认值（Ares 3.0） | 消费方 |
| --- | --- | --- |
| `Crew` | `[General] AlliedCrew` | `sim::crew_survival` |
| `Engineer` | `[General] Engineer` | 建筑幸存者中的工程师 |
| `Technician` | `[General] Technician` | 武装幸存者技术员的抽取 |
| `DefaultDisguise` | `[General] AlliedDisguise` | 间谍/永久伪装的构建，GetDisguise |
| `SurvivorDivisor` | `[General] AlliedSurvivorDivisor` | 建筑幸存者数量 |
| `AI.BaseDefenses` | `[AI] AlliedBaseDefenses` | AI 基地防御候选 |
| `AI.BaseDefenseCounts` | `[General] AlliedBaseDefenseCounts` | BasePlan 重算/预检 |
| `ParaDrop.Types` + `ParaDrop.Num` | `[General] AllyParaDropInf/Num`（两个键都要有） | 通用空投，位于[国家层](ares-country-paradrop.md)之后 |
| `ParaDrop.Aircraft` | SideExt 初始化时解析出的 `PDPLANE`；`none` 回退到 `PDPLANE` | 空投载机 |
| `Parachute.Anim` | 未设置：沿用既有的 `[General] Parachute=` / NPSE `VehicleParachute=` 所有者；`none`：`PARACH` | 附加的伞盖 |
| `ToolTipColor` | `164,210,255` | 游戏内工具提示的文字/边框 |
| `GraphicalText.Image` + `GraphicalText.Palette` | 未设置：InitGame 的字面量 `GRFXTXT.SHP` / `.PAL` | 胜利/失败横幅（`app::presentation::outcome_banner`） |
| `CampaignScore.Background` / `.Transition` / `.Animation` / `.Palette` | `SideExt::initialize` 中该阵营那一行（盟军 `ASCRBKMD/ASCRTMD/ASCRAMD` + `ASCORE.PAL`，苏军 `SSCRBKMD…` + `SSCORE.PAL`，尤里及更后的阵营 `SYCRBKMD…` + `YSCORE.PAL`） | 战役 StandaloneScore 美术（`render::main_menu_shell_chrome::build_campaign_score_art`） |
| `MultiplayerScore.Background` / `.Palette` | `MPASCRNL.SHP` + `MPASCRN.PAL`、`MPSSCRNL.SHP` + `MPSSCRN.PAL`、`MPYSCRNL.SHP` + `MPYSCRN.PAL` | 遭遇战结算画面美术（`build_score_art`） |
| `MultiplayerScore.Bars` | `mpascrnlbar~~.pcx` / `mpsscrnlbar~~.pcx` / `mpyscrnlbar~~.pcx` | 十条分数条；第一个 `~~` 换成两位数的条带编号 |
| `CampaignScore.UnderParTheme` / `.OverParTheme` | `SCORE` | 战役对话框 `0x103` 在 `WM_INIT` 时启用的主题，由与排名字符串相同的 `0x6C9231` 比较选出 |
| `DialogBackground.Image` + `.Palette` | 未设置：原版 `PUDLGBGN/A/S/Y.SHP` 配按阵营的 `DIALOG(N/Y).PAL` | 外壳对话框边框的三个阵营槽位 |
| `MultiplayerScore.WinTheme` / `.LoseTheme` | `SCORE` | 遭遇战对话框 `0x108` 启用的主题，依据本地玩家的 `HouseClass+0x1F5` 战败标志选出 |
| `MessageTextColor` | 运行时 ColorScheme 21（`[Colors]` 条目 10） | 地图动作 11 的消息 |
| `Sidebar.MixFileIndex` | 1 | 侧边栏 MIX |
| `Sidebar.YuriFileNames` | no | 侧边栏文件名 |
| `EVA.Tag` | 索引 0（盟军） | EVA 队列 |

每个结算名称都各自替换，正如 `0x1002F270` 会把每个 SideExt 字段逐个复制到 gamemd 的缓冲区，因此 Ares 游戏永远不会选中 640 宽的 `*SM.SHP` 图：`SideExt::initialize` 始终保留中号名称。SideExt 读取器还保留 `HunterSeeker`，Hunter Seeker 发射时会读取它（[ares-hunter-seeker.md](ares-hunter-seeker.md)）。`DialogBackground.*` 供外壳对话框边框使用：`0x622223` 处的钩子（函数体 `0x1002FB50`）在两个已加载槽位都非空时，用该阵营的图像与调色板替换三个按阵营选择的背景，并在 `0x62226A` 处恢复；`0x62225F` 的无会话分支仍是 `PUDLGBGN.SHP`，因为钩子没有补它。游戏加载的写入器 `0x1002ECC0` 只在名称已设置且文件加载成功时填充槽位，所以缺失或无法加载的文件会保留原版选择。`GraphicalText.*` 由胜利/失败横幅消费：`Game_LoadUI_LoadSideData`（`0x1002F4A0`）通过 `0x1002ECC0` 的写入器把本地阵营的两个文件装进覆盖槽，绘制钩子 `0x1002FAD0`（补丁点 `0x6D4E79`）再通过 `0x1002DF00` / `0x1002DF10` 读取每个槽，而这两者会按槽回退到 InitGame 的字面量 `GRFXTXT` 表面。

## 读取语义

`SideExt::constructor @ 0x1002D9F0` 把字段留在零/`-1` 的成员默认值上。`SideExt::initialize @ 0x1002E190` 在首次到达的那一遍应用上面的 ID 默认值。随后 `0x1002E450..0x1002EA4C` 的读取器按原生顺序读取当前 INI：

`AI.BaseDefenseCounts`、`AI.BaseDefenses`、`Crew`、`Engineer`、`Technician`、`DefaultDisguise`、`EVA.Tag`、`Parachute.Anim`、`ParaDrop.Aircraft`、`ParaDrop.Types`、`ParaDrop.Num`、`Sidebar.MixFileIndex`、`Sidebar.YuriFileNames`、`ToolTipColor`、`SurvivorDivisor`、`MessageTextColor`、`HunterSeeker`，然后是结算/图形/对话框相关的键。

ReadString 返回 0 时，每个读取器都保留当前字段，所以缺省或空键会保留，未知的类型名或方案名同样保留。只有 `none`/`<none>`（`0x10003950`）才写入 null：类型引用变为显式未设置，索引（`ParaDrop.Aircraft`、`MessageTextColor`）变为 -1，0x20 定长字符串变为空。已注册的类型名才会写入字段。向量遵循 `NullableVector`（`0x1002EB00`/`0x1002EB60`）：`<default>` 回到取值函数的回退值，其他任何非空值都会替换整个向量，并跳过未知类型名。`ParaDrop.Types` 只保留 InfantryType 与 UnitType 身份。定长字符串保留前 31 字节。`MessageTextColor` 通过与国家颜色读取器相同的 kind-1 ColorScheme 查找（`0x1001BB30`）解析，范围是此前已保留的所有 `[Colors]` 条目。

## 证据

原生地址区间读自已安装的 Ares 3.0 DLL（NPSE 的 `Ares.dll`，与 `tools/rules_oracle/ares_side_sidebar.py` 所用为同一构建）：

- 默认取值函数：Crew `0x1002DE60`、Disguise `0x1002DEA0`、Engineer `0x1002DEE0`、SurvivorDivisor `0x1002E130`、Technician `0x1002E170`、BaseDefenses `0x1002DDD0`、BaseDefenseCounts `0x1002DD40`、ParaDrop.Num `0x1002DFB0`、ParaDrop.Types `0x1002E060`、Parachute.Anim `0x1002E0F0`；
- 消费方：建筑乘员数量 `0x1004C6E0`、建筑乘员 `0x1004C650`、科技对象乘员 `0x1004C780`、伪装 `0x52267D`/`0x6F422F`、基地防御挑选 `0x507BCA`/`0x507DBA`/`0x507FAA`、经国家取值函数的空投载机与伞盖 `0x1001BCB0`/`0x1001BBC0`、工具提示 `0x72F440`、消息颜色 `0x6DE0D3`、触发阵营 `0x1002F2D0`；
- SideExt 状态保留在既有的 `ProcessedType` 所有者上（`src/rules/native_processing.rs`），一次性投影进 `RuleSet`（`src/rules/ruleset.rs`），由上面的消费方共享。

## 残留

- 遭遇战主题名在构建结算模型时解析一次，而原生在每次 `0x5C9B75` 调用时都会重读该阵营的字段；本地玩家的 `HouseClass+0x1F5` 若在终局快照之后变化，仍会保留对话框已经启用的主题。
- 对话框要用的那一对在每次游戏加载时解析一次：外壳边框图集保留三个阵营槽位，加载解析出不同的一对时会丢弃重建，所以在两场对局之间改了 `DialogBackground.*` 的阵营会在下次绘制时重建。槽位 0（`PUDLGBGN`）属于进程内美术，从不重建。
- 自定义的 `AI.BaseDefenseCounts` 向量若比难度那一行短，会被预检当作缺少难度而拒绝；原生越过向量末尾的读取本身就是未定义数据。
- 存档保存这些新字段；带已移除 `ares` 特性的旧构建写出的存档无法加载。
- 在 Ares 生效且编译了 NPatch 时，`Parachute.Anim` 优先于 NPSE `VehicleParachute=` 与原版伞盖。共享站点 `0x5F5ADD` 上已安装 DLL 的钩子顺序尚未单独证实。
- 第四阵营的侧边栏几何沿用现有的非零（苏军）布局，文件则取自 `Sidebar.MixFileIndex` / `Sidebar.YuriFileNames`。Ares 没有增加第四种几何布局族。
- 未保留侧边栏配置的阵营（仅靠这些键启用 Ares、按原版方式读取的游戏）会绘制三个原版侧边栏，而不是中止对局加载（`build_sidebar_chrome_set`）。
