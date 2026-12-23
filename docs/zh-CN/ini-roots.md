---
layout: default
title: "INI 根与归档名"
lang: zh-CN
---

# INI 根与归档名

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

mod 可以在 `mod.ini` 中指定自己的规则、美术、AI 与目录文件。游戏经现有的松散文件与 MIX 加载器读取这些名称。归档名是另一回事：改 INI 名称不会改变挂载哪些归档。没有内置的命名 mod 配置档，也不会根据文件夹名去猜。

<a id="a-mods-files"></a>
## mod 的文件

把 `mod.ini` 直接放进 mod 文件夹，然后[选择该 mod](modding.md#pick-a-mod)。例如：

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

每一节都是可选的。没有加载声明的 mod 可以使用下文的常规文件。写了 `[Files]` 时，省略的条目用下面的原版名称，与宿主机的自定义名称无关。随后规则、美术与 AI 必须全部解析为非空、可读的文件，加载才会继续。

| `[Files]` 键 | 默认 | 读取方 |
| --- | --- | --- |
| `Rules` | `rulesmd.ini` | 按序的场景规则加载 |
| `Art` | `artmd.ini` | 固定的美术定义 |
| `AI` | `aimd.ini` | AI 定义，由地图扩展 |
| `Sound` | `soundmd.ini` | 不分层的声音定义 |
| `Eva` | `evamd.ini` | 不分层的 EVA 定义 |
| `TheaterSuffix` | `md` | 地形控制 INI，如 `snowmd.ini` |
| `Theme` | `thememd.ini` | 主题目录 |
| `Battle` | `BATTLEMD.INI` | 战役目录 |
| `Mission` | `MISSIONMD.INI` | 任务元数据 |
| `MapSelect` | `MAPSELMD.INI` | 战役地图选择阶段 |
| `Modes` | `MPModesMD.ini` | 遭遇战与联机模式名单 |
| `MapCatalog` | `missionsmd.pkt` | 初始多人地图目录 |

这些都是纯文件名：不带目录路径或通配符。`MapCatalog` 要求 `.pkt` 名，其他文件条目要求 `.ini`。`TheaterSuffix` 只接受字母与数字，它替换的是地形控制 INI 名称里的 `MD`，不是地形的 MIX 名。若所选地形 INI 不存在，现有加载器会改试原版名称。

目录格式不变。`Modes` 读取原生 MPModes 的节与行；`MapCatalog` 读取 PKT 的 `[MultiMaps]` 与逐地图节。指定启动器里无关的设置文件不会转换其格式。松散遭遇战会在初始目录之后继续检查松散的 PKT 目录、YRO 归档与多人地图。

可选目录保留现有的缺文件行为。声音与 EVA 可以产生空目录；缺失的战役或任务文件不会变回原版战役数据。换一个根不会增加对未实现玩法键的支持。

## 经典《红色警戒 2》文件夹 mod

若已选中的 mod 既没有加载声明，也没有外部客户端目录，VERA 会在 mod 自身中查找 `rules.ini`、`art.ini`、`ai.ini` 或 `mpmodes.ini`，包括标准编号的 `expandNN.mix` 归档。只有当包内没有对应的《尤里的复仇》根或编号 YR 扩展归档时，才会选择 RA2 家族。显式的自定义 INI 配置档优先。

在该家族中，`rules.ini`、`art.ini` 与 `ai.ini` 走正常的 mod 与安装查找。`mpmodes.ini` 指定实际使用的模式 INI，遭遇战则用 `missions.pkt` 与 `multi.mix` 作为经典地图目录。选择**无 mod** 会回到已配置的安装默认值。

## 归档名

`[Archives]` 改动的是现有启动槽位里的名称：

| 键 | 默认 | 选择的文件 |
| --- | --- | --- |
| `ExpansionPrefix` | `expandmd` | 前缀加 `99.mix` 直到 `00.mix` |
| `MapPrefix` | `mapsmd` | 编号地图媒体，或 CD 模式下该前缀的 `*.mix` 文件 |
| `Multiplayer` | `multimd.mix` | 多人归档 |
| `Theme` | `thememd.mix` | 扩展主题归档 |
| `MoviePrefix` | `movmd` | 编号影片媒体，或 CD 模式下该前缀的 `*.mix` 文件 |

前缀接受 ASCII 字母、数字、`_` 与 `-`。两个文件名用同样的字符加 `.mix`，且不能是 Windows 设备名。路径、空名称与通配符一律拒绝。

挂载顺序与回退规则不变。扩展仍按数字降序挂载；原生语言、主控、缓存、本地、音频、conquer 与建造图标槽位保留各自名称。Ares 保留自己的归档顺序规则。编号地图与影片媒体保留其基础 `mapsNN.mix`、`moviesNN.mix` 回退，VERA 仍在所选扩展主题归档之后补上 `theme.mix`。不新增全目录的归档扫描。

`[Extensions]` 在启动读取任何游戏 INI 之前声明扩展需求（`Ares=yes`、`Kratos=yes` 或 `Phobos=yes`）。玩家对该扩展的设置为“自动”时，本次启动会启用该扩展。设为“关”会拒绝该 mod，并说明如何启用。已保存的玩家设置不变。见 [Ares](ares.md#the-ares-setting)、[Kratos](kratos.md) 与 [Phobos](phobos.md#the-phobos-switch)。声明不会加载 DLL，也不会补上缺失文件。其他标记为必需的扩展会被拒绝，而不是悄悄忽略。

进程资产所有者会冻结所选文件与归档名。恢复时沿用同一份选择，不会重读已改动的清单，也不会根据新出现的文件去猜。改动 mod 定义后请重启。

## 宿主机配置

没有 mod 的 `[Files]` 声明时，`VERA.INI` 可以选择 INI 根：

```ini
[INI]
Profile=custom
Rules=example-rules.ini
Art=example-art.ini
AI=example-ai.ini
Sound=example-sound.ini
EVA=example-eva.ini
TheaterSuffix=example
Theme=example-theme.ini
Battle=example-battle.ini
Mission=example-mission.ini
MapSel=example-mapselect.ini
Modes=example-modes.ini
MapCatalog=example-maps.pkt
```

`yr` 是默认配置档，使用原版三元组。`custom` 要求三个名称（规则/美术/AI）全部给出。`auto` 校验原版三元组，不会去发现 mod。可选条目沿用与 `[Files]` 相同的默认值与校验。宿主机的 `[INI]` 设置不选择归档名。

## 检查

用同一个定义配合 asset 工具：

```text
asset ini-roots --ra2-dir <game directory> --mod-dir <mod directory>
asset ini-get TEST Voxel --domain art --reader bool --default false --ra2-dir <game directory> --mod-dir <mod directory>
```

`--mod-dir` 会读取该文件夹的 `mod.ini`，覆盖其文件并应用其扩展要求。它不使用桌面端已选中的 mod。不带它时，INI 命令使用宿主机的 `[INI]` 设置，除非用 `--ini-profile yr|auto|custom` 整体替换。命令行自定义配置档必须同时提供 `--rules-ini`、`--art-ini` 与 `--ai-ini`。

`ini-roots --all-mixes` 仍是明确的、仅限工具的更大范围搜索，不是游戏的挂载策略。源名称与哈希描述被消费的输入，不构成与整个 mod 的兼容性。

## 来源与范围

baixiong443 从 ra2-mono 的 `Ra2.Shared/GameConfig.cs`、`Ra2.IO/GameIniLoader.cs` 与 `Ra2.IO/IniMerger.cs` 改编了根选择。VERA 每个家族保留一个根。作者按 VERA 的 GPLv3 贡献了这项改编。[原始贡献](https://github.com/YuriPlanet/vera20k/commit/abe98da40b836f73de99902bc109f1aa43ce14af)

游戏按 [Ares 方式](ares.md)读取，或在 `phobos` 构建中时，[包含与继承](ini-directives.md)在所选源边界上运行。资源选择本身不需要扩展构建特性。原生归档与层顺序仍由现有加载器负责。
