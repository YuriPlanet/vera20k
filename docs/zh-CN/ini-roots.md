---
layout: default
title: "INI 根目录和存档名称"
lang: zh-CN
---

# INI 根目录和存档名称 <a id="ini-roots-and-archive-names"></a>

[English](../ini-roots.md) · **简体中文** · [Deutsch](../de/ini-roots.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


模组可以在`mod.ini`中命名其规则、艺术、AI和目录。游戏通过现有的松散文件和 MIX 加载器读取这些名称。存档名称是独立的：更改 INI 名称不会更改装载的存档。没有内置的命名 mod 配置文件或基于文件夹名称的猜测。

## mod的文件 <a id="a-mods-files"></a>

将`mod.ini`直接放入mod的文件夹中，然后将[select the mod](modding.md#pick-a-mod)。例如：

```ini
[Mod]
Name=Example Mod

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

每个部分都是可选的。没有加载声明的 mod 可以使用其常规文件，如下所述。对于`[Files]`，省略的条目使用下面的股票名称，与主机的自定义名称无关。然后，在继续加载之前，规则、艺术和人工智能必须全部解析为非空、可读文件。

| `[Files]`键|默认 |阅读者 |
| --- | --- | --- |
| `Rules` | `rulesmd.ini` | 有序场景规则加载 |
| `Art` | `artmd.ini` | 固定艺术定义 |
| `AI` | `aimd.ini` | AI 定义，由地图扩展 |
| `Sound` | `soundmd.ini` | 无层次的声音定义 |
| `Eva` | `evamd.ini` | 无层EVA定义 |
| `TheaterSuffix` | `md` | 剧院控制 INI，例如 `snowmd.ini` |
| `Theme` | `thememd.ini` | 主题目录 |
| `Battle` | `BATTLEMD.INI` | 活动目录 |
| `Mission` | `MISSIONMD.INI` | 任务元数据 |
| `MapSelect` | `MAPSELMD.INI` | 战役地图选择阶段 |
| `Modes` | `MPModesMD.ini` | 遭遇战和网络模式名册 |
| `MapCatalog` | `missionsmd.pkt` | 最初的多人游戏地图目录 |

这些是普通的基本名称：没有目录路径或通配符。 `MapCatalog` 需要 `.pkt` 名称；其他文件条目需要`.ini`。 `TheaterSuffix` 仅接受字母和数字。它取代了剧院控制 INI 名称中的 `MD`，而不是剧院的 MIX 名称。如果所选的剧院 INI 不存在，则现有加载程序将尝试库存名称。

目录格式保持不变。 `Modes` 读取本机 MPModes 部分和行； `MapCatalog` 读取 PKT 的 `[MultiMaps]` 和每个地图部分。命名启动器的不相关设置文件不会转换其格式。松散的小冲突会在初始目录之后检查松散的 PKT 目录、YRO 档案和多人游戏地图。

可选目录保留其现有的丢失文件行为。声音和EVA可以产生空目录；缺少的战役或任务文件不会成为库存战役数据。选择不同的根不会添加对未实现的游戏键的支持。

## 经典红色警戒2文件夹模组 <a id="classic-red-alert-2-folder-mods"></a>

对于未加载声明或 CnCNet 客户端目录的选定 mod，VERA 在 mod 本身中查找 `rules.ini`、`art.ini`、`ai.ini` 或 `mpmodes.ini`，包括标准编号的 `expandNN.mix` 存档。仅当软件包没有相应的《尤里的复仇》根源或编号的 YR 扩展档案时，它才会选择 RA2 系列。显式自定义 INI 配置文件优先。

在该系列中，`rules.ini`、`art.ini` 和`ai.ini` 通过正常的 mod 和安装查找进行解析。 `mpmodes.ini` 命名实际模式 INI，Skirmish 使用 `missions.pkt` 和 `multi.mix` 作为经典地图目录。选择**无 mod** 将返回到配置的安装默认值。

## 档案名称 <a id="archive-names"></a>

`[Archives]` 更改现有启动槽中的名称：

|关键|默认 |已选择的文件|
| --- | --- | --- |
| `ExpansionPrefix` | `expandmd` | 前缀加上 `99.mix` 直至 `00.mix` |
| `MapPrefix` | `mapsmd` | 编号地图媒体，或 CD 模式下前缀的 `*.mix` 文件 |
| `Multiplayer` | `multimd.mix` | 多人游戏存档 |
| `Theme` | `thememd.mix` | 扩展主题存档 |
| `MoviePrefix` | `movmd` | 编号的电影媒体，或 CD 模式下前缀的 `*.mix` 文件 |

前缀接受 ASCII 字母、数字、`_` 和 `-`。这两个文件名使用相同的字符，后跟 `.mix`，并且无法命名 Windows 设备。路径、空名称和通配符将被拒绝。

挂载顺序和后备规则不会改变。扩展仍然按数字降序排列；母语、主控、缓存、本地、音频、征服和客串插槽保留其名称。Ares保留了自己的存档顺序规则。编号地图和电影媒体保留其基础 `mapsNN.mix` 和 `moviesNN.mix` 后备，并且 VERA 仍然在选定的扩展主题存档后添加 `theme.mix`。不添加目录范围的存档扫描。

`[Extensions] Ares=yes` 在启动读取任何游戏 INI 之前声明一个要求。当玩家的 Ares 设置为“自动”时，本次发布将使用 Ares 读取。 Off 拒绝该 mod 并解释如何启用它。已保存的播放器设置未更改。请参阅[Ares](ares.md#the-ares-setting)。声明不会加载 DLL 或提供缺失的文件。 Ares 目前是受支持的声明。任何其他标记为必需的扩展都会被拒绝，而不是被默默地忽略。

流程资产所有者冻结所选文件和归档名称。恢复使用相同的选择，而不是重新读取更改的清单或从新的可用文件中猜测。更改 mod 的定义后重新启动。

## 主机配置 <a id="host-configuration"></a>

如果没有 mod 的 `[Files]` 声明，`config.toml` 可以选择 INI 根：

```toml
[ini]
profile = "custom"
rules = "example-rules.ini"
art = "example-art.ini"
ai = "example-ai.ini"
sound = "example-sound.ini"
eva = "example-eva.ini"
theater_suffix = "example"
theme = "example-theme.ini"
battle = "example-battle.ini"
mission = "example-mission.ini"
mapsel = "example-mapselect.ini"
modes = "example-modes.ini"
map_catalog = "example-maps.pkt"
```

`yr` 是默认配置文件并使用库存三元组。 `custom` 需要所有三个规则/艺术/AI 名称。 `auto` 验证库存三元组；它没有发现mod。可选条目使用与 `[Files]` 相同的默认值和验证。主机`[ini]` 设置不选择存档名称。

## 检查 <a id="inspection"></a>

使用与 asset 工具相同的定义：

```text
asset ini-roots --ra2-dir <game directory> --mod-dir <mod directory>
asset ini-get TEST Voxel --domain art --reader bool --default false --ra2-dir <game directory> --mod-dir <mod directory>
```

`--mod-dir` 读取该文件夹的`mod.ini`，覆盖其文件并应用其扩展要求。它不使用桌面的选定模式。如果没有它，INI 命令将使用主机的`[ini]` 设置，除非`--ini-profile yr|auto|custom` 将它们作为一个单元替换。 CLI 自定义配置文件必须同时提供`--rules-ini`、`--art-ini` 和`--ai-ini`。

`ini-roots --all-mixes` 仍然是一个明确的工具，仅更广泛的搜索，而不是游戏的安装策略。源名称和哈希描述了消耗的输入；它们不与整个模组建立兼容性。

## 来源和范围 <a id="source-and-scope"></a>

baixiong443 改编了 ra2-mono 文件 `Ra2.Shared/GameConfig.cs`、`Ra2.IO/GameIniLoader.cs` 和 `Ra2.IO/IniMerger.cs` 的根选择。 VERA 每个家庭保留一根根。作者在 VERA 的 GPLv3 下贡献了改编。 [Original contribution](https://github.com/YuriPlanet/vera20k/commit/abe98da40b836f73de99902bc109f1aa43ce14af)

当游戏读取[Ares way](ares.md)时或在`phobos`构建中，[Include and inheritance](ini-directives.md)在选定的源边界运行。资源选择本身不需要扩展构建功能。本机存档和图层排序仍然由现有加载器拥有。
