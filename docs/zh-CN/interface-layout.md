---
layout: default
title: "界面布局（`veraui.ini`）"
lang: zh-CN
---

# 界面布局（`veraui.ini`） <a id="interface-layout-c0"></a>

[English](../interface-layout.md) · **简体中文** · [Deutsch](../de/interface-layout.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


mod可以使用名为`veraui.ini`的文件来布局比赛屏幕：将侧边栏放在屏幕的任何边缘，将命令栏放在顶部或将其保留，移动侧边栏的部分，保留部分，更改其构建图片的列数和大小，放置消息，计时器，横幅和工具提示，并添加您自己的按钮和文本。如果没有该文件，游戏看起来与原版一模一样。

玩家还可以 [drag the parts in the game](#a-players-own-layout) 并将其保留在任何 mod 布局之上。

## 文件去向 <a id="where-the-file-goes"></a>

将 `veraui.ini` 放入 [mod's folder](modding.md#the-mods-folder) 中，靠近其其他文件，或放在 mod 的 `expandmdNN.mix` 内。 [game folder](modding.md#the-game-folder) 中的`veraui.ini` 也可以工作，无论是否有任何模组； mod自己的文件获胜。更改后重新启动游戏。

该文件仅更改您所看到的内容。在线玩家不需要相同的文件，并且它不是匹配比较的文件之一。打包在存档内，它是该存档的一部分，匹配项确实会像 mod 文件夹中的所有其他文件一样进行比较。

较旧的 VERA20k 不会读取文件，或跳过它不知道的键并告诉播放器。如果您的 mod 需要其布局，请在 mod 的 [`mod.ini`](modding.md#modini) 中使用 `Needs=` 进行说明。

每个布局都从原始界面开始，它本身就是游戏内置的`veraui.ini`：[`src/ui/veraui_default.ini`](../src/ui/veraui_default.ini)。它列出了比赛屏幕的每个部分及其类型、地点、图片和命令。它的`GDI`布局是盟军界面，它的`Nod`布局是苏联人和尤里使用的布局，写成`GDI`上的改变。其中的每个值都是原始值，您的文件会覆盖该值。

[`docs/examples/veraui.ini`](examples/veraui.ini) 是您可以复制的示例。它有三种布局，均带有原始图片：

- 盟友有一个镜像屏幕：左侧的侧边栏，顶部的命令栏，修复与销售交换，外交与选项交换，以及从右到左的选项卡。
- 苏联人在屏幕底部设置了侧边栏，面板并排，布局上有两个按钮，比赛时钟和始终显示步兵的第二个构建图片网格。
- Yuri 获得了更宽的侧边栏，其中包含三列构建图片，并且没有顶部按钮，这需要您自己的更宽的图片才能看起来完成。他的计时器位于战场的右上角，他的工具提示位于屏幕的一角。

## 一个小例子 <a id="a-small-example"></a>

```ini
[Layouts]
GDI=Mine

[Mine.Radar]
Y=52

[Mine.Repair]
X=33
```

这会将盟军雷达向下移动 4 个像素，并将修复按钮移至苏联拥有的位置。其他一切都保持原样。

## 更新旧的布局 <a id="updating-an-older-layout"></a>

游戏读取现有文件而不转换它们。如果您的 mod 或手工编辑的播放器文件使用旧键，请更新其现有布局名称下的部分。此处的示例使用`Mine`。

|在旧文件中 |现在该写什么|
| --- | --- |
| `[Mine] Version=1` | 删除`Version`。如果您的 mod 需要游戏版本，请在 `mod.ini` 中使用 `Needs=`。 |
| `[Mine] Parts=Field,Side` | 将`Parts=Field,Side` 移至`[Mine.Screen]` 以隐藏命令栏。 |
| `[Mine.Radar] MapX`, `MapY`, `MapWidth`, `MapHeight` | 将这些值移至`[Mine.Minimap]` 中的`X`、`Y`、`Width`、`Height`。将雷达框自身的`X`和`Y`保留在`[Mine.Radar]`中。 |
| `[Mine.Tabs] Step` | 保留选项卡组的`X` 和`Y`。将`Mine.Buildings`、`Mine.Defenses`、`Mine.Infantry`、`Mine.Vehicles`中的`X`设置为0、一步、两步、三步。对于`Step=-29`，这些值为`0`、`-29`、`-58` 和`-87`。 |
| `[Mine.Cameos] ScrollX`, `ScrollY`, `ScrollStep` | 在`[Mine.ScrollDown]`中将`X`设置为`ScrollX`。在`[Mine.ScrollUp]`中将`X`设置为`ScrollX + ScrollStep`。将两个按钮的`Y` 设置为`ScrollY`。旧的默认值是`ScrollX=39`、`ScrollY=7`，盟军阵地的步长为 46，苏联和尤里阵地的步长为 45。 |
| `[Mine.Field] Parts` | 将 `Tooltip` 包含在显式列表中。对于以前的`Parts=None`，请使用`Parts=Tooltip`。 |
| 添加了带有 `Label=Stop` 的按钮 | 使用`Label=GUI:Stop` 显示翻译后的单词。没有匹配字符串表条目的文字`Stop` 显示为`MISSING:'Stop'`。 |

如果你在原来的部分写了`Type`，你可以省略它并继承它们的类型。如果您添加的部件与新的内置部件同名，例如 `Minimap` 或 `Vehicles`，请在其部分及其父部件的 `Parts` 列表中对其进行重命名。

旧的 **编辑布局** 命令保存的位置已经是部件名称下的 `X` 和 `Y`，例如 `[OwnGDI.Radar]`。当布局和零件保留其名称时，它们仍然适用。如果模组重命名，请更新播放器文件中的该部分或再次拖动该部分并保存。

## 哪一边得到哪个布局 <a id="which-side-gets-which-layout"></a>

`[Layouts]` 每一侧都有一行：一侧的名称，然后是您为其布局指定的名称。

```ini
[Layouts]
GDI=Mine
Nod=Mine
Default=Plain
```

- 副名称是`rulesmd.ini` 中`[Sides]` 下的名称。在原版游戏中，`GDI` 是盟军，`Nod` 是苏联，`ThirdSide` 是尤里。
- `Default=` 适用于没有自己的线路的每一方。
- 没有线路、没有`Default=`的一面保留原来的接口。
- 多面可以使用一种布局。

## 一个布局 <a id="a-layout"></a>

布局是一棵零件树。每个部件都有一个以布局和部件命名的部分，它们之间有一个点：`[Mine.Radar]`。它的关键是零件的属性：

|关键|意义|
| --- | --- |
| `Type` | 那种部分。它决定该部件还有哪些其他键 |
| `Parts` | 里面的零件，按照绘制的顺序 |
| `X`, `Y` | 它位于其内部部件的什么位置 |
| `Art`, `Frames`, `Palette`, `Color` | 它的图片和颜色。请参阅[Pictures and colours](#pictures-and-colours) |

布局从使用它的一侧的原始界面开始。您只需编写更改的内容：您编写的键会替换该部分的一个键，而其他所有键都会保留。

所有数字都是原始侧边栏的像素，其宽度为 168。游戏中的侧边栏大小选项使整个界面更大，包括您的布局。

### 从另一个布局或部分开始 <a id="starting-from-another-layout-or-part"></a>

布局自己的部分 `[Mine]` 拥有一个键 `Base=`：它起始的布局。

```ini
[Layouts]
GDI=Left
Nod=LeftLow

[Left.Side]
Hold=Left

[Left.Bar]
Hold=Top

[LeftLow]
Base=Left

[LeftLow.Radar]
Y=60
```

`LeftLow`是`Left`，雷达低12个像素。没有`Base=`的布局从使用它的一方的原始界面开始：`GDI`用于盟军，`Nod`用于苏联和尤里。您也可以将这两个命名为`Base=`。

一个部分也可以有`Base=`：布局的另一部分的名称。该部分未写入的每个键都来自该部分。原版的选项卡和按钮使用它，因此`Options`是`Diplomacy`，有自己的位置、图片和命令。

### A方自己的照片 <a id="a-sides-own-pictures"></a>

带有`@`的钥匙以及其名称后面的一方图片仅适用于该方：`Art@Yuri=radary.shp`是尤里的雷达框架。这三个是`Allied`、`Soviet` 和`Yuri`；没有`@` 的密钥适用于没有自己的线路的每一侧。

### 图片和颜色 <a id="pictures-and-colours"></a>

原始部分绘制 SHP 文件其图片键名称。 `Art=` 是零件自己的图片。构建图片还有四个：每行后面的`RowArt=`，每行后面的`EmptyRowArt=`，没有任何可构建的行后面的`EndArt=`，最后一行下面的`FootArt=`。编写一个密钥来绘制您自己的文件：

```ini
[Layouts]
Default=Mine

[Mine.Repair]
Art=myrepair.shp

[Mine.Radar]
Art@Soviet=myradar.shp
Palette@Soviet=myradar.pal
```

- 该文件可能松散地存在于游戏或 mod 文件夹中，或者位于 MIX 中。
- 使用侧边栏的调色板绘制图片（`sidebar.pal`）。带有 `Palette=` 的零件是用该调色板绘制的，就像雷达一样。
- `Frames=` 按顺序命名零件使用的框架。原来的修复按钮有`Idle,On,Disabled,Flash,FlashOn`：您的文件需要这五个。文件缺少的帧会绘制帧 0 或什么也不绘制。
- 游戏找不到的文件会留下原始图片。游戏日志对此进行了命名。
- 内置文件为一侧写入的密钥在没有 `@` 的情况下保留在您的一侧。尤里的雷达是`Art@Yuri=radary.shp`，所以写`Art@Yuri=`来改变尤里的雷达。
- 每侧的侧边栏都有其侧布局的图片。它们是从模组文件中加载匹配的：玩家自己的文件无法更改它们。

颜色有名称。内置文件命名该面的文本颜色：

```ini
[Colors]
SideText=164,210,255
SideText@Soviet=255,255,0
SideText@Yuri=255,255,0
```

文件中的 `[Colors]` 部分会更改这些内容并添加您自己的名称。颜色是 `r,g,b` 或 `r,g,b,a`，每个颜色从 0 到 255，并且 `@` 带有一侧仅代表该侧。零件的颜色键命名一种颜色，或者写`r,g,b`本身：

|部分|关键|它是什么颜色的 |
| --- | --- | --- |
| `Money` | `Color` | 战场上空添加的金钱、地图图片的边框和文字 |
| `Cameos` | `LabelColor` | 构建图片的标签和鼠标下的框架，以及添加到侧边栏的按钮和文本 |

两者在内置文件中都是 `SideText`，因此更改 `SideText` 会同时更改两者：

```ini
[Colors]
SideText@Soviet=255,96,64

[Mine.Cameos]
LabelColor=255,255,255
```

### 按钮和金钱 <a id="buttons-and-the-money"></a>

原始按钮可以发出另一个命令：`Diplomacy`、`Options`、`Repair`、`Sell`、`ScrollDown` 或`ScrollUp` 上的`Command=` 可以采用[Commands](#commands) 的任何名称。单击后会发出该命令，而不是按钮本身的命令；它的图片以及它显示按下或保持原样的方式。

```ini
[Mine.Repair]
Command=StopObject
```

钱数可以显示另一个值并位于其盘子上的其他位置：

|关键|意义|原创|
| --- | --- | --- |
| `Value` | 它显示的内容：[Values](#values) | 之一`Credits`。观察员显示比赛进行了多长时间 |
| `Align` | 板上`Left`、`Center` 或`Right` | `Center` |

两个钥匙都带有 `@` 和一侧，如图所示。游戏中没有的命令或值将保留原始内容。

## 屏幕 <a id="the-screen"></a>

屏幕分为三大部分：

|部分|它是什么 |
| --- | --- |
| `Field` | 战场 |
| `Side` | 侧边栏 |
| `Bar` | 命令栏：原始屏幕底部的一排按钮 |

侧边栏首先占据屏幕边缘。命令栏占据剩下的顶部或底部，而战场则占据剩下的部分。

|部分|关键|意义|原创|
| --- | --- | --- | --- |
| `Side` | `Hold` | 侧边栏所在的边缘：`Left`、`Right`、`Top` 或 `Bottom` | `Right` |
| `Side` | `Width` | 左侧或右侧侧边栏的宽度。 16 或更多 | 168 |
| `Side` | `Height` | 顶部或底部侧边栏的高度。 16 或更多 | 168 |
| `Side` | `Float` | `yes` 将侧边栏放在战场上：战场和命令栏然后使用其下方的整个屏幕 | `no` |
| `Bar` | `Hold` | 命令栏所在的边缘：`Top` 或 `Bottom` | `Bottom` |

这会将侧边栏放在左侧，将命令栏放在顶部：

```ini
[Mine.Side]
Hold=Left

[Mine.Bar]
Hold=Top
```

屏幕本身是`Screen`的一部分。没有命令栏的屏幕会将其排除在 `Screen` 的 `Parts=` 之外：

```ini
[Mine.Screen]
Parts=Field,Side
```

按钮消失了，但它们的热键仍然有效。 `Field` 和 `Side` 还不能被排除。

### 顶部或底部的侧边栏 <a id="a-sidebar-on-the-top-or-the-bottom"></a>

左侧或右侧的侧边栏与屏幕一样高，`Width` 宽。顶部或底部与屏幕一样宽，`Height` 高。

它的各个部分不会自行重新排列。每个仍然位于 `X` 和 `Y` 所说的位置，从侧边栏的左上角开始测量，因此底部的侧边栏需要新的位置来放置悬挂在其下方的部件：

```ini
[Mine.Side]
Hold=Bottom
Height=160

[Mine.Middle]
X=168
Y=0

[Mine.Cameos]
X=336
Y=0

[Mine.Power]
X=336
Y=0
```

钱币、顶部按钮和雷达位于前 168 个像素内。带有“修复”、“销售”的面板和选项卡在它们旁边移动，旁边还有构建图片。侧边栏根据其高度显示尽可能多的构建图片行：此处为两行。

如果没有绘制任何部分，则侧边栏为黑色。你自己的更广泛的图片填充它。

## 零件及其所在位置 <a id="the-parts-and-where-they-sit"></a>

`X` 和 `Y` 表示零件左上角的位置，从其内部零件的左上角开始测量。当您移动某个零件时，其内部的零件也会随之移动。

|部分|它是什么 |内部|原`X`、`Y`（联盟）|原版`X`、`Y`（苏联，尤里）|
| --- | --- | --- | --- | --- |
| `Credits` | The plate behind the money (`credits.shp`) | `Side` | 0, 0 | 0, 0 |
| `Money` | The money number. Its `X` is measured from the middle of the plate | `Credits` | 0, 2 | 0, 2 |
| `Top` | The strip behind the two top buttons (`top.shp`) | `Side` | 0, 16 | 0, 16 |
| `Diplomacy` | 外交按钮(`diplobtn.shp`) | `Top` | 11, 4 | 14, 5 |
| `Options` | 选项按钮 (`optbtn.shp`) | `Top` | 83, 4 | 86, 5 |
| `Radar` | The radar's frame (`radar.shp`) | `Side` | 0, 48 | 0, 48 |
| `Minimap` | The map picture inside the frame | `Radar` | 16, 1 | 16, 1 |
| `Middle` | The panel behind Repair, Sell and the tabs (`side1.shp`) | `Side` | 0, 158 | 0, 158 |
| `Repair` | 修复按钮(`repair.shp`) | `Middle` | 20, 8 | 33, 7 |
| `Sell` | 卖出按钮 (`sell.shp`) | `Middle` | 84, 8 | 85, 7 |
| `Tabs` | 四个选项卡按钮 | `Middle` | 26、39 | 20、39 |
| `Buildings`, `Defenses`, `Infantry`, `Vehicles` | 每个选项卡按钮（`tab00.shp` 至`tab03.shp`） | `Tabs` | 0, 29, 58, 87 横向，0 向下 | 0, 32, 64, 96 横向，0 向下 |
| `Cameos` | The build pictures, the rows behind them (`side2.shp`) and the piece under them (`side3.shp`) | `Side` | 0, 227 | 0, 227 |
| `ScrollDown`, `ScrollUp` | 两个滚动按钮（`r-dn.shp`、`r-up.shp`），从最后一行底部开始测量 | `Cameos` | 39、7 和 85、7 | 39、7 和 84、7 |
| `Power` | 电源条。它和一排排建筑图片一样高 | `Side` | 5, 227 | 5, 227 0, 227 |

`Side` 是侧边栏本身。

有些部分有更多的键：

|部分|关键|意义|盟军|苏联，尤里 |
| --- | --- | --- | --- | --- |
| `Minimap` | `Width`, `Height` | The size of the map picture | 140, 108 | 140, 108 |
| `Cameos` | `Columns` | How many build pictures are in a row. 1 to 8 | 2 | 2 |
| `Cameos` | `CellWidth`, `CellHeight` | The size of one build picture | 60, 48 | 60, 48 |
| `Cameos` | `CellX`, `CellY` | Where the first build picture sits, measured from the part's top-left corner | 22, 1 | 22, 1 |
| `Cameos` | `ColumnWidth` | 从一列的左边缘到下一列的左边缘 | 63 | 64 |
| `Cameos` | `RowHeight` | From the top of one row to the top of the next. It also decides how many rows fit in the sidebar. 16 or more | 50 | 50 |
| `Cameos` | `Footer` | 最后一行下方的高度保持自由，用于滚动按钮 | 33 | 25 |
| `Power` | `Step` | The height of one piece of the bar | 3 | 3 |

每个选项卡和每个滚动按钮都位于其自己的 `X` 和 `Y` 所在位置。这将从右到左运行选项卡：

```ini
[Mine.Buildings]
X=87

[Mine.Defenses]
X=58

[Mine.Infantry]
X=29

[Mine.Vehicles]
X=0
```

尺寸来自您的图片：

- 按钮或选项卡与其图片一样大。
- 构建图片后面的行在 `side2.shp` 的高度处重复。如果您的图片高度不是 50，请给 `RowHeight` 相同的高度。
- 图片永远不会被拉伸。更宽的侧边栏或更多的列需要在它们后面有更宽的图片。

## 留下零件 <a id="leaving-parts-out"></a>

`Parts=` 位于容纳其他部件的部件上，表示它拥有其中的哪一个。不在列表中的零件不会被绘制，也不需要单击，并且其内部的零件也会随之移动。原来的名单是：

```ini
[Mine.Side]
Parts=Credits,Top,Radar,Middle,Cameos,Power

[Mine.Credits]
Parts=Money

[Mine.Top]
Parts=Diplomacy,Options

[Mine.Middle]
Parts=Repair,Sell,Tabs
```

此布局没有顶部条带，也没有“出售”按钮：

```ini
[Mine.Side]
Parts=Credits,Radar,Middle,Cameos,Power

[Mine.Middle]
Parts=Repair,Tabs
```

- 顺序是它们的绘制顺序：两个面板重叠时，后一个位于顶部。按钮和选项卡始终位于面板前面。
- `Parts=None` 保留一部分但清空它： `[Mine.Top]` 和 `Parts=None` 绘制不带按钮的条带。
- 列表只能列出原件中包含的部分。 `Sell` 尚无法从`Middle` 移动到`Top`。
- 留下一部分只会将其从屏幕上移走。修复、销售、选项卡和选项的热键仍然有效，雷达仍然随着声音打开和关闭。

## 在战场上 <a id="on-the-battlefield"></a>

战场有自己的四个部分：

|部分|它是什么 |它坐落在哪里|
| --- | --- | --- |
| `Messages` | 左上角的文本行：聊天、EVA 和任务文本 | 从其框的左上角开始。线条与盒子一样宽 |
| `Timers` | 超级武器和任务计时器 | 从盒子的右下角堆叠起来 |
| `Banner` | 表明你赢或输的图片或文字 | 在盒子的中间 |
| `Powers` | [Phobos](phobos.md)' 超级武器按钮列，当 mod 打开它时 | 在战场的左边缘 |

`Messages`、`Timers`和`Banner`在战场内各有一个盒子。在原作中，盒子就是整个战场。这些键可移动并调整其大小：

|关键|意义|原创|
| --- | --- | --- |
| `Hold` | 战场的角落或边缘从以下位置测量：`TopLeft`、`Top`、`TopRight`、`Left`、`Middle`、`Right`、`BottomLeft`、`Bottom` 或 `BottomRight` | `TopLeft` |
| `X`, `Y` | 盒子从距离那里多远开始 | 0, 0 |
| `Width`, `Height` | 盒子的大小。 `Rest`是战场剩下的东西 | `Rest` |

这些数字是屏幕像素。侧边栏大小选项不会缩放这些部分。

这为计时器提供了一个位于战场顶部 120 高、向下 8 像素的盒子：

```ini
[Mine.Timers]
Hold=TopRight
Y=8
Height=120
```

计时器从框的右下角开始堆叠，因此第一个计时器位于右边缘下方 128 像素处，接下来的计时器位于其上方。

这将在 180 像素处开始显示消息，远离浮动在左侧的侧边栏：

```ini
[Mine.Messages]
X=180
```

`Powers`没有盒子。它的`X` 和`Y` 将列从它自己的位置向右和向下移动。

战场的 `Parts=` 说明了它有四个中的哪一个，以及工具提示：

```ini
[Mine.Field]
Parts=Messages,Timers,Banner,Powers,Tooltip
```

不在列表中的棋子不会被绘制。游戏仍然会播放声音，聊天键仍然有效。

### 工具提示 <a id="tooltips"></a>

`Tooltip` 是光标处的小文本框。它在战场的`Parts=`列表中，但还不能被排除在外。

|关键|意义|原创|
| --- | --- | --- |
| `Hold` | `Cursor`，或屏幕的角落或边缘，以保留每个工具提示：与上面相同的九个单词 | `Cursor` |
| `X`, `Y` | 使用`Cursor`：距光标向右和向下多远。有一个角：距它有多远 | 12、16 |

```ini
[Mine.Tooltip]
Hold=BottomLeft
X=8
Y=8
```

## 添加按钮和文本 <a id="adding-buttons-and-text"></a>

布局可以添加自己的部分，有两种：单击时发出命令的按钮，以及显示值的文本。

给新零件命名，将名称放入`Side`或`Field`的`Parts=`中，并为其指定一个带有`Type=`的部分：

```ini
[Mine.Side]
Parts=Credits,Top,Radar,Middle,Cameos,Power,StopAll

[Mine.StopAll]
Type=Button
Command=StopObject
Label=GUI:Stop
X=10
Y=300

[Mine.Field]
Parts=Messages,Timers,Banner,Powers,Tooltip,Clock

[Mine.Clock]
Type=Text
Value=Time
Hold=TopRight
X=6
Y=6
```

这会在侧边栏中放置一个“停止”按钮，并将比赛时钟放置在战场的右上角。

|关键|意义|
| --- | --- |
| `Type` | `Button`或`Text`。 `Row`、`Column` 和 `CameoGrid` 如下 |
| `Command` | 对于按钮：单击会执行什么操作。请参阅[Commands](#commands) |
| `Label` | 对于没有图片的按钮：上面的文字。它是游戏字符串表中一行的名称，如`GUI:Stop`，并显示该行的文本；表中没有的名称显示为`MISSING:'name'`，就像游戏中其他地方一样（以及未加载表时的名称本身）。如果没有`Label`，按钮的标签就是它的命令的名称，以同样的方式查找 |
| `Art` | 对于按钮：其图片、SHP 文件，例如`mybutton.shp`。第 0 帧是按钮，第 1 帧是按住的按钮。它使用侧边栏的调色板 (`sidebar.pal`)，就像命令栏的按钮一样 |
| `Value` | 对于文本：它显示什么。请参阅[Values](#values) |
| `Hold` | `Side` 或`Field` 部件的角或边缘是从[On the battlefield](#on-the-battlefield) 的九个字测量的。 `TopLeft` 如果你忽略它 |
| `X`, `Y` | 该部件距离那里有多远？ |
| `Width`, `Height` | 零件的尺寸。如果不考虑的话，它就和它的文字或图片一样大。图片永远不会被拉伸 |

- 在`Side` 中，数字是侧边栏像素，并且部分随侧边栏大小选项进行缩放。在`Field` 中，它们是屏幕像素。
- 添加的部分将绘制在原始部分之上。文字的颜色与侧面文字的颜色相同。没有图片的按钮是一个带有标签的框框，战场上的文字是黑色的，就像计时器一样。
- 将按钮的图片文件放入 mod 文件夹中，或命名游戏自己的图片文件，例如 `button06.shp`。如果未找到该文件，该按钮将显示其标签。
- 不显示带有部分但不在 `Parts=` 列表中的零件。
- 新零件需要有自己的名称：而不是 `Money`、`Radar` 或其他原始零件的名称。

### 行和列 <a id="rows-and-columns"></a>

`Row` 或`Column` 保存按钮和文本并将它们一个接一个地放置，因此它们不需要自己的`X` 和`Y`：

```ini
[Mine.Field]
Parts=Messages,Timers,Banner,Powers,Tooltip,Orders

[Mine.Orders]
Type=Row
Hold=Bottom
Y=4
Gap=2
Parts=StopAll,GuardAll,Spread

[Mine.StopAll]
Type=Button
Command=Stop
Art=button08.shp

[Mine.GuardAll]
Type=Button
Command=Guard
Art=button06.shp

[Mine.Spread]
Type=Button
Command=ScatterObject
Label=TXT_SCATTER
```

这会将三个按钮并排放置在战场底部边缘的中间。

|关键|意义|
| --- | --- |
| `Type` | `Row`从左到右放置其部件，`Column`从上到下 |
| `Parts` | 它包含的按钮和文本，按顺序 |
| `Gap` | 一个部分与下一个部分之间的像素。 0 如果你忽略它 |
| `Hold`, `X`, `Y` | 行或列位于 `Side` 或 `Field` 中的位置，对于按钮 |
| `Width` 位于行，`Height` 位于列 | 当下一部分将通过时开始一个新行 |

- 零件仅出现在一个列表中：行或列，而不是`Side` 或`Field`。
- 在行或列内，不使用部件自己的`Hold`、`X` 和`Y`。 `Width` 和`Height` 仍然调整它的大小。
- 一行或一列还不能容纳另一行或另一列。

通过一行，您可以构建自己的命令栏。 `Screen`上的`Parts=Field,Side`保留原件，并使用酒吧自己的图片：`button00.shp`到`button10.shp`是`Team01`，`Team02`，`Team03`，`TypeSelect`，`Deploy`，`AttackMove`，`Guard`， `Beacon`、`Stop`、`PlanningMode` 和`Cheer`。

### 更多构建图片网格 <a id="more-grids-of-build-pictures"></a>

`CameoGrid` 在侧边栏中显示一个选项卡的构建图片，位于侧边栏自己的网格旁边：

```ini
[Mine.Side]
Parts=Credits,Top,Radar,Middle,Cameos,Power,Troops

[Mine.Troops]
Type=CameoGrid
Tab=Infantry
Columns=3
Rows=2
X=336
Y=1
```

|关键|意义|
| --- | --- |
| `Tab` | 显示其构建图片：`Building`、`Defense`、`Infantry` 或 `Vehicle` |
| `Columns` | 连续有多少张图片，1到8。如果省略的话侧边栏自己的编号 |
| `Rows` | 它显示多少行，1 到 60。2 如果省略 |
| `Hold`, `X`, `Y` | 它的第一张图片位于`Side`，至于按钮 |

- 它的工作方式类似于侧边栏自己的网格：单击以构建，右键单击以保持或取消，以及相同的工具提示、时钟和就绪标签。
- 鼠标滚轮在网格上滚动它，一行一个档次。它没有滚动按钮​​。
- 它只出现在 `Side` 中，并且没有自己的背景：图片会覆盖那里的任何内容。
- 它的图片和 `Cameos` 所说的一样大和间隔（`CellWidth`、`CellHeight`、`ColumnWidth`、`RowHeight`）。
- 要一次显示所有四个选项卡，请为每个选项卡添加一个网格。然后，您可以将 `Cameos` 从 `Side` 中删除，并将 `Tabs` 从 `Middle` 中删除。

### 命令 <a id="commands"></a>

按钮给出游戏已有的命令，就像您按下了它的键一样：

- 键盘文件 (`keyboardmd.ini`) 将键绑定到的任何名称：`StopObject`、`GuardObject`、`DeployObject`、`ScatterObject`、`ToggleRepair`、`ToggleSell`、`CenterBase`、`Options`、`PlaceBeacon`、`TeamSelect_1` 到`TeamSelect_10`、`TeamCreate_1` 到 `TeamCreate_10`、`StructureTab`、`InfantryTab` 以及其余的。它们是游戏键盘选项页面上的命令。
- `uimd.ini` 中的命令栏按钮名称：`Team01`、`Team02`、`Team03`、`TypeSelect`、`Deploy`、`AttackMove`、`Guard`、`Beacon`、`Stop`、`PlanningMode` 或 `Cheer`。然后该按钮将执行该栏按钮的操作。

仅在按住按键时才起作用的命令（例如 `CameraUp`）通过按钮不执行任何操作。

### 价值观 <a id="values"></a>

|价值|它显示了什么 |
| --- | --- |
| `Credits` | 你的钱，按照侧边栏的数字来计算 |
| `Power` | 你的基地所产生的力量 |
| `Drain` | 你的基地使用的力量 |
| `Name` | 您的玩家姓名 |
| `Time` | 比赛进行了多长时间 |
| `Kills` | 你摧毁了多少单位和建筑物 |
| `Losses` | 你失去了多少 |

## 玩家自己的布局 <a id="a-players-own-layout"></a>

玩家可以在比赛中移动零件，而无需编写文件。

1. 在匹配中，按 **编辑布局** 键：Ctrl+Alt+E（在 Mac 上为 Control+Option+E），除非您在键盘选项页面上更改了它。或者打开菜单，选择“**选项**”，然后选择“**界面**”，然后单击“**编辑布局**”。每个可以移动的部分都会有一个轮廓及其名称，并且战场中央会显示一个**保存**和**重置**按钮。
2. 用鼠标左键拖动零件。它跟随光标。
3. 单击**保存**以保留您移动的内容。在此之前，鼠标仅移动部分。

- **重置**将你方的部件放回模组所在的位置，或者原版游戏没有模组的位置。单击 **保存** 也保留它。
- 再次按该键或 Esc 键将结束且不保存：一切都会恢复到开始时的状态。

可以拖动的内容：侧边栏绘制的每个部分，从面板到按钮、选项卡、滚动按钮和地图图片；战场上的`Messages`、`Timers` 和`Banner`，每个都有一个小手柄；构建图片中的每个按钮、文本、行、列和网格都添加了布局。

游戏将您移动的内容保留在您自己的 `veraui.ini` 中，即 [VERA20k folder](modding.md#the-vera20k-folder) 中。它与 mod 的文件类型相同，因此您也可以使用此页面上的任意键手动编写它。

- 您的文件位于 mod 的上方。它只改变它写入的键；其他一切都保持原样。
- mod 提供布局的一侧会保留该布局，并且您的更改会在该布局的名称下进行： `[Low.Radar]` 对于名为 `Low` 的 mod 布局。无论有没有其他模组，这些更改都不会被使用。
- 当原始版本获得您自己的布局时，mod 留下的一侧名为`Own`，而一侧：`[OwnGDI.Radar]`。
- 重置和保存将您一侧的布局从文件中删除：其部分和为其命名的 `[Layouts]` 行，因此使用相同布局的另一侧也会被重置。当没有留下任何内容时，文件将被删除。您还可以手动删除某个部分或整个文件。
- 将侧边栏或命令栏放在另一个边缘上不是通过拖动来完成的：在文件中写入`Hold=`。

## 还没有 <a id="not-yet"></a>

内置文件为每个原始部件写入这些密钥，但此版本尚无法更改它们。您可以省略它们或写出原始值。任何其他值都会被跳过，游戏会告诉您。

|关键|它的用途是什么 |
| --- | --- |
| `Type` 原件 | 零件种类：`Screen`、`Battlefield`、`Box`、`Tooltip`、`Panel`、`Image`、`Text`、`Button`、`Tab`、`Radar`、`Minimap`、`CameoGrid`、 `PowerBar`或`CommandBar`。布局只能添加`Button`、`Text`、`Row`、`Column` 或`CameoGrid` |
| `Parts` on `Radar`, `Tabs`, `Cameos`, `Power` and `Bar` | `Parts`其中的部分：地图图片、四个选项卡和两个滚动按钮保持在原来的位置 |
| `Hold`, `Width`, `Height` | 零件的边缘和尺寸，用于侧边栏自己的零件和`Field`。 `Rest` 意味着剩下的 |
| 添加文本上的 `Font` 和 `Align` | 绘制文本所用的字体，以及文本在框中的位置 |
| `Frames`、`Palette`、`Color` 添加部分 | 添加的按钮的图片始终占据侧边栏调色板中的第 0 帧和第 1 帧；添加的部分的颜色设置为[Pictures and colours](#pictures-and-colours) |
| `Tab` 在原始选项卡上 | 另一个选项卡按钮条 |

三个大部件保留了它们的边缘：它们没有`X`或`Y`。命令栏不能位于左侧或右侧，并且其按钮也无法在此处更改。布局可以添加[buttons, text, rows, columns and grids of build pictures](#adding-buttons-and-text)，但还不能添加其他类型的部分，并且既不是原始部分也不是其中之一的部分将被跳过。

## 如果你犯了一个错误 <a id="if-you-make-a-mistake"></a>

文件中的错误永远不会停止游戏。

|在文件中 |游戏有什么作用 |
| --- | --- |
| 它不知道的钥匙或零件 | 跳过它 |
| 非整数的值 | 跳过它并保留原来的 |
| 太大或太小的数字 | 使用允许的最接近的数字 |
| 一个 `Parts=` 列表，其名称不是任何部分，或者是在其他地方保存的部分 | 跳过该名称并保留列表的其余部分 |
| 带有 `Command=` 的按钮游戏中没有，或者带有 `Value=` 的文本不显示 | 留下那部分 |
| 文件中没有`[Layouts]` 中命名的布局 | 保留该侧原有接口 |
| 一个没有命名的 `Base=`，或者 `Base=` 循环的行 | 改为从侧面原有界面入手 |
| `@` and a word that is not `Allied`, `Soviet` or `Yuri` | 跳过该键 |

当比赛开始时，会出现一条消息，指出被跳过的第一行。它们全部位于[VERA20k folder](modding.md#the-vera20k-folder) 中的`logs/ra2.log` 中：搜索`VERAUI.INI`。

大写在此文件中不计算在内：`rowheight=` 的工作方式与`RowHeight=` 类似。在游戏的其他 INI 文件中，它们确实很重要。

## 与Phobos <a id="with-phobos"></a>

在带有[Phobos](phobos.md)的构建中，一方的[`Sidebar.GDIPositions=`](phobos-sidebar-gdi.md)仍然选择该方是从盟军号码还是苏联号码开始。然后布局的数字位于顶部。

Phobos自己的一列超级武器按钮位于战场的左边缘，在左侧的侧边栏旁边。布局用[`Powers`](#on-the-battlefield)移动它。
