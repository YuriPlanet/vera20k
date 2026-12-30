---
layout: default
title: "外部启动"
lang: zh-CN
---

# 外部启动

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

游戏外的启动器用 `-SPAWN` 和 `spawn.ini` 开始一场比赛。在此之前，无头命令会回答该次启动所需的信息：`--version` 说明这是哪个构建，`--probe` 说明这次启动要对照什么，随机地图命令则生成随机地图房间所用的文件。探测和随机地图命令在 `VERA.INI` 指明游戏文件夹的目录中运行；版本命令不需要。它们都不打开窗口，只向 stdout 打印一行 JSON 并以 0 退出；失败时以非零值退出，原因写到 stderr。浏览器包把它们导出为函数（[Wasm 指南](../en/wasm.md)）。

## 版本 <a id="version"></a>

```sh
vera20k --version
vera20k --probe --version
```

两者都打印探测结果的 `version` 和 `build_identity`（见下），不输出其他内容，也不需要游戏文件夹、原版文件或规则：

```json
{"version":"0.3.9:<network build>","build_identity":{"package_version":"0.3.9","network_build":"<sha-256>","phobos":false,"npatch":true,"target":"macos","commit":"00f524cc8…"}}
```

`package_version` 来自 `Cargo.toml`，发布构建在生成后会立刻提升它，因此开发构建会写出它将要导向的发布版本。`commit` 是构建器在构建时写入 `VERA20K_COMMIT` 的提交（发布工作流会这样做），否则为 `null`。`commit` 和 `target` 都不决定谁能一起游戏；`version` 才决定。

在此命令之前构建的版本会把 `--version` 当作未知启动参数并启动游戏，同时以用法错误拒绝 `--probe --version`。可能遇到这类构建的启动器应改用 `--probe --version` 询问，并把失败视为“此构建无法说明”。在浏览器中，`version()` 返回同样的 JSON 文本；它不需要导入文件，缺少它的包也就没有该导出。

<a id="probe"></a>
## 探测

```sh
vera20k --probe [--ra2-dir <dir>] [--map <map-file>] [--mod <folder> | --no-mod] [--ares Auto|On|Off] [--phobos Auto|On|Off] [--room <room-file> [--service-url <lobby>]]
```

它报告多人游戏的 `version`（`[Settings] ExpectedVersion`）及其组成部分（`build_identity`，即[版本](#version)打印的内容）、默认模式的 `rules_digest`（`ExpectedRulesDigest`）和 `game_modes` 中每个已加载模式的摘要、给定 `map` 的信息（`file`、`byte_length`、用于 `ExpectedMapDigest` 的 `source_sha256`、`effective_digest`）及其 `max_start_waypoints`、`Side=` 值（`countries`）、`Color=` 值（`colors`）、单人启动可启动的 `campaigns`，以及构建带有下述随机地图命令时的 `"generate_map": true`。缺少该字段的构建会为 `--generate-map` 启动游戏，因此要先检查它。`max_offline_houses` 是一次仅有一名人类且没有 `[Relay]` 段的启动最多能安排的阵营数，为 120，与离线遭遇战相同：`AIPlayers` 最多 119，AI 行是 `Multi2` 到 `Multi120`，起始点（`[SpawnLocations]`）和 `[HouseTeams]` 编号为 0 到 119。其他启动最多安排 30 个阵营，起始点和队伍编号为 0 到 29。缺少该字段的构建在每次启动中最多安排 30 个。`"shared_starts": true` 表示构建会读取[共享启动](#shared-starts)；没有该字段的构建会拒绝共享启动。`"cooperative_shared_starts": true` 表示它在 Cooperative 中也会读取共享起始点；没有该字段的构建在该模式下会拒绝。`"spectators_alone": true` 表示它能开始所有人类都在[观战](#spectators)、两个或更多 AI 对战的启动，带不带 `[Relay]` 都行；没有该字段的构建会拒绝这样的单人启动。`"house_bots": true` 表示它能安排[机器人座位](#bot-seats)，`bots` 列出本机 Bots 文件夹中的机器人（每个文件的 `file` 和 `sha256`）；没有这两个字段的构建会拒绝 `[HouseBots]`。游戏文件夹来自 `VERA.INI`，除非 `--ra2-dir` 指定一个；mod 来自 `VERA.INI`，除非 `--mod` 或 `--no-mod` 选择；Ares 与 Phobos 设置来自 VERA.INI，除非 `--ares` 或 `--phobos` 指定 `spawn.ini` 的 `[Settings] Ares=` 或 `[Settings] Phobos=` 将采用的值；[RA2 模式](ra2-mode.md)来自 VERA.INI 或 `-ra2`，与游戏接受的方式一致；`--generate-map` 也以同样方式采用 RA2 模式。在浏览器中，`probe(map_name)` 返回同样的 JSON 文本。加上 `--room` 时，探测还会报告 `room`，即游戏将告诉[在线房间](#online-rooms)的内容。

模式目录是所选 mod 的 `[Files] Modes`，默认是 `MPModesMD.ini`。当探测器的类别支持遭遇战时，探测器默认使用已加载的模式 1，否则使用第一个已加载的遭遇战模式。选择其他 `GameMode` 的启动应使用 `game_modes` 中对应行的摘要。自定义 ID 也会报告；如果目录没有模式 1，启动器必须在 `spawn.ini` 中显式指定所选 id。

离线遭遇战（仅一名真人玩家，且无 `[Relay]` 段）使用 `game_modes` 中所选模式的 `offline_rules_digest` 作为 `ExpectedRulesDigest`。该摘要包含玩家自己的设置，包括各工厂独立生产队列、建筑生产队列、原版 AI 和单项超级武器数量上限。旧版引擎缺少此字段时，离线遭遇战应省略 `ExpectedRulesDigest`。联机对战继续使用所选模式或房间的 `rules_digest`。

<a id="rules-parts"></a>
### 规则部分

`rules_parts` 位于 `rules_digest` 旁边，也出现在每个 `game_modes` 行中，是该摘要的分部形式，因此当两名玩家的摘要不一致时，启动器可以说明差异在哪里。缺少该字段的构建只报告摘要。这些部分从不决定比赛：只要 `rules_digest` 一致，游戏就能一起开局。

```json
{"v":2,"digest":"<16 hex>",
 "files":[{"id":"rules","name":"rulesmd.ini","digest":"<16 hex>","source":"retail","changed":false},
          {"id":"art","name":"artmd.ini","digest":"<16 hex>","source":"loose","changed":true,
           "sections":["General","NUKE"],"sections_more":0}],
 "settings":{"terrain_deformation":false,"superweapon_limit":0,"ares":"auto","ares_mix":false,
             "ini_roots_stock":true,"mod":null,
             "ini":{"VERA":{"Ares":"Auto","Kratos":"Auto","NPatch":"Auto","Phobos":"Auto",
                            "RA2Mode":"no","SuperweaponLimit":"0",
                            "TerrainDeformation":"no","WasmBudget":"0"}}},
 "mod_check":null}
```

`v` 为 2：约定的 INI 始终点名 `VERA.Phobos`，即使 Phobos 关闭时也是如此。读取这些字段的
启动器无需改动；这是更晚的格式，不是新的决定。

- `digest`：对象去掉 `digest` 后的紧凑 JSON 的 SHA-256 前 16 个十六进制数字，键按所示顺序排列。相同的部分在每个平台上给出相同的摘要。
- `files`：`rules_digest` 的每个组成部分对应一个部分，按其顺序：`rules`（不含选项开关的规则根，由 `settings` 指明）、`langrule`（仅在读取时）、`art`、`ai`、`mode`（模式的 INI；没有 INI 的模式没有此项）、每个地形的 INI 对应 `theater:<ini 名>`、`tiles`（游戏文件夹改动的地形图块），以及带 mod 时的 `mod_files`（其文件夹）和 `map_additions`（如果有）。没有 mod 时，地形部分是原版安装附带的副本（`source` 为 `retail`，未改动），`tiles` 为 `absent`：原版游戏把其文件夹中的地形文件留给每场比赛（[Networking](Networking.md)），因此它们不属于任何部分。`name` 是文件名，绝不是路径；`digest` 是该部分摘要的前 16 个十六进制数字，或 `absent`；`source` 为 `retail`（原版档案）、`loose`（游戏文件夹中的文件）、`mix:<archive>`（另一个档案的小写名称，例如 `expandmd99.mix`）、`mod` 或 `unknown`；`changed` 表示它是否与原版副本不同。改动的 INI 会在 `sections` 中列出与原版副本不同的段（新增、删除或修改），排序后最多 20 个，其余数量计入 `sections_more`。`ai` 部分和 `rules_digest` 指向游戏文件夹的 AI INI。不安排电脑的网络比赛会改读原版副本（[Networking](Networking.md)），因此两个仅在 `ai` 上不同的游戏仍能一起参加这样的比赛，尽管摘要不同：比较 `rules_digest` 的启动器仍会像以前一样把它们分开。
- `settings`：游戏实际采用的选项开关（`terrain_deformation`、`superweapon_limit`、`building_production_queue`，最后一项仅在单人游戏中启用时显示）、按摘要计算方式表示的 Ares 设置（当设置决定打开哪个游戏时为 `on` 或 `off`；`auto` 表示自动，以及自动会打开游戏的设置，例如无 mod 时的关闭）、`ares.mix` 是否已挂载、启动规则启用 Kratos 时的 `kratos: true`、任何 NPatch 功能或修复参与时的 `npatch: true`、其修复链参与时的 `npatch_fixes: true`、启动规则启用 Phobos 时的 `phobos: true`（关闭时均省略）、`resources` 下列出的 INI 根和地形后缀是否都属于 YR（`ini_roots_stock`）、[RA2 模式](ra2-mode.md)开启时的 `ra2: true`（关闭时省略），以及 mod（`title` 和 `version`，来自其 `mod.ini`，否则用其文件夹名；没有时 `version` 为空）。当 mod 需要 Ares，或游戏以 YR 之外的名字读取这些 INI 根或档案之一时，`resources` 会按摘要比较它们的方式列出，全部小写：`requires_ares`、`roots`（规则、美术、AI、模式和地图目录）和 `archives`（扩展与地图前缀、多人游戏与主题档案、电影前缀）；否则省略。声音、EVA、主题、战役、任务和地图选择的根都不在任何部分中：摘要不比较它们的名称。从 mod 的静态补丁表读取的文件，会贡献与其在 `mod.ini` 中等价声明相同的资源名称和摘要输入。房主启用自动化时，规则部件包含 `settings.automation_allowed: true`。玩家界面上的名称是“Allow automation”。开关关闭时省略该字段。`settings.ini` 以 VERA.INI 形式列出本次启动实际生效的设置，包括默认值。`[VERA]` 键为 `Ares`、`Kratos`、`NPatch`、`Phobos`、`RA2Mode`、`TerrainDeformation`、`SuperweaponLimit` 与 `WasmBudget`。启动器可以按段与键显示差异。要套用房主的设置，先用玩家自己的探针确定哪些段与键可以写入。忽略未知的段/键对。只接受游戏为该键所写格式的单行标量字符串，并通过 INI 写入器赋值。再次探测并在启动前比较 `rules_digest`。离开房间时恢复玩家原来的文件条目，并删除原本不存在的键。新构建可以通过自己的探针暴露新的键。来自游戏文件夹（`ares_mix`）或 VERA.INI（`ini_roots_stock` 与 `resources`）的设置会单独报告。
- `mod_check`：带 `mod-files.txt` 的 mod，其文件与该列表的差异（`changed`、`missing`、`extra`，每类最多 20 个路径）；否则为 null。它可以列出 `mod_files` 部分遗漏的文件：只用于显示、播放或讲述某些内容的文件，例如 `.csf`（[Networking](Networking.md)）。

对象最多 8192 字节：先截断较长的列表，再把自由文本（文件名、来源、mod 的标题和版本、`resources` 名称）截到 64 个字符，最后从末尾截断文件；`digest` 始终是实际发送对象的摘要。

`ExpectedRulesDigest` 不一致的 `-SPAWN` 启动会像以前一样失败，并给出原因；其 `spawn_result.json`（浏览器中为 `spawn:finished:` 报告）会加入 `"failure": "rules_mismatch"` 和该游戏在启动模式下的 `rules_parts`。网络比赛在开始时记录其 `Rules parts:`。当启动器的比赛在开始时被拒绝时，游戏内的提示框会说明本游戏相对原版游戏改了什么，启动器则显示详细信息。

## 共享启动 <a id="shared-starts"></a>

在任何模式中（包括 Cooperative），两个或更多参与的人类可以写入同一个显式 `[SpawnLocations] MultiN` 起始点。随后他们共同控制一个阵营，就像在 VERA 自己的房间中选择同一起始点的玩家那样（[Networking](Networking.md)）。该起始点上 `SourceIndex` 最低的人类领队：阵营采用领队的 `Side`、`Color` 和队伍，其他玩家的对应值被忽略。凡是要统计阵营数量时，该阵营只计一次：地图的起始点、最多八个阵营的不同颜色、多人启动所需的两名参赛者（Cooperative 中两名搭档都计入），以及模式允许的队伍。在 Cooperative 中，该阵营还代表第二名搭档空出的人类起始点，因此任务为该玩家准备的单位和援军仍会交给这对搭档。每名玩家保留自己的 `SourceIndex`、中继授予和 `ResumePings` 条目，因此 `PlayerCount` 和 30 名参与者的上限仍然计入每个人。在 `spawn.ini` 中，AI 从不共享起始点，无论对象是人类还是另一个 AI；观战者仍然没有起始点。先检查探测结果的 `shared_starts`，Cooperative 还要检查 `cooperative_shared_starts`。[房间文件](#online-rooms)则按其房间的方式安排所有人的座位：此时由房间中行号最低的人类领队共享起始点，使用房间给他的国家、颜色和队伍；电脑玩家也可以站在某个人类的起始点上。

## 观战者 <a id="spectators"></a>

`[IsSpectator] MultiN=yes` 让人类玩家 `MultiN` 观战：它不占国家、颜色、起点和队伍，因此不写它的 `[SpawnLocations]` 条目，它也不在任何 `[MultiN_Alliances]` 里。多人启动可以在玩家之外加入观战者，也可以像 VERA 房间那样让所有人观看两个或更多 AI 对战（[联网](Networking.md)）。单人启动（`PlayerCount=1`，没有 `[Relay]`）也可以有一名观战者，与遭遇战的“观战者”相同：唯一的人类观战，两个或更多 AI 对战（`AIPlayers=2` 或更多，且不能全在同一队），游戏会给它观战者的颜色。对局一直进行到只剩一个 AI 或一支 AI 队伍为止。观战者看不到胜负结果，但它的 `spawn_result.json` 报告其观战者阵营的 `lost`，也不列出获胜者。早于此的构建会拒绝单人观战者，并说明原因：请先检查探测结果的 `spectators_alone`。

所有人类都在观战的启动也可以带 `[Relay]`。这时由中继给这唯一的 source 排序，大厅的证书必须标记为单独排序（ordered alone），与一人打 AI 时相同（[观看](#watching)）；没有该标记，中继不会开始这场比赛。纯观战者从观战者的座位跟随：看观战栏和全图。

```ini
[Settings]
Name=Watcher
Scenario=spawnmap.ini
PlayerCount=1
AIPlayers=2
[IsSpectator]
Multi1=yes
[HouseHandicaps]
Multi2=0
Multi3=0
[HouseCountries]
Multi2=0
Multi3=8
[HouseColors]
Multi2=0
Multi3=1
```

## 机器人座位 <a id="bot-seats"></a>

电脑玩家可以由机器人模块而不是游戏自带的 AI 操控（[RFC 0001 第 6j 节](rfcs/0001-wasm-extension-modules.md#6j-机器人座位)）。机器人是玩家设置文件夹下 Bots 文件夹（与 `Maps`、`Mods` 并列；浏览器中是页面用 `import_bot_file` 填充的文件夹，见 [Wasm](wasm.md#bots)）中的 `.wasm` 文件。`[HouseBots] MultiN=` 为电脑玩家 `MultiN` 指定文件，`[HouseBotDigests] MultiN=` 给出该文件内容的 SHA-256，每个座位两者都要写。两个座位可以写同一个文件，各自运行一份独立的机器人。加上一名观战者，就能看两个机器人对战：

```ini
[Settings]
Name=Watcher
Scenario=spawnmap.ini
PlayerCount=1
AIPlayers=2
[IsSpectator]
Multi1=yes
[HouseHandicaps]
Multi2=1
Multi3=1
[HouseCountries]
Multi2=0
Multi3=8
[HouseColors]
Multi2=0
Multi3=1
[HouseBots]
Multi2=rush.wasm
Multi3=armor.wasm
[HouseBotDigests]
Multi2=92af3623c351a9560fe42c5f5e747d0d1f9df88ca347d6aa1894d36906a6f5f0
Multi3=5bcd353ba5c6d65a8f5d31705c642f820c346e943f69894705144ba68994273d
```

- 文件名不带文件夹，只能包含字母、数字、`-`、`_`、`.` 和空格，最长 64 字节，以 `.wasm` 结尾。探测结果的 `bots` 列出 Bots 文件夹中的文件及其摘要。
- 对局加载时，游戏从自己的 Bots 文件夹读取每个文件并核对摘要。文件缺失、摘要不符，或模块不能作为机器人，都会让启动失败，并说明是哪个座位、哪个文件。`spawn_result.json` 会把它报告为启动失败。
- 机器人座位保留它在 `[HouseHandicaps]` 中的难度，以及国家、颜色、起点和队伍。不论什么难度，它的所属方都按玩家的经济规则玩：冷酷的机器人座位也没有额外的开局资金、采矿收益和出售退款（[RFC 0001 第 6j 节](rfcs/0001-wasm-extension-modules.md#6j-机器人座位)）。
- 联网启动时，每名玩家的 `spawn.ini` 都写同样的机器人和摘要，每名玩家的 Bots 文件夹里都要有这些文件，游戏不会下载机器人。安排了不同机器人的游戏，或不支持机器人座位的构建，不会一起开始：开局时会比较双方的世界状态，机器人座位也包括在内。
- 带 `[Relay] Room` 时，由房间自己的启动安排机器人，就像它安排所有座位一样：按房间的 `bot_seats` 进行。`spawn.ini` 可以不写 `[HouseBots]`；如果写了，就必须按电脑玩家的顺序写房间的那些机器人，否则启动会被拒绝，并说明哪里不同。VERA 自己的房间页面目前还不提供机器人座位。
- 对局中停止的机器人（陷阱或用完运算预算）会把它的阵营交给游戏自带的 AI，由它打到对局结束。所有玩家都会看到座位、文件和原因，`ext_module` 日志里也有同一行。按对局结果给机器人打分的无界面运行要读这一行：停止之后，机器人的阵营由游戏 AI 在打。

## 随机地图

随机地图房间不携带地图文件。它携带随机地图的共享代码（`VR1-…`，即“生成地图”对话框的[共享代码](random-map-extras.md#tools)）以及主机据此生成的文件的 SHA-256。每名玩家都用代码生成文件、核对摘要，然后把该文件当作普通地图播放，并以该摘要作为 `ExpectedMapDigest`。

```sh
vera20k --generate-map (--code <VR1-…> | --sed <file>) --output <map-file> [--mod <folder> | --no-mod]
```

无论哪种情况，输入都是共享代码，或是一个 `.SED` 文件，其 `[RandomMap]` 段包含选项：

| 键 | 值 |
| --- | --- |
| `Width`, `Height` | 相同的值：0 到 3 表示小到非常大，4 到 7 表示 160、250、350 和 500 个单元格 |
| `NumPlayers` | 2 至 120；超过 30 人的地图仅能离线游玩 |
| `Seed` | 0 至 65535；必填 |
| `MapType` | 0 群岛、1 大陆、2 团队大陆、3 内陆、4 山地 |
| `Theater` | 0 温带、1 雪地、2 都市、3 沙漠 |
| `VeraFair` | `yes` 表示公平起始 |
| `Ruggedness`, `WaterAmount`, `Tiberium`, `TiberiumLayout`, `Vegetation`, `Resources`, `Time`, `Accessibility`, `RegionSize` | 可选，与对话框的滑块一致 |
| `VeraUrban`, `UrbanPresence` | `yes` 与 0–100，对应“建筑物”滑块（城市存在感） |
| `VeraTechBuildings`, `VeraDerelicts`, `VeraDamage`, `VeraCivilians`, `VeraAnimals`, `VeraWild` | 可选，0–100，与“中立”页滑块一致 |
| `VeraOreVariant`, `VeraTownVariant`, `VeraTownStyle`, `VeraCountryside`, `VeraLandmark`, `VeraFences`, `VeraRoads`, `VeraRuins`, `VeraBaseRoom`, `VeraSeaAccess`, `VeraFairTech`, `VeraCentreGems`, `VeraMood` | 可选，与[额外项](random-map-extras.md)的选择一致；省略或为 0 即关闭或原始 |

超出范围的数字会像对话框那样被限制。0 至 3 之外的气候，以及无法安置所有玩家的地图会被拒绝。对话框提供的全部选项与额外项都按相同含义接受；生成不会读取 Ares 的“城市区域”复选框，因为选项来自共享代码而非 Ares。生成使用与探测相同的默认模式及其规则。如果该模式不允许随机地图，生成会报告模式 ID 并拒绝请求。

它把地图写入 `--output`，只有新文件完整后才替换该文件：一张名为 `Random Map <seed>` 的多人地图，带预览和起始标头。随后打印

```json
{"code":"VR1-…","sha256":"<64 hex digits>","byte_length":123456,"seed":4242,"players":2}
```

`code` 是此构建写出的选项代码，`sha256` 是文件摘要的小写十六进制，`seed` 是选项中的种子（Fair Starts 可能用更晚的种子构建地图），`players` 是地图包含的起始点数量，即选项中的玩家数。

该文件只取决于选项、此构建的生成器和游戏文件，因此相同输入在 Windows、macOS、Linux 和浏览器中会生成相同的字节。mod 的文件会改变它：房间会传 `--no-mod`。VERA.INI 的 Ares 设置和选项开关不会被读取。另一个 VERA 版本可能用同一代码生成另一张地图，摘要核对随后会报告这一点。

在浏览器中，`generate_map(input)` 接收代码或 `.SED` 文本，返回 `{ report, bytes }` 的 Promise：`report` 是上面的 JSON 行，`bytes` 是文件。它会读取通过 `import_file` 导入的原版文件，绝不读取 mod，并以说明问题的 `Error` 拒绝。可在启动前或两次启动之间调用，与 `probe` 一样。在线程包上，一旦主机等待 `initThreadPool`，它就在池工作线程上运行，页面线程继续；否则它在页面线程上运行，并一直占用该线程直到地图生成完毕。

## 在线房间 <a id="online-rooms"></a>

启动器可以把玩家安排进 VERA20k 在线大厅的房间（[大厅协议](lobby-protocol.md)），与在游戏内加入的玩家同房。启动器持有房间的会话，比赛开始时像任何中继比赛一样，在 `[Relay]`（`ServiceUrl`、`Token`）中把它交给游戏。两个可选键让游戏像游戏内玩家的游戏那样玩这个房间：

```ini
[Relay]
Room=room.json   ; the room's options, in spawn.ini's folder
Cursor=4096      ; where the launcher stopped reading the session's events
```

`Room` 指定 spawn.ini 所在文件夹中的一个文件（只有文件名，不含文件夹，最大 256 KiB），其中是大厅最近一次发来的房间 `official_ruleset` 与 `options`：

```json
{"official_ruleset": {"version": "…", "source_sha256": "…", "byte_length": 0, "files": […]},
 "options": {"launch": {…}}}
```

其他字段会被忽略。其中的启动设置按游戏内玩家的方式读取，因此此构建无法游玩的房间会被拒绝。战役房间（自制战役或合作模式）同样会被拒绝，因为 `spawn.ini` 无法要求它的战役。有了该文件，游戏会：

- 以房间的模式设置玩房间的 `GameMode`，并拒绝指定其他模式的 `spawn.ini`；
- 像游戏内玩家的游戏那样完整地玩房间的选项，代替 `spawn.ini` 选项键给出的值（这些键仍须有效），因为每位玩家的世界都会哈希这些选项。其中包括房间的[房主规则](Networking.md#room-rules)、禁用项、No Harvester Auto-Attack 和 Teams 设置，`spawn.ini` 没有这些键，它们代替玩家自己的规则。房间的游戏速度必须与中继时钟一致；
- 按房间的方式安排所有人的座位，代替 `spawn.ini` 中的玩家、电脑玩家、观战者和队伍：使用房主给他们的行和起始位置，每位玩家的开局检查都绑定这些行；观战者使用观战者自己的颜色，每个游戏都按颜色排列各个 House。房间放在某个人类起始位置上的电脑玩家会占用该起始位置，那个人类则在另一个起始位置开局；在设置了 Teams 的房间里，则在电脑玩家旁边开局，与游戏内玩家的游戏相同。`spawn.ini` 中的人类（包括观战者）必须按 `SourceIndex` 顺序（即大厅 `game_started` 的顺序）与房间的一致，且只有 `SourceIndex` 决定本地玩家的位置；`spawn.ini` 自己的座位仍须有效。房主留下随机国家或随机颜色的房间会被拒绝，并指明是哪个座位：房主会在开局前确定它们；
- 按房间的方式命名地图（`selected_map_file`），因为每位玩家的世界都会哈希这个名字；随机地图房间除外（见下）；
- 加载大厅固定的[官方规则集](../en/lobby-protocol.md#official-online-rulesets)：游戏文件夹中的文件与之相符时从那里加载，否则从配置档案的 `OfficialRules/` 文件夹加载，游戏内大厅与探测都把下载保存在那里。游戏本身不下载任何内容：缺少这些文件时，它会拒绝启动并说明原因；
- 然后用它实际玩的规则核对 `ExpectedRulesDigest`。

没有 `Room` 时，启动器的中继比赛与以前一样，让每位玩家玩自己的规则。替换崩溃游戏的进程（`ResumeCursor`）以及该房间比赛的[观战者](#watching)需要同一个 `Room`，因为它们的世界也要玩房间的规则。

`Cursor` 是启动器在该会话中读到的最后一个大厅事件。游戏从它之后继续读取，因此既不会重放启动器的事件，也不会请求大厅已不再保留的事件。省略时为 0，与以前相同；它不能与 `ResumeCursor` 同时出现，返回的游戏改从后者之后读取。

如果另一名玩家在本游戏载入对局期间结束了它，游戏会在对话框中告知其玩家。玩家按“确定”后（最迟 15 秒后），游戏发送 `finish`，并以结果 `disconnected` 退出。已载入完毕、正在等待其他人的游戏则在对局自身的对话框中告知，并等待玩家按“确定”。

游戏的大厅命令在它随机抽取的前缀下携带 `request_id`，因此永远不会与同一会话中启动器或其他游戏的命令重复（大厅对重复的 ID 只作应答而不执行，或予以拒绝）。如果大厅丢失了会话的事件历史，游戏会停止使用该会话，并把它留给启动器，而不会注销它。带有 `Room` 时，它的 `finish` 携带实际进行过的对局的 [`network_quality`](lobby-protocol.md) 报告，与 `spawn_result.json` 中的相同。没有 `Room` 时（供启动器自己的游戏服务使用），`finish` 改为说明是否所有对手都已离开（`opponents_left`）；若服务拒绝该字段，游戏会不带它再次发送同一 `finish`。

探测房间可得知游戏将向它报告什么：

```sh
vera20k --probe [--map <map-file>] --room <room-file> [--service-url <lobby>]
```

报告随后增加

```json
"room": {"rules_digest": "<64 hex digits>", "official_rules_version": "…", "official_rules_digest": "<64 hex digits>"}
```

`rules_digest` 是在房间官方规则集和房主规则下的规则摘要。把它写作 `ExpectedRulesDigest`，并像游戏内大厅一样，在房间的 `ready`、`map_status` 和 `start` 中与 `official_rules_version`、`official_rules_digest` 一起发送：只有这些值与大厅的固定版本相符、且每位玩家的 `rules_digest` 一致时，大厅才会开始比赛。房间的选项或固定版本改变时，请重新探测。如果游戏文件夹和 `OfficialRules/` 中都没有固定的文件，`--service-url` 指定从哪个大厅获取（`https://` 源，或本机的 `http://`）；探测会校验它们，并为游戏保存在 `OfficialRules/` 中；无法保存时探测会失败。没有该选项时，探测会失败并说明原因。浏览器的 `probe` 不接受房间。

在随机地图房间中，游戏内玩家哈希的是房间的随机地图选择，而启动器的游戏以生成文件自己的名字来玩它。两者摘要不同，因此大厅不会开始混合两者的随机地图房间；所有玩家都使用启动器的随机地图房间可以正常游玩。

## 观看 <a id="watching"></a>

启动器可以启动一个游戏，从第一帧开始观看一场实时比赛，而不参与其中。它的 `spawn.ini` 就是 `SourceIndex` 最低的人类（源 0）所获得的那份，`[Settings]`、`[OtherK]`、AI 行、`[IsSpectator]` 和队伍都相同，`PlayerCount` 计入每个人，包括观战者。只有 `[Relay]` 不同：

```ini
[Relay]
Address=203.0.113.5:5000
MatchId=<the match's UUID>
PlayerId=<the watcher's UUID>
Ticket=<a version 3 watch ticket, base64url>
PacketKey=<base64url>
PayloadKey=<the match's payload key>
OrderingCertificate=<the match's certificate>
ServiceUrl=https://match.example.com
Token=<the watcher's watch token>
GatewayUrl=wss://gateway.example.com   ; optional
AdmissionTimeout=60                     ; optional
```

仅凭票据就能让游戏成为观战者（中继 README 的“Watchers”）：玩家票据启动的是玩家，与以前逐字节相同。`ResumePings`、`ResumeCursor` 和 `Federation` 会随观战票据被拒绝：观战者只加入一个中继，不是任何返回者。票据和证书必须属于 `MatchId`，证书上必须列出所有 `PlayerCount` 名人类。

人类对 AI 的比赛只有在中继为其排序时才可观看：其证书必须是标记为单独排序的 `VO2C`（`OrderingCertificate::ordered_alone`，标志位 1，见[观看](Networking.md#watching)）。没有该标记时，玩家的游戏在本地运行命令，中继永远不会开始比赛，观战者的启动会在准入等待结束后失败。有该标记时，玩家像在任何中继比赛中一样通过中继打比赛，而其连接不持有其他来源的观战者会像往常一样占据源 0 的座位。

观战者的世界站在源 0 的座位上，因为世界需要一个当前阵营，但观战者不属于任何玩家：它从观战者侧边栏开始，那里列出每名玩家并能看到整张地图，按 Tab 可切换到每名玩家的视图再返回，与[在线大厅的观战者](Networking.md#watching)相同。它不控制任何东西：命令会被丢弃，也不向比赛发送任何内容（`SequencedSession` 的 watch）。在观战者侧边栏上，它听不到任何阵营的裁决。比赛开始并完成日志记录后，中继才会放它进入；在此之前，它的握手无人应答，游戏会重试最多 240 秒（或更长的 `AdmissionTimeout`），然后启动失败。随后它以高速从第一帧读取比赛，直到追上，再与玩家一起继续。

`Token` 只用于续期观战票据。与玩家票据一样，它最多存在 300 秒：中继放行观战者之后为每次授予后 150 秒，在有人到来之前每 10 秒一次，游戏会用它请求 `GET {ServiceUrl}/v1/events?after=<cursor>`，该请求以 `watch_renewed` 事件响应，内容为 `{"match_id": "…", "relay": {"address", "ticket", "packet_key", "payload_key", "ordering_certificate"}}`。观战者不会向比赛服务发送任何其他内容：没有命令、报告、`finish`、`leave` 或 `logout`，并忽略其他任何事件。拒绝（401、403、比赛结束后的 409 `unknown_match`，以及 408 和 429 之外的任何 4xx）会永久停止轮询；网络故障、408、429 或 5xx 会重试。

比赛分出结果、每名玩家都离开，或观战者关闭比赛（Esc）时，游戏会自行结束，不显示得分页面。其 `spawn_result.json` 为 `"watch": true`，`result` 始终是 `quit`，且没有 `source_index`。日志把这次启动记为 `Relay spawn: … watch=true`；比赛出现在屏幕上后显示 `External launch: match on screen at frame N`，之后每 900 帧显示 `External launch: frame N`，观战者在追赶期间会快速越过这些帧。

`tools/spawn/run.sh relay` 配合 `WATCHERS=N`，会在 p0 的比赛出现在屏幕上后，在其玩家旁边启动 N 个这样的观战者（[tools/spawn/README.md](../../tools/spawn/README.md)）。
