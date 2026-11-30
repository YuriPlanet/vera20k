---
layout: default
title: "改装 VERA20k"
lang: zh-CN
---

# 改装 VERA20k <a id="modding-vera20k"></a>

[English](../modding.md) · **简体中文** · [Deutsch](../de/modding.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


VERA20k 是一个新的游戏引擎，可以读取与《红色警戒 2：尤里的复仇》相同的文件。它不是 `gamemd.exe` 上的补丁。 Mods提供数据文件； VERA20k 实现了读取它们的行为。 Mod 的兼容性取决于 VERA20k 支持的密钥、资产和扩展功能。

## 与原版有何不同 <a id="how-it-differs-from-the-original"></a>

| |原创游戏| VERA20k |
| --- | --- | --- |
| 节目 | `gamemd.exe`，适用于 Windows | 适用于 Windows、macOS 和 Linux 的新引擎 |
| 游戏文件 | MIX、INI、SHP、VXL、CSF 和地图 | 相同的文件，以相同的顺序搜索 |
| DLL mods 和 exe 补丁 | 游戏内奔跑 | 无法运行 |
| 地图尺寸 | 宽加高最大为 512 | 高达 1024 |
| 玩家 | 8 | 离线遭遇战中最多可容纳 120 个玩家位置，局域网或在线比赛中最多可容纳 30 个玩家位置，且地图上有足够的起始位置 |
| 球员颜色 | 8 | 30，mod 可以[list its own](skirmish-colors.md) |
| 在线玩 | 与原版游戏 | 仅限其他 VERA20k 玩家 |

武器和守卫的范围可以覆盖整个地图。 VERA20k 限制单个规则条目可以一次创建的对象数量。 `Cluster`、`ShrapnelCount`（数量级）和碎片数量限制为 256，`SpawnsNumber` 限制为 128。游戏将 `CrateMinimum` 和 `CrateMaximum` 限制为 512，`[AI] AIBaseSpacing` 限制为 −16 到 16 个单元。

## 你能做什么和不能做什么 <a id="what-you-can-and-cant-do"></a>

**你可以：**

- 更改成本、生命值、伤害、速度和其他统计数据。
- 添加新单位、建筑物和武器。
- 替换图片、模型、声音和音乐。
- 更改人工智能、游戏模式和游戏文本。
- 制作包含多达 120 个起始位置的更大地图。离线遭遇战可以使用全部 120 个。局域网和在线比赛最多可以使用 30 个。
- 如果每个人都有相同的文件，请在线玩您的模组。

**仅部分：**

- 菜单。你可以替换他们的照片，但你不能移动东西。
- 比赛画面。您可以替换其图片，并使用 [interface layout](interface-layout.md) 将侧边栏放在任何边缘，将命令栏放在顶部或将其保留，移动侧边栏的部分，保留部分，更改其大小及其构建图片列，放置消息、计时器、横幅和工具提示，以及添加按钮、文本和更多构建图片网格。玩家可以在比赛中拖动零件并保持自己的布局。您还无法添加其他类型的零件。
- Ares和Phobos。只有部分按键可以使用。 mod 可以在加载文件之前声明它需要 `mod.ini` 中的 Ares。所选模组的 `ares.mix` 还可以使用默认设置启用Ares阅读。Phobos需要您自己建造。请参阅[More detail](#more-detail)。
- 转化率大。选择它们的数据并不表示支持它们的所有扩展功能。

**你不能：**

- 加载 DLL、注射器或修补过的`gamemd.exe`。
- 使用脚本或插件添加新行为。 VERA20k 两者都没有，所以这意味着更改其代码。
- 无需原版游戏即可玩。

## 事情去哪儿了 <a id="where-things-go"></a>

VERA20k 使用两个文件夹：它自己的文件夹和游戏文件夹。你的模组放在第一个，游戏文件夹永远不会改变。

### VERA20k 文件夹 <a id="the-vera20k-folder"></a>

|系统|它在哪里|
| --- | --- |
| 窗户 | 您安装 VERA20k 的文件夹，位于 `vera20k.exe` 旁边。 **开始菜单中的 **VERA20K Mods** 打开其 `Mods` 文件夹。 |
| macOS | `~/Library/Application Support/VERA20k/` |
| Linux | `~/.local/share/VERA20k/` |

|您可以在这里放置什么 |它有什么作用 |
| --- | --- |
| `Mods` 内的 mod 文件夹 | 保存 mod 的文件。请参阅[The Mods folder](#the-mods-folder)。 |
| `.yrm`、`.map` 或 `.mpr` 文件的 `Maps` 文件夹 | 将您的地图添加到小冲突中。拥有自己的客户端目录的 Mod 使用该目录。如果该文件夹不存在，请创建该文件夹。您在线下载的地图也可以转到此处。 |
| `vera20k.<language>.ini` | 添加语言，或更改游戏文本。请参阅[translating](../src/i18n/README.md)。 |

`config.toml`也在这里。它说明了游戏文件夹的位置以及要玩的模组； Mods 菜单会为您编写 Mod。游戏会自行编写其他所有内容，例如`VERA.INI`（您的选项和热键）、`saves`、`replays` 和`logs`。

艺术、声音和文件（如`rulesmd.ini`）直接在此文件夹中不执行任何操作。它们位于 mod 的文件夹中。不要与任何人共享此文件夹，因为它保存着您的在线登录信息。

### 模组文件夹 <a id="the-mods-folder"></a>

`Mods` 为每个模组保存一个文件夹。游戏第一次启动时会显示`Mods`，其中包含`README.txt`。

在桌面游戏中，打开**选项→模组→添加模组**以导入下载。选择一个模组的所有 ZIP 或提取的文件夹，包括任何补丁。在 macOS 上，按住 Command 的同时单击可选择多个项目。使用 **添加更多** 选择另一个部件，或将部件拖放到支持它的桌面上的窗口上。 Linux 选择器使用 Zenity 或 KDialog。对于提取的 mod，请选择包含 mod 游戏文件的文件夹。

预览按文件名顺序开始，忽略字母大小写和 ZIP 扩展名。选择一行并使用 **上移** 或 **下移** 来遵循 mod 的安装顺序。后面的部分替换相同路径中的文件。

**安装并运行** 在 `Mods` 中创建一个可供使用的文件夹，然后重新启动进入该文件夹。 **仅安装**将该模组添加到列表中以供稍后使用。两者都保留原始下载。

您也可以手动安装模组。

1. 在`Mods` 中创建一个文件夹并为其指定您的模组名称，例如`Mods/MyMod`。或者按 Mods 菜单中的 **New Mod**，这将与其中的原始游戏文件合二为一：请参阅[Start a new mod](#start-a-new-mod)。
2. 将mod的文件放入其中。保留原始文件名，或在[`mod.ini`](#modini)中声明其他名称。
3. [Pick the mod](#pick-a-mod)。

然后游戏会读取模组的文件，就像您将它们复制到游戏文件夹顶部一样。复制到游戏文件夹中的模组在其自己的文件夹中的工作方式相同。

经典的《红色警戒 2》模组可以保留其原始文件名。当所选模组提供 RA2 规则、艺术、AI 或多人游戏模式文件时，VERA 使用 RA2 文件系列进行小冲突。模组只能取代该系列的一部分。例如，提供自己的`rules.ini` 和`mpmodes.ini` 的游戏可以使用已安装游戏的`ai.ini`。请参阅[how VERA chooses the files](ini-roots.md)。

选择**无模组**时，游戏文件夹中已有的`ares.mix`将被忽略，除非[Ares setting](ares.md#the-ares-setting)处于打开状态；设置为 Off，则不使用 `ares.mix`。选定的模组可以使用该副本或提供自己的副本，后者优先。可选的 `langrule.ini` 规则覆盖也会通过 **No mod** 跳过，无论是松散的还是在存档内。选定的模组会保留安装或模组中的该层及其正常的摘要检查。这不会跳过用于翻译文本的`.csf` 文件。其他更改的规则和地形文件仍然需要玩家之间进行匹配。

mod 是一个外部数据包。 VERA20k 读取其文件，但从不运行其可执行文件、DLL 或启动程序。清单选择资源和支持的扩展；它不会安装新的引擎代码。

模组自己的条款仍然适用。有些作者不允许他们的模组出现在其他引擎中：在此处使用模组之前请先检查模组的条款。 VERA20k 不支持此类模组。

| mod 文件夹中可以放入哪些内容 |它有什么作用 |
| --- | --- |
| 与游戏文件同名的文件，例如 `rulesmd.ini` 或 `.shp` | 替换游戏的副本。它必须直接位于 mod 的文件夹中，而不是位于子文件夹中。 |
| 名为`expandmd50.mix` 的档案 | 替换游戏中文件的副本，`langmd.mix` 和 `language.mix` 中的文件除外，原始游戏首先读取这些文件。Ares游戏也会在这两个游戏之前读取扩展档案。数字可以是 00 到 99，数字越大越好。 `[Archives]`可以选择另一个扩展前缀。与游戏文件夹中的存档同名的存档将取代该存档。 |
| `ares.mix` | 将 Ares 设置为“自动”时，安装此文件的选定 mod 将成为 [Ares](ares.md) 游戏。它安装在扩展档案之后、游戏本身之前。它的 `ares.csf` 和 `ares_<language>.csf` 添加文本，`stringtable00.csf` 到 `stringtable99.csf` 在 mod 中也是如此，后面的文件会替换标签之前的文本。游戏需要标签的文本`NOSTR:text`（例如`UIName=NOSTR:Heavy Tank`）会按书写方式显示。 mod 还可以声明 Ares 需求，而无需发送此存档。 |
| 名称以`ecache` 或`elocal` 开头的档案，例如`ecachemd01.mix` | 将文件添加到其中，就像原始游戏一样。所有`ecache` 存档都在所有`elocal` 存档之前加载，每个组按名称排列。它们在`expandmd`存档和游戏的主存档、缓存存档和本地存档之后加载，这些存档保留它们共享的文件名，并且在游戏的艺术、客串和剧院存档之前加载，它们会替换它们的副本。 |
| 地图 | 在使用 mod 时将它们添加到地图列表中。 |
| 只有游戏无法读取的 INI 文件，例如另一位作者制作的 AI | 将它们添加到每场冲突和在线比赛的地图中。请参阅[Add to every map](#add-to-every-map)。 |
| `veraui.ini` | 布置比赛屏幕：侧边栏和命令栏位于哪个边缘，侧边栏的部件位于何处，它有哪些以及它有多大。请参阅[interface layout](interface-layout.md)。 |
| `mod.ini` | 提供显示信息、资源文件名和扩展要求。选修的。 |
| `mod-files.txt` | 列出模组的文件，以便玩家可以检查其副本。游戏会为您编写：请参阅[Check a mod's files](#check-a-mods-files)。选修的。 |

#### 模组分布在各个部分 <a id="mods-distributed-in-parts"></a>

在桌面游戏中，将一个模组的下载内容放入一个 `Mods` 文件夹条目中。每个部分可以是 ZIP 存档或包含该存档中的文件的文件夹。例如，对于 ZIP，请使用 `Mods/My Mod/01 Base.zip` 和 `Mods/My Mod/02 Patch.zip`。如果已提取，请使用`Mods/My Mod/01 Base/` 和`Mods/My Mod/02 Patch/`。

VERA 按名称对部件进行排序，忽略字母大小写和`.zip` 扩展名。后面的部分将替换匹配路径中的文件。如果已按安装顺序排序，请保留提供的名称，或在部件前添加 `01`、`02` 等前缀。像往常一样在 **Mods** 菜单中选择包含的 mod。 VERA 为发布组装其文件并保留下载的位置。

#### mod.ini <a id="modini"></a>

```ini
[Mod]
Name=My Mod
Version=1.2
Author=Your name
About=A heavier Rhino tank and a new snow tank.
Terms=Free to share. Ask before you reuse the art.
Needs=0.2.11
```

该文件及其部分是可选的。保存为UTF-8，最多64 KiB。节和键名称忽略大小写。 `;` 开始注释，因此请勿在文本中使用注释。显示值保留前 300 个字符；相反，资源名称会被验证。

- `Name` 和 `Version` 是游戏对 mod 的称呼。如果没有它们，它将使用文件夹的名称。
- 当选择 mod 时，`Author`、`About` 和 `Terms` 将显示在 Mod 菜单中：谁制作了它、一两行内容是什么，以及其他人可能对您的作品做什么。
- `Needs` 是可以玩该模组的最古老的 VERA20k 版本。一款较旧的游戏是这样说的，并且无需 mod 即可玩，其 Mod 菜单会显示 mod 所需的内容。除非 mod 使用更新版本添加的内容，否则请将其保留。

要使用其他资源名称，请添加加载声明。这些虚构的名称显示了格式； mod 必须提供指定的文件：

```ini
[Files]
Rules=example-rules.ini
Art=example-art.ini
AI=example-ai.ini
Modes=example-modes.ini
MapCatalog=example-maps.pkt

[Archives]
ExpansionPrefix=expand_example
MapPrefix=maps_example
Multiplayer=example-multiplayer.mix
Theme=example-music.mix
MoviePrefix=movies_example

[Extensions]
Ares=yes
```

- `[Files]` 命名 INI 根目录和目录。它的存在始于股票违约；省略的键保留这些默认值，而不是继承自定义主机文件名。如果没有该部分，模组将继承主机的 `[ini]` 设置。
- `[Archives]` 替换现有启动槽中的名称，保留其顺序和后备规则。省略的键保留股票名称。它不扫描其他档案。
- `[Extensions] Kratos=yes` 让这次发布玩奎托斯，就好像 mod 发货了一样。当玩家的奎托斯关闭后，VERA20k 拒绝该模组并说明如何重新开启奎托斯。
- `[Extensions] Ares=yes` 需要 Ares 从启动时读取。当玩家的 Ares 设置为“自动”时，它可以在不更改保存的设置的情况下启用本次发布的读取。当关闭时，VERA20k 会拒绝该模组并告诉玩家如何启用它。 `Ares=no`，默认，声明没有要求；它不会迫使Ares离开。

[complete filename table](ini-roots.md#a-mods-files) 包括声音、EVA、剧场、主题和活动文件。名称是普通的基本名称，而不是路径或通配符。模式和地图目录仍然使用本机 MPModes 和 PKT 格式。这些声明既不运行 DLL，也不实现不支持的扩展键。未知的键将被忽略；无效的识别负载值拒绝 mod。更改后重新启动。

#### 选择一个模组 <a id="pick-a-mod"></a>

开始游戏，打开**选项**并按**模组**。该列表将原始游戏显示为 **No mod**，然后是 `Mods` 中的每个文件夹。选择一个并按 **使用此 Mod**。游戏会随着模组重新启动，然后主菜单会显示模组的名称。要返回原始游戏，请以同样的方式选择**无模组**。 **打开 Mods 文件夹** 打开`Mods`。

模组可以用 `ra2ts_l.bik` 或 `ra2ts_s.bik` 来标记主菜单及其其他电影页面。将影片直接放入 mod 文件夹或其加载的 MIX 存档之一中。游戏首先尝试当前窗口大小的插槽，如果 mod 附带一个大小，则可以使用其他大小。影片需要适合菜单的图片区域，因此其宽度和高度必须在两倍以内。寻找菜单图稿时，会跳过简短、宽泛的启动器消息。

在启动画面、设置 shell、加载屏幕、比赛控件和得分屏幕中，先尝试兼容的 mod 图稿。形状替换可以使用其匹配的调色板。提供一个松散的文件或将其放入加载的 mod MIX 存档中。内置样式提供了 mod 没有可用艺术的后备。

小冲突将您保存的选择保留在所选游戏支持的地方。当前规则不提供的已保存派系将以**随机**的形式返回。

文件夹名称只是菜单保存的选择。它的加载规则来自`mod.ini`或mod已经发布的文件。

提取的 CnCNet 客户端文件夹可以直接进入`Mods`。将包含`Resources/ClientDefinitions.ini`和游戏存档的文件夹放在那里，然后按照上面的方法选择它。 VERA 使用其`MPMapsPath` 目录。文件使用其他名称的客户端在 `mod.ini` 中声明它们；维拉猜不透他们。包含 Ares DLL 及其注入列表的文件夹使用 VERA 自己的 Ares 阅读器。 VERA 还使用客户端主题的`splashScreen.png` 和冲突大厅背景（如果存在）。它从 `SkirmishLobby.ini` 读取配置的 `BackgroundTexture` 或查找 `gamelobbybg.png`，并在图稿上绘制其设置控件。

此导入将使用支持的地图和模式打开离线冲突。它应用其普通模式 INI 并使用 VERA 的游戏选项。仅限客户端的强制设置、随机地图、特定于客户端的战役以及通过导入目录进行的多人游戏均在此路径之外。 `mod.ini` 中的显式加载部分优先于客户端文件夹的文件。

菜单将您的选择保留在`config.toml`中，作为`[paths]`下的`mod`行，并在程序旁边创建该文件（如果还没有）。你可以自己写一行：

```toml
[paths]
ra2_dir = "C:/Games/Red Alert 2"
mod = "MyMod"
```

程序名称后面的开关会选择一个模式作为启动，无论 `config.toml` 说什么。将其放在快捷方式上，一键启动 mod：

|开关|它有什么作用 |
| --- | --- |
| `--mod MyMod` | 可以使用 `Mods/MyMod` 中的模组。 |
| `--no-mod` | 玩原版游戏。 |

#### 开始一个新的模组 <a id="start-a-new-mod"></a>

按模组菜单中的**新模组**。游戏在`Mods`中创建一个名为`New Mod`的文件夹（`New Mod 2`，如果使用该名称则继续）并将这些文件从原始游戏复制到其中：`rulesmd.ini`，`artmd.ini`，`aimd.ini`，`soundmd.ini`，`evamd.ini`和`thememd.ini`。它还写了一个`mod.ini`和一个`veraui.ini`，每一行都被注释掉，准备好让你填写：模组的名称和制造商，以及它的[match screen layout](interface-layout.md)，并提供一个尝试的例子。这些副本是游戏在没有模组的情况下玩的内容，因此在您更改它们之前，新模组会像原始游戏一样玩。

1. 在出现的框中按 **打开文件夹**，或 **打开 Mods 文件夹**。
2. 如果您愿意，可以重命名该文件夹，然后更改文件。
3. [Pick the mod](#pick-a-mod)。

要重新开始，请删除该文件夹并再次按 **New Mod**。新模组永远不会写入已经存在的文件夹，并且您的原始游戏也不会改变。

#### 检查 mod 的文件 <a id="check-a-mods-files"></a>

在 Mods 菜单中选择一个 Mod，然后按 **检查文件**。游戏会读取模组文件夹中的每个文件，并告诉您有多少个文件及其**代码**，例如`4F2A-91C3`。对于按部分分发的模组，这会检查组装的文件。具有相同代码的两个副本保存相同的比较数据文件：代码省略了[playing with others](#playing-with-others) 省略的内容，例如翻译的`.csf`，尽管列表和计数命名了每个文件。还要保持它们的 `mod.ini` 加载声明同步；显示元数据可能有所不同。

mod 可以携带其文件列表`mod-files.txt`。其中，检查文件还会显示您的副本是否是其制造商列出的模组。如果不是，它会显示有多少文件已更改、丢失或不在列表中。 VERA20k 文件夹中的日志文件`logs/ra2.log` 为每个文件命名。再次获取模组来修复您的副本。

如果您制作了模组，请在共享之前按该框中的“创建文件列表”，并在更改模组后按“更新文件列表”。该列表对于每个文件都有一行：文件所保存内容的 SHA-256、文件大小（以字节为单位）及其路径。 `mod.ini`、`veraui.ini` 和列表本身不在其中。不要手动编辑它。

在线玩游戏永远不会信任该列表：游戏仍然会比较文件本身，如 [Playing with others](#playing-with-others) 所说。

#### 如果模组没有启动 <a id="if-a-mod-doesnt-start"></a>

- 如果该文件夹不存在，或者 mod 需要更新的 VERA20k，游戏将在没有 mod 的情况下启动，并在主菜单中说明原因。要停止显示该消息，请打开“选项”，按“模组”，选择“**无模组**”，然后按“**使用此模组**”。
- 如果清单的加载声明无效，请修复指定条目并重新启动。如果设置为“关闭”时该模组需要Ares，请在“游戏选项”中选择“自动”或“打开”，重新启动并再次选择该模组。拒绝后，保留了Ares的偏好。
- 如果游戏无法使用模组启动，则下次启动时将不使用模组，因此您始终会返回菜单。再次启动游戏以再次尝试该模组。

### 游戏文件夹 <a id="the-game-folder"></a>

这是您的《红色警戒 2：尤里的复仇》文件夹，其中包含 `.mix` 文件。 VERA20k 只能读取它。 `config.toml` 中的 `ra2_dir` 行表示它在哪里。在那里使用正斜杠，即使在 Windows 上也是如此。使用反斜杠游戏无法读取文件：

```toml
ra2_dir = "C:/Games/Red Alert 2"
```

您无需在此文件夹中放置任何内容。你放在那里的文件，就像你在原始游戏中一样，可以与每个模组一起使用，也可以不与任何模组一起使用。

## 基础知识 <a id="the-basics"></a>

### 找到要改变的地方 <a id="find-what-to-change"></a>

Mod 会更改游戏 INI 文件中的设置，因此请先阅读它们。您想要的大部分内容都在`rulesmd.ini`（单位、建筑物和武器）和`artmd.ini`（它们的外观）中。 [New Mod](#start-a-new-mod) 将这些和另外四个复制到 mod 文件夹中。

它们打包在游戏的`.mix` 文件中：`rulesmd.ini` 通常位于`expandmd01.mix` 中，`artmd.ini` 位于`localmd.mix` 中，`ra2md.mix` 内。对于其他文件：

- **在 Windows 上，** XCC Mixer 可以打开这些文件并将文件复制出来。
- **在 macOS 或 Linux 上，** [build VERA20k](../README.md#build-and-run)，然后在其源文件夹中运行 `cargo run --release --bin extract-ini -- "<game folder>"`。这些文件位于新的 `ini` 文件夹中。

将您想要更改的内容复制到您的 mod 文件夹中。

[ModEnc](https://modenc.renegadeprojects.com/) 解释了按键的作用。个股选择为`rulesmd.ini` 和`artmd.ini`；其他根名称需要在 `mod.ini` 中声明。

### 更改单位 <a id="change-a-unit"></a>

使用[New Mod](#start-a-new-mod)制作一个模组，打开其`rulesmd.ini`并找到该单位的部分，例如GI的`[E1]`。更改您想要的键并保留其余键不变。这使得 GI 更便宜、更坚固：

```ini
[E1]
Cost=100
Strength=200
```

然后[pick the mod](#pick-a-mod)。与原版游戏一样，地图自己的规则胜过模组的规则。

### 替换艺术、声音、人工智能或主要规则 <a id="replace-art-sounds-the-ai-or-the-main-rules"></a>

将您的版本以相同的名称放入模组文件夹中，例如`rulesmd.ini` 或`aimd.ini`。要添加新的单位、建筑物或武器，请像原来一样将它们添加到`rulesmd.ini`和`artmd.ini`，并将它们的艺术作品放在同一文件夹中。使用其他根名称的 mod 在 `[Files]` 中声明它们。

### 添加到每个地图 <a id="add-to-every-map"></a>

有些文件是为了添加到地图中而制作的，例如人工智能的团队和触发器。将此类文件（如其制造商提供的那样）放入`Mods` 中自己的文件夹中，例如`Mods/Stronger AI/Stronger AI.ini` 和[pick that folder](#pick-a-mod)。然后，游戏将该文件添加到每场冲突和在线比赛的地图中。战役任务、合作任务以及随机地图都不需要它。

仅当该文件夹不包含游戏读取的其他内容时，此功能才有效。除了游戏不使用的名称的 INI 文件之外，它还可以保存注释和图片（例如 `.txt`、`.md`、`.pdf` 和 `.png` 文件，或 `LICENSE`）、子文件夹、`mod.ini`、`veraui.ini` 和 `mod-files.txt`。以`md.ini` 结尾的名称，例如`rulesmd.ini` 或任务的`all04dmd.ini`，都属于游戏，`[Files]` 选择的文件也是如此。包含此类文件或任何其他文件（例如存档）的文件夹是一个普通的 mod，不会向地图添加任何内容。游戏日志显示了它添加了哪些文件。

- 如果地图和文件设置相同的键，则文件的值获胜，因为启动器会合并此类文件。文件中的其他所有内容（部分和键）均已添加。
- 对于多个这样的文件，它们会按照名称的顺序添加，因此后面的文件的值优先。
- 诸如 `[TeamTypes]` 之类的列表将文件的条目置于其自己的键下。映射已使用的键下的条目将替换映射的条目，因此为添加而创建的文件为每个条目提供了自己的键。
- 只有 Ares 读取的密钥仅在 [Ares](ares.md) 游戏中有效。
- 游戏启动时会读取一次文件：更改文件后重新启动。在线比赛中的每个人都需要相同的文件，就像任何 mod 一样。
- 如果无法读取文件，游戏会在比赛开始时为其命名。修复文件，或选择另一个模组。

### 添加地图 <a id="add-a-map"></a>

将`.yrm`、`.map` 或`.mpr` 文件放入VERA20k 的`Maps` 文件夹中，然后重新启动游戏即可在Skirmish 中找到它。小冲突还可以直接在游戏文件夹或所选模组的文件夹中找到松散的多人游戏 `.mpr` 和 `.yrm` 文件。将需要特定模组的地图放入该模组的文件夹中。与原始地图一样，地图可以更改该比赛的任何规则。

新地图导出和下载使用`.map`。如果您已有相同的副本，VERA20k 会以其现有名称重复使用它，包括`.yrm` 和`.mpr` 文件。

VERA20k 还支持这些地图设置：

- **更大的地图：**在`[Map]`下，`Size=`中的宽度和高度加起来可以达到1024。
- **更多玩家：**在`[Basic]`下，添加`MaxPlayers=`，编号从9到30。地图需要每个玩家有一个起始航点，编号从0开始。
- **易碎的冰。** 将`VeraIce=yes` 设置在雪地地图上的`[Map]` 下方，然后用捆绑的冰砖绘制十字路口。玩家只需要你的地图文件。请参阅[ice tile numbers, editor setup and Ice Lake](ts-ice.md#use-the-bundled-ice-in-a-map)。

如果您编写地图编辑器或工具，[map format](map-format.md) 包含详细信息。

### 如果改变不起作用 <a id="if-a-change-doesnt-work"></a>

- 重新启动游戏并开始新的比赛。加载的保存会保留保存时所用的规则。
- 检查游戏是否使用您的模组。主菜单显示其名称，并且在其开头`logs/ra2.log` 附近有一行以`Mod in use:` 开头。
- 检查你的拼写。错误的名称会被忽略，不会出现错误，并且大写字母也有效：`Cost=` 有效，`cost=` 无效。
- `;` 开始评论。 `#` 没有。
- 查看 VERA20k 文件夹中的`logs/ra2.log`。

## 和别人一起玩 <a id="playing-with-others"></a>

仅当每个人都具有相同的 VERA20k 版本和构建、相同的地图以及相同的选定规则、艺术和 AI 时，比赛才会开始。 **地形变形**、**超级武器限制**和**建筑生产队列**不需要匹配：房间播放其主机的房间，启动器开始的比赛无需队列即可播放。使用 mod 时，每个人还需要相同的剧院 INI（例如 `snowmd.ini`）和地形图块，以及 mod 文件夹中的相同文件：每个文件都通过其名称和内容进行比较，`mod.ini`、`veraui.ini` 和 `mod-files.txt` 除外，以及仅显示、播放或告诉您某些内容的文件：文本 (`.csf`)、字体(`.fnt`)、电影 (`.bik`、`.vqa`)、仅屏幕绘制的图片 (`.pcx`、`.png`、`.jpg`、`.jpeg`、`.bmp`、`.gif`、`.ico`、`mouse.sha`) 和文档（`.txt`、`.md`、`.pdf`、`.rtf`、`.htm`、`.html`、`.url`、`.log`）。因此，翻译了文本的模组可以与原版一起玩。声音、音乐、调色板和每个`.mix` 档案仍在进行比较。文件夹本身的名称并不重要，带有非纯英文字母的文件名仅根据文件所包含的内容进行计数。地形图块决定了地面的高度以及单位可以去的地方，因此模组与原始游戏的进行比较。如果没有 mod，您放入游戏文件夹本身的地形文件（例如 `clear01.sno`、`isosnomd.mix` 或 `expandmd06.mix` 中的图块包）将被排除在仅使用原始游戏图块的地图上的在线比赛之外：每个玩家的游戏都会读取那里的原始地形。使用其他图块的地图需要每个人都有相同的地形文件，比赛开始时也是如此。那里的其他图片和声音没有比较。没有您的地图的玩家在加入您的在线房间时会被询问是否下载。当比赛因文件不同而无法开始时，每个玩家的游戏都会说明与原始游戏相比有何变化（其 mod，或松散的 `rulesmd.ini` 等文件），或者播放原始游戏，因此差异在于另一个玩家的游戏中。

快速匹配将您与相同 VERA20k 版本的任何人配对，因此它可以玩原始游戏，没有任何人的地形变形、超级武器限制或构建生产队列。使用模组时，它会告诉您首先在模组菜单中选择**无模组**。它还命名游戏文件夹中更改原始规则的任何文件，例如松散的`rulesmd.ini`或`expandmd99.mix`留在那里的旧mod。那里的地形文件并不重要：它的匹配读取原始地形。

## 分享你的模组 <a id="sharing-your-mod"></a>

- 向人们提供您的 mod 文件夹，其中仅包含您创建或更改的文件。他们将其放入自己的 `Mods` 文件夹中，然后在 Mods 菜单中选择它。
- 在`mod.ini` 的`Terms=` 中说明其他人可能会如何处理您的工作。 Mods 菜单显示了它。
- 首先创建一个文件列表 ([Check a mod's files](#check-a-mods-files))，以便人们可以检查其副本是否完整。
- 每个人都需要自己的游戏副本。不要将 VERA20k 与游戏文件一起共享。
- 如果您共享更改后的 VERA20k 程序，您也必须共享其源代码并为其指定您自己的名称。请参阅[legal notice](../LEGAL.md)。

## 更多细节 <a id="more-detail"></a>

- [INI roots and archive names](ini-roots.md)：选择您自己的资源文件名。
- [Interface layout](interface-layout.md)：用`veraui.ini`布置比赛屏幕。
- [Ares](ares.md)、[Phobos](phobos.md)、[NPatch](npatch.md)、[VeraX](verax.md) 和 [Kratos](kratos.md)：每个扩展涵盖的内容以及如何打开它或用它构建 VERA20k。官方下载的内容包含游戏数据打开的所有《Ares》，而不包含其他内容。奎托斯的第一部分是：每场比赛的切换和俯卧射击偏移。

## 有事吗？ <a id="something-wrong"></a>

战役尚未结束，所以请在小冲突中测试你的模组。如果仅更改数据文件的 mod 在此处的外观或播放方式与原始版本不同，则这是一个错误。请通过[Discord](https://discord.gg/kmjRUn5m5F) 或[open an issue](https://github.com/YuriPlanet/vera20k/issues) 告诉我们。
