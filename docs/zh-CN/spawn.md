---
layout: default
title: "外部发布"
lang: zh-CN
---

# 外部发布 <a id="external-launches"></a>

[English](../spawn.md) · **简体中文** · [Deutsch](../de/spawn.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


游戏外的启动器以 `-SPAWN` 和 `spawn.ini` 开始比赛。在此之前，无头命令会回答该启动所需的内容：版本说明这是哪个版本，探针说明该安装的启动要检查什么，而 random-map 命令会创建随机地图房间的文件。探针和随机映射命令在 `config.toml` 命名为游戏文件夹的文件夹中运行；该版本不需要。每个都不打开窗口，在 stdout 上打印一行 JSON 并退出 0；失败时，它会以非零值退出，原因在 stderr 上。浏览器包将它们导出为函数 ([Wasm guide](wasm.md))。

## 版本 <a id="version"></a>

```sh
vera20k --version
vera20k --probe --version
```

两者都打印探针的`version`和`build_identity`（如下），没有其他任何内容，没有游戏文件夹、零售文件或规则：

```json
{"version":"0.3.9:<network build>","build_identity":{"package_version":"0.3.9","network_build":"<sha-256>","phobos":true,"npatch":true,"verax":true,"target":"macos","commit":"00f524cc8…"}}
```

`package_version` 是`Cargo.toml` 的，它在发布后立即引发，因此开发版本会命名它所导致的发布。 `commit` 是构建时在`VERA20K_COMMIT` 中命名的构建器提交（发布工作流程执行），或`null`。 `commit` 和 `target` 都不能决定谁一起玩； `version` 确实如此。

此命令之前的构建将 `--version` 视为未知的启动参数并启动游戏，同时它拒绝 `--probe --version` 并出现使用错误。可能满足此类构建的启动器会询问 `--probe --version` 并将失败视为“此构建无法说明”。在浏览器中，`version()` 返回相同的 JSON 文本；它不需要导入文件，并且没有它的包缺少导出。

## 探测 <a id="probe"></a>

```sh
vera20k --probe [--ra2-dir <dir>] [--map <map-file>] [--mod <folder> | --no-mod] [--ares Auto|On|Off]
```

它报告多人游戏 `version` (`[Settings] ExpectedVersion`) 及其部分（`build_identity`，[Version](#version) 打印它）、默认模式的 `rules_digest` (`ExpectedRulesDigest`) 以及 `game_modes` 中每个加载模式的摘要、给定的 `map` (`file`、`byte_length`、`source_sha256` ) `ExpectedMapDigest`、`effective_digest`)及其`max_start_waypoints`、`Side=`值(`countries`)、`Color=`值(`colors`)、`campaigns`单人游戏启动可能会启动，以及`"generate_map": true`（当构建具有下面的随机映射命令时）。没有它的构建缺少该字段，并且会为 `--generate-map` 启动游戏，因此请先检查它。 `max_offline_houses` 是最多容纳 1 人且没有 `[Relay]` 区域座位的发射，120 个，就像离线小冲突一样：`AIPlayers` 最多 119 个，AI 排 `Multi2` 到 `Multi120`，开始 (`[SpawnLocations]`) 和 `[HouseTeams]` 数字 0 到 119。其他发射座位最多 30 个房子，开始和团队 0 到29. 每次发射时缺乏现场座位的构建 30。 `"shared_starts": true` 表示构建读取[shared starts](#shared-starts)；没有它的构建缺乏领域并且拒绝共享开始。游戏文件夹来自`config.toml`除非`--ra2-dir`命名一个，mod来自`config.toml`除非`--mod`或`--no-mod`选择，Ares设置来自VERA.INI除非`--ares`命名一个`spawn.ini`的`[Settings] Ares=`将，[RA2 Mode](ra2-mode.md)来自VERA.INI或`-ra2`作为游戏接受它； `--generate-map` 以同样的方式采用 RA2 模式。在浏览器中，`probe(map_name)` 返回相同的 JSON 文本。

模式目录是所选模组的`[Files] Modes`，默认为`MPModesMD.ini`。当探测器的类支持小冲突时，探测器的默认值为加载模式 1，否则首先加载小冲突模式。对于选择另一个`GameMode` 的启动，请使用来自`game_modes` 的该行摘要。自定义 ID 也会被报告；如果目录没有模式 1，启动器必须在 `spawn.ini` 中显式命名其选择的 id。

### 规则部分 <a id="rules-parts"></a>

`rules_parts`，`rules_digest` 旁边和每个 `game_modes` 行中，是部分摘要，因此启动器可以说出两个玩家的摘要有什么不同。缺少该字段的构建仅报告摘要。这些部分永远不会决定一场比赛：当它们的 `rules_digest` 一致时，游戏就会一起进行。

```json
{"v":1,"digest":"<16 hex>",
 "files":[{"id":"rules","name":"rulesmd.ini","digest":"<16 hex>","source":"retail","changed":false},
          {"id":"art","name":"artmd.ini","digest":"<16 hex>","source":"loose","changed":true,
           "sections":["General","NUKE"],"sections_more":0}],
 "settings":{"terrain_deformation":false,"superweapon_limit":0,"ares":"auto","ares_mix":false,
             "ini_roots_stock":true,"mod":null},
 "mod_check":null}
```

- `digest`：对象的 SHA-256 的前 16 个十六进制数字为不带 `digest` 的紧凑 JSON，键按所示顺序排列。相同的部分在每个平台上都会给出相同的摘要。
- `files`：`rules_digest` 的每个组件一个部分，按其顺序：`rules`（没有选项开关的规则根，由 `settings` 命名）、`langrule`（仅在读取时）、`art`、`ai`、`mode`（模式的 INI；没有 INI 的模式没有）、`theater:<ini name>` 表示每个剧院的 INI INI、`tiles`（剧院平铺游戏文件夹更改），以及 mod `mod_files`（其文件夹）和`map_additions`（如果有的话）。如果没有模组，剧院部分是零售安装的副本（`source``retail`，未更改），`tiles`是`absent`：原始游戏将其文件夹的地形文件留给每场比赛（[Networking](Networking.md)），因此它们不属于任何部分。 `name` 是文件名，而不是路径； `digest` 部分摘要的前 16 个十六进制数字，或 `absent`； `source` `retail`（原始存档）、`loose`（游戏文件夹中的文件）、`mix:<archive>`（另一个存档的小写名称，例如`expandmd99.mix`）、`mod`或`unknown`； `changed`是否与零售版不同。 `sections` 中更改的 INI 名称与零售副本不同的部分（添加、删除或更改）进行排序，最多 20 个，并将其余部分计入 `sections_more` 中。 `ai`部分和`rules_digest`命名游戏文件夹的AI INI。没有计算机的网络比赛会读取零售副本 ([Networking](Networking.md))，因此两个仅在 `ai` 方面不同的游戏将一起进行这样的比赛，尽管它们的摘要不同：比较 `rules_digest` 的启动器将它们像以前一样分开。
- `settings`：选项切换游戏玩法（`terrain_deformation`、`superweapon_limit` 和`building_production_queue`，它们在关闭时被忽略，并且仅在单人游戏中打开：网络启动将其关闭，正如探测器报告的那样），Ares 设置作为摘要计数（`on` 或`off`，其中设置决定打开哪个游戏； `auto` 用于自动和打开游戏自动打开的设置，例如在没有 mod 的情况下关闭），`ares.mix` 是否已安装，`kratos: true` 当启动规则启用 Kratos 时（关闭时省略），`resources` 下列出的 INI 根和剧院后缀是否都是 YR（`ini_roots_stock`），`ra2: true` 当 [RA2 Mode](ra2-mode.md) 为打开（关闭时省略），以及 mod（`title` 和 `version`，来自其 `mod.ini`，否则其文件夹名称；`version` 为空，没有）。当 mod 需要 Ares 或游戏以 YR 以外的其他名称读取这些 INI 根或档案之一时，`resources` 将它们命名为摘要比较它们，小写：`requires_ares`、`roots`（规则、艺术、AI、模式和地图目录）和 `archives`（扩展和地图前缀、多人游戏和主题档案、电影前缀）；否则它就会被排除在外。声音、EVA、主题、战役、任务和地图选择的根源都不在其中：摘要不会比较它们的名字。
- `mod_check`：带有带有`mod-files.txt`的mod，其文件来自该列表（`changed`，`missing`，`extra`，每个最多20个路径）；否则为空。它可以命名 `mod_files` 部分遗漏的文件：仅显示、播放或讲述某些内容的文件，例如 `.csf` ([Networking](Networking.md))。

对象最多为 8192 字节：首先切割较长的列表，然后将自由文本（文件名、来源、mod 的标题和版本、`resources` 名称）切割为 64 个字符，最后从末尾开始切割文件； `digest` 始终是发送的对象的对象。

`ExpectedRulesDigest` 与之前不同的 `-SPAWN` 启动会像以前一样失败，原因是它的 `spawn_result.json`（在浏览器中为 `spawn:finished:` 报告）添加了 `"failure": "rules_mismatch"` 和该游戏的 `rules_parts` 作为启动模式。网络匹配在开始时记录其`Rules parts:`。当启动器的匹配在开始时被拒绝时，游戏的框会显示此游戏与原始游戏相比有何变化，并且启动器会显示详细信息。

## 共享启动 <a id="shared-starts"></a>

在玩家可以共享开始的模式（战斗、自由混战、ManBattle、围攻、邪恶；非合作）中，两个或更多玩家可以编写相同的明确`[SpawnLocations] MultiN`开始。然后他们一起控制一个学院，就像在 VERA 自己的房间中选择相同开始的玩家一样 ([Networking](Networking.md))。起始时`SourceIndex` 最低的人类领先：众议院扮演领导者的`Side`、`Color` 和团队，而其他玩家的则被忽略。无论何时计算房屋，房屋都计算一次：地图的开始、最多八个房屋的不同颜色、多人游戏启动所需的两名游戏参与者以及模式允许的团队。每个玩家都有自己的`SourceIndex`、接力补助金和`ResumePings` 条目，因此`PlayerCount` 和 30 名参与者的限制仍然算作每个人。人工智能永远不会与人类或另一个人工智能共享起点；观众仍然没有；在合作中，像以前一样拒绝重复启动。首先检查探头的`shared_starts`。

## 随机地图 <a id="random-maps"></a>

随机地图房间没有地图文件。它携带随机地图的共享代码（`VR1-…`，“生成地图”对话框的[Share Code](random-map-extras.md#tools)）以及主机根据其创建的文件的 SHA-256。每个玩家都根据代码创建文件，检查摘要，然后将文件作为普通地图播放，摘要为`ExpectedMapDigest`。

```sh
vera20k --generate-map (--code <VR1-…> | --sed <file>) --output <map-file> [--mod <folder> | --no-mod]
```

无论哪种情况，输入都是共享代码，或者是 `.SED` 文件，其 `[RandomMap]` 部分包含选项：

|关键|价值观 |
| --- | --- |
| `Width`, `Height` | 相同的值：0 到 3 表示小到非常大，4 到 7 表示 160、250、350 和 500 个单元 |
| `NumPlayers` | 2至120；可供离线玩超过 30 次的地图 |
| `Seed` | 0 至 65535；必填 |
| `MapType` | 0 群岛、1 大陆、2 团队大陆、3 内陆、4 山区 |
| `Theater` | 0 温带, 1 雪 |
| `VeraFair` | `yes` 公平开始 |
| `Ruggedness`, `WaterAmount`, `Tiberium`, `TiberiumLayout`, `Vegetation`, `Resources`, `Time`, `Accessibility`, `RegionSize` | 可选，作为对话框的滑块 |

当对话框限制超出范围的数字时，它们也会被限制。另一个剧院，Urban Presence (`VeraUrban`) 和[Extras](random-map-extras.md) 目前被拒绝，一张无法放置所有玩家的地图也是如此。生成使用与探测相同的默认模式及其规则。如果该模式不允许随机映射，则生成报告模式 ID 并拒绝请求。

它将地图写入`--output`，仅在新文件完成后替换该文件：名为`Random Map <seed>` 的多人游戏地图及其预览和开始标题。然后它打印

```json
{"code":"VR1-…","sha256":"<64 hex digits>","byte_length":123456,"seed":4242,"players":2}
```

`code` 是此构建编写的选项代码，`sha256` 小写十六进制的文件摘要，`seed` 选项的种子（Fair Starts 可能从较晚的版本构建了地图），`players` 地图保存的起始位置，这是选项的玩家数量。

该文件仅取决于选项、此构建的生成器和游戏文件，因此相同的输入在 Windows、macOS、Linux 和浏览器中生成相同的字节。模组的文件会改变它：房间通过`--no-mod`。 VERA.INI 的 Ares 设置和选项开关不会被读取。另一个 VERA 版本可能会从相同的代码创建另一个映射，然后摘要检查会报告该映射。

在浏览器中，`generate_map(input)` 获取代码或 `.SED` 文本并返回`{ report, bytes }` 的承诺：`report` 是上面的 JSON 行，`bytes` 是文件。它读取使用 `import_file` 导入的零售文件，而不是 mod，并使用 `Error` 拒绝并说明问题所在。在启动之前或启动之间调用它，如 `probe`。在线程包上，一旦主机等待`initThreadPool`，它就会在池工作线程上运行，并且页面的线程继续；否则它会在页面的线程上运行，并一直保留该线程直到制作地图。

## 观看 <a id="watching"></a>

启动器可以启动游戏，从第一帧开始观看正在进行的比赛，而无需参与其中。它的`spawn.ini`是`SourceIndex`（源0）最低的人类得到的，与相同的`[Settings]`，`[OtherK]`，AI行，`[IsSpectator]`和团队，以及`PlayerCount`计算每个人，包括观众。仅`[Relay]` 不同：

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

票证本身就使游戏成为观察者（中继自述文件“观察者”）：玩家的票证启动一个玩家，像以前一样逐字节启动。 `ResumePings`、`ResumeCursor` 和 `Federation` 被拒绝观看门票：一名观看者加入一个接力赛，但无人返回。票据和证书必须是`MatchId`的，并且证书上必须列出所有`PlayerCount`人员的名字。

仅当中继命令时，才可以观看人类与人工智能的比赛：其证书必须是`VO2C`，标记为单独排序（`OrderingCertificate::ordered_alone`，标志位1，请参阅[Watching](Networking.md#watching)）。如果没有标记，玩家的游戏将在本地运行其命令，中继永远不会开始比赛，并且一旦其准入等待结束，观察者的启动就会失败。有了它，玩家可以像在任何接力赛中一样通过接力进行比赛，而其连接没有其他源的观察者将一如既往地占据源 0 的座位。

观察者的世界位于源 0 的座位上，因为世界需要一个当前的 House，但观察者不是玩家中的任何一个：它从观察者的侧边栏开始，其中列出了每个玩家并看到整个地图，Tab 将其移动到每个玩家的视图并返回，就像 [online lobby's watcher](Networking.md#watching) 所做的那样。它不控制任何东西：它的命令被删除，并且它不向比赛发送任何内容（`SequencedSession` 的手表）。在观察者的侧栏上，它没有听到众议院的裁决。一旦比赛开始并记录下来，它的接力装置就会让其进入；在此之前，它的握手无人应答，并且游戏会再次尝试长达 240 秒（或`AdmissionTimeout`，如果更长），然后启动失败。然后，它从第一帧开始快速读取比赛，直到赶上，然后继续与玩家进行比赛。

`Token` 仅用于更新手表票，它与玩家的一样，最多存在 300 秒：一旦中继让观察者进入，则每次授予后 150 秒，并且每隔 10 秒直到有人到来，游戏会用它询问 `GET {ServiceUrl}/v1/events?after=<cursor>`，该事件以 `watch_renewed` 事件 `{"match_id": "…", "relay": {"address", "ticket", "packet_key", "payload_key", "ordering_certificate"}}` 进行响应。观察者不会向匹配服务发送任何其他内容：没有命令、报告、`finish`、`leave` 或`logout`，并且它会忽略任何其他事件。拒绝（比赛结束后401、403、409`unknown_match`，除408和429之外的任何4xx）将永久停止投票；网络故障，重试408、429或5xx。

一旦比赛结果确定或每个玩家都离开比赛，或者当观察者关闭比赛（Esc）时，游戏就会自行结束，没有得分页面。它的`spawn_result.json` 表示`"watch": true`，`result` 始终`quit` 而没有`source_index`。其日志将发射命名为`Relay spawn: … watch=true`，一旦比赛出现在屏幕上，就会显示`External launch: match on screen at frame N`，然后每 900 帧显示`External launch: frame N`，观看者在追赶时会快速经过。

一旦 p0 的比赛出现在屏幕上，`tools/spawn/run.sh relay` 和 `WATCHERS=N` 就会在其玩家旁边启动 N 个这样的观察者 ([tools/spawn/README.md](../tools/spawn/README.md))。
