---
layout: default
title: "改装 VERA20k"
lang: zh-CN
---

# 改装 VERA20k

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

VERA20k 是一个新的游戏引擎，读取与《红色警戒 2：尤里的复仇》相同的文件。它不是 `gamemd.exe` 上的补丁。mod 提供数据文件，VERA20k 实现读取它们的行为。一个 mod 的兼容性取决于 VERA20k 支持哪些键、资产和扩展功能。

## 与原版有何不同

| | 原版游戏 | VERA20k |
| --- | --- | --- |
| 程序 | `gamemd.exe`，用于 Windows | 适用于 Windows、macOS 和 Linux 的新引擎 |
| 游戏文件 | MIX、INI、SHP、VXL、CSF 和地图 | 相同的文件，以相同的顺序查找 |
| DLL mod 和 exe 补丁 | 在游戏内运行 | 无法运行 |
| 地图尺寸 | 宽加高最大 512 | 最大 1024 |
| 玩家 | 8 | 离线遭遇战最多 120 个玩家位，局域网或在线比赛最多 30 个，且地图要有足够的起始位置 |
| 玩家颜色 | 8 | 30，mod 可以[列出自定义颜色](skirmish-colors.md) |
| 在线游戏 | 与原版游戏 | 只能与其他 VERA20k 玩家 |

武器和警戒范围可以覆盖整张地图。VERA20k 限制单个规则条目一次能创建的对象数量。`Cluster`、`ShrapnelCount`（按量级）和碎片数量上限为 256，`SpawnsNumber` 上限为 128。游戏把 `CrateMinimum` 和 `CrateMaximum` 限制为 512，把 `[AI] AIBaseSpacing` 限制为 −16 到 16 格。

## 能做什么、不能做什么

**可以：**

- 改动成本、生命、伤害、速度和其他数值。
- 添加新单位、建筑和武器。
- 替换图片、模型、声音和音乐。
- 改动 AI、游戏模式和游戏文本。
- 制作带最多 120 个起始位置的更大地图。离线遭遇战可用全部 120 个。局域网和在线比赛最多用 30 个。
- 只要每个人都有相同文件，就可以在线玩你的 mod。

**仅部分支持：**

- 菜单。可以替换图片，但不能移动元素。
- 比赛画面。可以替换其图片，并用[界面布局](interface-layout.md)把侧边栏放到任意边缘、把命令栏放到顶部或省掉、移动侧边栏的部件、省掉部件、改动其尺寸和建造图片列数、摆放消息、计时器、横幅和工具提示，以及添加按钮、文本和更多建造图片网格。玩家可以在对局中拖动部件并保留自己的布局。还不能添加其他种类的部件。
- Ares 和 Phobos。只有部分键可用。mod 可以在文件加载前于 `mod.ini` 中声明需要 Ares。选中的 mod 带 `ares.mix` 时，也可以在默认设置下启用 Ares 读取。Phobos 需要你自己构建。见[更多细节](#more-detail)。
- 大型改造 mod。选中它们的数据，并不等于支持其全部扩展功能。

**不能：**

- 加载 DLL、Syringe 或打过补丁的 `gamemd.exe`。
- 用脚本或插件添加新行为。VERA20k 两者都没有，所以这等于改它的代码。
- 没有原版游戏也能玩。

## 试用交易中心模组

桌面版附带可选模组 **Trade Center**（交易中心）。在 **选项 → 模组** 中选中 **Trade Center**，按 **使用此模组**。在遭遇战中选择盟军阵营，依次建造发电厂、矿石精炼厂和空指部。之后就能在建筑栏建造交易中心。只有盟军能建造交易中心。造价为 1,500，耗电 25，拥有 750 点生命值和钢制装甲。

选中交易中心即可打开 **War Bonds**（战争债券）面板。按 **Borrow** 借款，之后要还本付息。按 **Invest** 买入债券可赚取利息，但有违约风险。点 **Live offers** 可比较价格和期限。每位玩家最多同时持有五份合约。即使交易中心被卖掉或被占领，原有合约仍归签约玩家。

选择 **不使用模组** 即可恢复原版规则。首次启动时，游戏会将模组安装到 `Mods/BullionVault`，已有的同名文件夹会保留。删除模组后如需恢复，先在模组页面打开模组文件夹，再退出游戏。显示隐藏文件，只删除该文件夹中的 `.BullionVault.installed`，然后重新启动游戏。

## 东西放在哪里

VERA20k 使用两个文件夹：它自己的文件夹和游戏文件夹。mod 放在前者，游戏文件夹永远不改动。

<a id="the-vera20k-folder"></a>
### VERA20k 文件夹

| 系统 | 位置 |
| --- | --- |
| Windows | 你安装 VERA20k 的文件夹，在 `vera20k.exe` 旁边。开始菜单中的 **VERA20K Mods** 会打开它的 `Mods` 文件夹。 |
| macOS | `~/Library/Application Support/VERA20k/` |
| Linux | `~/.local/share/VERA20k/` |

| 可以放什么 | 作用 |
| --- | --- |
| `Mods` 中你的 mod 文件夹 | 存放 mod 的文件。见 [Mods 文件夹](#the-mods-folder)。 |
| 存放 `.yrm`、`.map` 或 `.mpr` 文件的 `Maps` 文件夹 | 把你的地图加入遭遇战。带自己客户端目录的 mod 使用该目录。文件夹不存在就新建。在线下载的地图也放这里。 |
| `vera20k.<language>.ini` | 添加语言，或改动游戏文本。见[翻译](../../src/i18n/README.md)。 |

这里的 `VERA.INI` 保存游戏文件夹、当前模组、选项和热键。Mods 菜单会自动保存你的选择。

美术、声音和 `rulesmd.ini` 这类文件直接放在这个文件夹里不起作用。它们要放进 mod 的文件夹。不要把这个文件夹分享给别人，因为里面存着你的在线登录信息。

### Mods 文件夹 <a id="the-mods-folder"></a>

`Mods` 为每个 mod 保存一个文件夹。游戏首次启动时会创建 `Mods`，里面有一个 `README.txt`。

在桌面版中，打开 **选项 → 模组 → 添加模组** 导入下载。选中同一个 mod 的全部 ZIP 或已解压文件夹，包括补丁。macOS 上按住 Command 点击可多选。用 **继续添加** 选择另一部分，或在支持拖放的桌面上把各部分拖到窗口里。Linux 选择器使用 Zenity 或 KDialog。对已解压的 mod，选中包含其游戏文件的文件夹。

预览按文件名顺序排列，忽略字母大小写和 ZIP 扩展名。选中一行，用 **上移** 或 **下移** 调整成 mod 的安装顺序。后面的部分会替换同一路径下的文件。

**安装并启动** 在 `Mods` 中建好一个可直接使用的文件夹，并重启进入该 mod。**仅安装** 只把 mod 加入列表，供以后使用。两者都保留下载的原始文件。

也可以手动安装 mod。

1. 在 `Mods` 中新建文件夹，用 mod 的名称命名，例如 `Mods/MyMod`。或者在 Mods 菜单按 **新建模组**，它会建一个含原版游戏文件的文件夹：见[新建 mod](#start-a-new-mod)。
2. 把 mod 的文件放进去。保留原文件名，或在 [`mod.ini`](#modini) 中声明其他名称。
3. [选中该 mod](#pick-a-mod)。

随后游戏读取 mod 的文件，如同你把它们覆盖到游戏文件夹上。原本用于复制进游戏文件夹的 mod，放在自己的文件夹里也同样工作。

经典《红色警戒 2》mod 可以保留原文件名。选中的 mod 提供 RA2 的规则、美术、AI 或多人模式文件时，VERA 在遭遇战中使用 RA2 文件系列。mod 可以只替换该系列的一部分。例如，自带 `rules.ini` 和 `mpmodes.ini` 的 mod 可以使用已安装游戏的 `ai.ini`。见 [VERA 如何选择文件](ini-roots.md)。

选中 **不使用模组** 时，游戏文件夹里已有的 `ares.mix` 会被忽略，除非 [Ares 设置](ares.md#the-ares-setting)处于开；设为关时，不使用任何 `ares.mix`。选中的 mod 可以使用该副本，或提供自己的副本，后者优先。选用 **不使用模组** 时，可选的 `langrule.ini` 规则覆盖也会跳过，无论它是散放还是在 MIX 档案内。选中的 mod 会保留这一层（来自安装或 mod 本身），以及它正常的摘要检查。这不会跳过用于翻译文本的 `.csf` 文件。其他改动过的规则和地形文件仍需在玩家之间保持一致。

mod 是外部数据包。VERA20k 读取其文件，从不运行其可执行文件、DLL 或启动器。清单选择资源和支持的扩展；它不会安装新的引擎代码。

mod 自己的条款仍然适用。有些作者不允许自己的 mod 出现在其他引擎中：在这里使用之前先查看 mod 的条款。VERA20k 不支持这类 mod。

| mod 文件夹里可以放什么 | 作用 |
| --- | --- |
| 与游戏文件同名的文件，如 `rulesmd.ini` 或 `.shp` | 替换游戏的副本。它必须直接位于 mod 文件夹中，不能放在子文件夹里。 |
| 名为 `expandmd50.mix` 的档案 | 替换其中文件在游戏里的副本，但 `langmd.mix` 和 `language.mix` 中的文件除外，原版游戏会先读它们。Ares 游戏也会先于这两个档案读取扩展档案。数字可以是 00 到 99，数字越大优先级越高。`[Archives]` 可以选择另一个扩展前缀。与游戏文件夹中某档案同名的档案会取代该档案。 |
| `ares.mix` | Ares 设置处于 Auto 时，挂载此文件的选中 mod 会成为 [Ares](ares.md) 游戏。它在扩展档案之后、游戏自带档案之前挂载。其 `ares.csf` 和 `ares_<language>.csf` 添加文本，mod 中的 `stringtable00.csf` 到 `stringtable99.csf` 也一样，后面的文件替换标签先前的文本。游戏需要标签处写成 `NOSTR:text` 的文本（如 `UIName=NOSTR:Heavy Tank`）会按原样显示。mod 也可以声明 Ares 需求而不附带该档案。 |
| 名称以 `ecache` 或 `elocal` 开头的档案，如 `ecachemd01.mix` | 把其中的文件加进来，与原版游戏相同。所有 `ecache` 档案都在所有 `elocal` 档案之前加载，各组内按名称排序。它们在 `expandmd` 档案以及游戏的主、缓存和本地档案之后加载（这些档案共用文件名时保留自己的），并在游戏的美术、建造图标和地形档案之前加载，替换它们的副本。 |
| 地图 | 使用该 mod 时加入地图列表。 |
| 只有游戏不读取的 INI 文件，如其他作者做的 AI | 加入每场遭遇战和在线比赛的地图。见[加入每张地图](#add-to-every-map)。 |
| `veraui.ini` | 布置比赛屏幕：侧边栏和命令栏位于哪条边、侧边栏的部件在哪里、它有哪些部件、尺寸多大。见[界面布局](interface-layout.md)。 |
| `mod.ini` | 提供显示信息、资源文件名和扩展需求。可选。 |
| `mod-files.txt` | 列出 mod 的文件，供玩家检查自己的副本。游戏会替你写入：见[检查 mod 的文件](#check-a-mods-files)。可选。 |

<a id="mods-distributed-in-parts"></a>
#### 分部分发布的 mod

在桌面版中，把一个 mod 的下载内容放进 `Mods` 里的同一个文件夹条目。每个部分可以是一个 ZIP，也可以是含有该 ZIP 内文件的文件夹。例如用 ZIP 时写成 `Mods/My Mod/01 Base.zip` 和 `Mods/My Mod/02 Patch.zip`。已解压时用 `Mods/My Mod/01 Base/` 和 `Mods/My Mod/02 Patch/`。

VERA 按名称排序各部分，忽略字母大小写和 `.zip` 扩展名。后面的部分会替换匹配路径下的文件。如果作者提供的名称已按安装顺序排列，就保留它们；否则给部分加上 `01`、`02` 等前缀。照常到 **模组** 菜单中选择包含它们的 mod。VERA 在启动时组装其文件，并保留下载原处。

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

该文件及其各段都是可选的。以 UTF-8 保存，最大 64 KiB。段名和键名不区分大小写。`;` 开始注释，所以正文里不要用它。显示值只保留前 300 个字符；资源名则会校验。

- `Name` 和 `Version` 是游戏称呼该 mod 的方式。缺少时使用文件夹名。
- `Author`、`About` 和 `Terms` 在选中 mod 时显示在 Mods 菜单中：作者是谁、一两句话说明它是什么，以及其他人可以怎样使用你的作品。
- `Needs` 是能玩该 mod 的最旧 VERA20k 版本。较旧的游戏会说明这一点，并在没有该 mod 的情况下运行，其 Mods 菜单会显示该 mod 需要什么。除非 mod 用到了更新版本才有的内容，否则省略它。

要使用其他资源名，请添加加载声明。以下虚构名称展示格式；mod 必须提供所指名的文件：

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

- `[Files]` 命名 INI 根和目录。该段一旦出现，就从原版默认值开始；省略的键保留这些默认值，而不是继承宿主自定义的文件名。没有该段时，mod 继承宿主的 `[INI]` 设置。
- `[Archives]` 替换现有启动槽中的名称，保留其顺序和回退规则。省略的键保留原版名称。它不会扫描其他档案。
- `[Extensions] Kratos=yes` 让本次启动启用 Kratos，如同 mod 自带它一样。玩家的 Kratos 设置关闭时，VERA20k 会拒绝该 mod 并说明如何重新开启 Kratos。
- `[Extensions] Phobos=yes` 在玩家的 Phobos 设置处于 Auto 时为本次启动启用 Phobos，而不改动已保存的设置。处于 Off 时，VERA20k 会拒绝该 mod 并说明如何重新开启 Phobos。
- `[Extensions] Ares=yes` 要求启动时就读取 Ares。玩家的 Ares 设置处于 Auto 时，它为本次启动启用该读取，而不改动已保存的设置。处于 Off 时，VERA20k 会拒绝该 mod 并告诉玩家如何启用。默认的 `Ares=no` 声明没有需求；它不会强制关闭 Ares。

[完整文件名表](ini-roots.md#a-mods-files) 还包括声音、EVA、地形、主题和战役文件。名称是普通的基本文件名，不是路径或通配符。模式和地图目录仍使用原生的 MPModes 和 PKT 格式。这些声明既不运行 DLL，也不实现不支持的扩展键。未知键会被忽略；已识别但无效的加载值会让 mod 被拒绝。改动后重新启动。

#### 选择一个 mod <a id="pick-a-mod"></a>

启动游戏，打开 **选项**，点击 **模组**。列表把原版游戏显示为 **不使用模组**，然后是 `Mods` 中的每个文件夹。选中一个，点击 **使用此模组**。游戏会带着该 mod 重启，主菜单随后显示 mod 的名称。要回到原版游戏，同样选择 **不使用模组**。**打开 Mods 文件夹** 会打开 `Mods`。

mod 可以用 `ra2ts_l.bik` 或 `ra2ts_s.bik` 给主菜单和其他影片页面加上品牌画面。把影片直接放进 mod 文件夹或其加载的某个 MIX 档案。游戏先尝试当前窗口尺寸对应的槽位；如果 mod 只带了另一个尺寸，也可以用。影片需要适配菜单的图片区域，所以宽高必须在两倍以内。寻找菜单美术时，会跳过简短、宽幅的启动器消息。

启动画面、设置外壳、加载画面、比赛控件和得分画面中，会先尝试兼容的 mod 美术，再退回原版。图形替换可以使用其匹配的调色板。提供散放文件，或放进已加载的 mod MIX 档案。mod 没有可用美术时，内置样式提供回退。

遭遇战会保留你保存的选择，前提是所选游戏支持它们。当前规则不提供的已保存阵营会以 **随机** 返回。

文件夹名只是菜单保存的选择。它的加载规则来自 `mod.ini` 或 mod 已附带的文件。

解压后的外部客户端文件夹可以直接放进 `Mods`。把含有 `Resources/ClientDefinitions.ini` 和游戏档案的文件夹放进去，然后照上面的方法选择它。VERA 使用其 `MPMapsPath` 目录。文件使用其他名称的客户端要在 `mod.ini` 中声明；VERA 不会猜。带有 Ares DLL 及其注入列表的文件夹使用 VERA 自己的 Ares 读取器。如果存在，VERA 还使用客户端主题的 `splashScreen.png` 和遭遇战大厅背景。它从 `SkirmishLobby.ini` 读取配置的 `BackgroundTexture`，或查找 `gamelobbybg.png`，并在美术上绘制自己的设置控件。

此导入会用支持的地图和模式打开离线遭遇战。它应用普通模式 INI，并使用 VERA 的游戏选项。仅客户端可用的强制设置、随机地图、客户端专属战役，以及通过导入目录进行的多人游戏，都不在此路径内。`mod.ini` 中的显式加载段优先于客户端文件夹的文件。

菜单把你的选择保存在 `VERA.INI` 的 `[Paths]` 下，写为 `mod` 行；文件不存在时会在程序旁创建。你也可以自己写这一行：

```ini
[Paths]
GameDir=C:/Games/Red Alert 2
Mod=MyMod
```

程序名后的开关可以为一次启动选择 mod，无论 `VERA.INI` 怎么写。把它放到快捷方式上，就能一键启动 mod：

| 开关 | 作用 |
| --- | --- |
| `--mod MyMod` | 使用 `Mods/MyMod` 中的 mod。 |
| `--no-mod` | 玩原版游戏。 |

#### 新建一个 mod <a id="start-a-new-mod"></a>

在 Mods 菜单按 **新建模组**。游戏在 `Mods` 中建一个名为 `New Mod` 的文件夹（名称被占用时依次为 `New Mod 2` 等），并从你的原版游戏复制这些文件：`rulesmd.ini`、`artmd.ini`、`aimd.ini`、`soundmd.ini`、`evamd.ini` 和 `thememd.ini`。它还会写一个 `mod.ini` 和一个 `veraui.ini`，每一行都注释掉，等你填写 mod 的名称、作者和[比赛屏幕布局](interface-layout.md)，并附一个可试的例子。这些副本就是游戏无 mod 时玩的内容，所以在改动之前，新 mod 玩起来与原版游戏相同。

1. 在弹出的框中按 **打开文件夹**，或按 **打开 Mods 文件夹**。
2. 愿意的话重命名文件夹，然后改动文件。
3. [选中该 mod](#pick-a-mod)。

要重新开始，删除该文件夹，再按一次 **新建模组**。新建模组从不写入已存在的文件夹，你的原版游戏也不会改变。

#### 检查 mod 的文件 <a id="check-a-mods-files"></a>

在 Mods 菜单中选中一个 mod，按 **检查文件**。游戏会读取 mod 文件夹中的每个文件，并告诉你有多少个文件及其**校验码**，例如 `4F2A-91C3`。对分部分发布的 mod，这会检查组装后的文件。校验码相同的两个副本，参与比较的数据文件也相同：校验码省略了[与他人联机](#playing-with-others)所省略的内容，例如翻译过的 `.csf`，尽管列表和计数会列出每个文件。还要让它们的 `mod.ini` 加载声明保持一致；显示元数据可以不同。

mod 可以附带文件列表 `mod-files.txt`。有它时，检查文件还会告诉你你的副本是否就是作者列出的 mod。如果不是，它会说明有多少文件被改动、缺失或不在列表中。VERA20k 文件夹中的日志文件 `logs/ra2.log` 会逐个列出。重新获取 mod 来修复你的副本。

如果你制作了 mod，请在分享前按该框中的 **生成文件清单**，改动 mod 后按 **更新文件清单**。清单为每个文件写一行：文件内容的 SHA-256、字节大小和路径。`mod.ini`、`veraui.ini` 和清单本身不在其中。不要手工编辑它。

在线游戏从不信任该清单：游戏仍会比较文件本身，如[与他人联机](#playing-with-others)所述。

#### 如果 mod 没有启动

- 如果文件夹不存在，或 mod 需要更新的 VERA20k，游戏会在没有 mod 的情况下启动，并在主菜单说明原因。要停止显示该消息，请打开选项，按模组，选择 **不使用模组**，再按 **使用此模组**。
- 如果清单的加载声明无效，请修正所指条目并重新启动。如果设置为 Off 时该 mod 需要 Ares，请在游戏选项中选择 Auto 或 On，重新启动并再次选择该 mod。拒绝不会改动已保存的 Ares 偏好。
- 如果游戏无法带着某个 mod 启动，下次启动就不会使用它，因此你总能回到菜单。再启动一次游戏即可重试该 mod。

<a id="the-game-folder"></a>
### 游戏文件夹

在 `VERA.INI` 的 `[Paths]` 下用 `GameDir` 指定含有 .mix 文件的游戏文件夹。Windows 路径可以直接使用反斜杠。

```ini
[Paths]
GameDir=C:/Games/Red Alert 2
```

只要 `GameDir` 还没有指向游戏，macOS 应用和 Linux AppImage 启动时就会自己设置它。复制到 VERA20k 文件夹中的 `ra2` 文件夹（或其中的一个文件夹）里的游戏会直接使用，不再询问（在 Linux 上是 `~/.local/share/VERA20k/ra2`）。否则它们会寻找游戏，询问是否使用找到的第一个文件夹，或者打开文件夹选择窗口。在 Linux 上，这些询问需要 Zenity 或 KDialog。两者都没有时，AppImage 直接使用找到的第一个文件夹；但如果 `GameDir` 已经指向别的文件夹，就保留它。没有游戏时，错误画面会请你把游戏复制到这个 `ra2` 文件夹，并提供重新启动 VERA20k 和打开该文件夹的按钮。

你不需要往这个文件夹里放任何东西。放进去的文件，如同在原版游戏中一样，会与每个 mod 一起使用，也会在不使用 mod 时使用。

## 基础

### 找到要改的地方

mod 改动游戏 INI 文件中的设置，所以先读它们。你要的大部分内容在 `rulesmd.ini`（单位、建筑和武器）和 `artmd.ini`（它们的外观）中。[新建 mod](#start-a-new-mod) 会把这两个和另外四个复制进 mod 文件夹。

它们打包在游戏的 `.mix` 文件中：`rulesmd.ini` 通常在 `expandmd01.mix` 里，`artmd.ini` 在 `localmd.mix` 里，而 `localmd.mix` 在 `ra2md.mix` 内。其他文件：

- **Windows：** XCC Mixer 可以打开这些文件并把文件复制出来。
- **macOS 或 Linux：** [构建 VERA20k](../../README.md#build-and-run)，然后在源码文件夹中运行 `cargo run --release --bin extract-ini -- "<game folder>"`。文件会落在新的 `ini` 文件夹中。

把你想改的文件复制到 mod 文件夹。

[ModEnc](https://modenc.renegadeprojects.com/) 解释各个键的作用。原版选择读取 `rulesmd.ini` 和 `artmd.ini`；其他根名需要在 `mod.ini` 中声明。

### 改动单位

用[新建 mod](#start-a-new-mod)做一个 mod，打开其 `rulesmd.ini`，找到该单位的段，例如 GI 的 `[E1]`。改动你要的键，其余保持不变。以下让 GI 更便宜、更耐打：

```ini
[E1]
Cost=100
Strength=200
```

然后[选中该 mod](#pick-a-mod)。与原版游戏一样，地图自己的规则胜过 mod 的规则。

### 替换美术、声音、AI 或主规则

把你的版本以相同名称放进 mod 文件夹，例如 `rulesmd.ini` 或 `aimd.ini`。要添加新单位、建筑或武器，就像原版那样把它们加进 `rulesmd.ini` 和 `artmd.ini`，并把美术放在同一文件夹。使用其他根名的 mod 要在 `[Files]` 中声明。

### 加入每张地图 <a id="add-to-every-map"></a>

有些文件是专为加入地图而做的，例如 AI 的队伍和触发器。把这类文件（按作者提供的样子）放进 `Mods` 中它自己的文件夹，例如 `Mods/Stronger AI/Stronger AI.ini`，然后[选中该文件夹](#pick-a-mod)。游戏随后会把这个文件加入每场遭遇战和在线比赛的地图。战役任务、合作任务以及随机地图都不使用它。

只有在文件夹里不含游戏读取的其他内容时，这才会生效。除了游戏不使用的名称的 INI 文件，它还可以存放说明和图片（如 `.txt`、`.md`、`.pdf` 和 `.png` 文件，或 `LICENSE`）、子文件夹、`mod.ini`、`veraui.ini` 和 `mod-files.txt`。以 `md.ini` 结尾的名称，例如 `rulesmd.ini` 或任务的 `all04dmd.ini`，属于游戏，`[Files]` 选中的文件也一样。含有这类文件或任何其他文件（如档案）的文件夹就是普通 mod，不会向地图添加任何内容。游戏日志会说明它添加了哪些文件。

- 地图和文件设置同一个键时，文件的值获胜，因为启动器会合并这类文件。文件中的其余内容（段和键）都会被添加。
- 有多个这类文件时，它们按名称顺序添加，因此后面文件的值优先。
- `[TeamTypes]` 这样的列表会把文件的条目放在各自的键下。地图已用到的键下的条目会替换地图的条目，所以为添加而做的文件会给每个条目一个自己的键。
- 只有 Ares 读取的键只在 [Ares](ares.md) 游戏中生效。
- 游戏启动时读取这些文件一次：改动后重新启动。在线比赛中的每个人都需要相同的文件，与任何 mod 一样。
- 如果文件无法读取，游戏会在比赛开始时指出它。修复文件，或选择另一个 mod。

<a id="add-a-map"></a>
### 添加地图

把 `.yrm`、`.map` 或 `.mpr` 文件放进 VERA20k 的 `Maps` 文件夹，重启游戏即可在遭遇战中找到它。遭遇战也会直接在游戏文件夹或所选 mod 的文件夹中找到散放的多人 `.mpr` 和 `.yrm` 文件。需要特定 mod 的地图要放进该 mod 的文件夹。与原版一样，地图可以改动该场比赛的任何规则。

新的地图导出和下载使用 `.map`。如果你已有完全相同的副本，VERA20k 会沿用其现有名称，包括 `.yrm` 和 `.mpr` 文件。

VERA20k 还支持这些地图设置：

- **更大地图：** 在 `[Map]` 下，`Size=` 中的宽和高加起来可以达到 1024。
- **更多玩家：** 在 `[Basic]` 下添加 `MaxPlayers=`，数字从 9 到 30。地图需要为每个玩家准备一个起始航点，编号从 0 开始。
- **可破坏的冰面。** 在雪地地图的 `[Map]` 下设置 `VeraIce=yes`，然后用自带的冰砖绘制渡口。玩家只需要你的地图文件。见[冰砖编号、编辑器设置和 Ice Lake](ts-ice.md#use-the-bundled-ice-in-a-map)。

如果你编写地图编辑器或工具，[地图格式](map-format.md) 有详细信息。

### 如果改动不起作用

- 重启游戏并开始新对局。载入的存档保留保存时所用的规则。
- 检查游戏是否在使用你的 mod。主菜单显示其名称，`logs/ra2.log` 开头附近有一行以 `Mod in use:` 开头。
- 检查拼写。错误的名称会被忽略且不报错，并且区分大小写：`Cost=` 有效，`cost=` 无效。
- `;` 开始注释。`#` 不会。
- 查看 VERA20k 文件夹中的 `logs/ra2.log`。

## 与他人联机 <a id="playing-with-others"></a>

只有当每个人都有相同的 VERA20k 版本和构建、相同的地图，以及相同的选定规则、美术和 AI 时，比赛才会开始。**地形变形**、**超级武器限制**和**建筑生产队列**不需要一致：房间采用主机的设置，启动器开始的比赛不使用队列。使用 mod 时，每个人还需要相同的地形 INI（如 `snowmd.ini`）和地形图块，以及 mod 文件夹中相同的文件：其中每个文件都按名称和内容比较，但 `mod.ini`、`veraui.ini` 和 `mod-files.txt` 除外，以及只用于显示、播放或告知的文件：文本（`.csf`）、字体（`.fnt`）、影片（`.bik`、`.vqa`）、只由屏幕绘制的图片（`.pcx`、`.png`、`.jpg`、`.jpeg`、`.bmp`、`.gif`、`.ico`、`mouse.sha`）和文档（`.txt`、`.md`、`.pdf`、`.rtf`、`.htm`、`.html`、`.url`、`.log`）。因此，翻译了文本的 mod 可以与原版一起玩。声音、音乐、调色板和每个 `.mix` 档案仍参与比较。文件夹本身的名称无关紧要，文件名含非纯英文字母时只按文件内容计数。地形图块决定地面高度和单位能去哪里，所以 mod 的地形图块会与原版游戏比较。不使用 mod 时，你放进游戏文件夹本身的地形文件（如 `clear01.sno`、`isosnomd.mix`，或 `expandmd06.mix` 中的图块包）在只用原版图块的地图上会被排除在在线比赛之外：每个玩家的游戏都会读取那里的原版地形。使用其他图块的地图需要每个人都有相同的地形文件，比赛开始时也会说明。那里的其他图片和声音不比较。没有你的地图的玩家在加入你的在线房间时会被询问是否下载。比赛因文件不同而无法开始时，每个玩家的游戏都会说明它相对原版游戏改了什么（它的 mod，或散放的 `rulesmd.ini` 等文件），或者说明它玩的是原版，因此差异在另一个玩家的游戏中。

快速匹配会把与你在同一 VERA20k 版本上的任何人配对，因此它玩原版游戏，不使用任何人的地形变形、超级武器限制或建筑生产队列。使用 mod 时，它会告诉你先在 Mods 菜单中选择 **不使用模组**。它还会指出游戏文件夹中改动了原版规则的任何文件，例如散放的 `rulesmd.ini`，或旧 mod 留在那里的 `expandmd99.mix`。那里的地形文件无关紧要：它的比赛读取原版地形。

## 分享你的 mod

- 把 mod 文件夹交给别人，里面只放你制作或改动的文件。他们把它放进自己的 `Mods` 文件夹，再在 Mods 菜单中选中它。
- 在 `mod.ini` 的 `Terms=` 中说明其他人可以怎样使用你的作品。Mods 菜单会显示它。
- 先制作文件清单（[检查 mod 的文件](#check-a-mods-files)），让别人能检查自己的副本是否完整。
- 每个人都需要自己的游戏副本。不要把 VERA20k 与游戏文件一起分享。
- 如果你分享改动过的 VERA20k 程序，也必须分享其源代码，并给它起你自己的名字。见[法律声明](../../LEGAL.md)。

## 更多细节 <a id="more-detail"></a>

- [INI 根和档案名](ini-roots.md)：选择你自己的资源文件名。
- [界面布局](interface-layout.md)：用 `veraui.ini` 布置比赛屏幕。
- [Ares](ares.md)、[Phobos](phobos.md)、[NPatch](npatch.md) 和 [Kratos](kratos.md)：每个扩展涵盖什么，以及如何开启它或用它构建 VERA20k。官方下载包含全部 Ares（由游戏数据开启），不含其他扩展。Kratos 只在最初几部分：每场比赛的开关和俯卧射击偏移。

## 有问题？

战役尚未完成，所以请在遭遇战中测试你的 mod。如果一个只改动数据文件的 mod 在这里的外观或玩法与原版不同，那就是 bug。请通过 [Discord](https://discord.gg/kmjRUn5m5F) 或[提交 issue](https://github.com/YuriPlanet/vera20k/issues) 告诉我们。
