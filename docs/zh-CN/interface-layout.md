---
layout: default
title: "界面布局（`veraui.ini`）"
lang: zh-CN
---

# 界面布局（`veraui.ini`）

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

mod 可以用名为 `veraui.ini` 的文件来布局比赛屏幕：把侧边栏放到屏幕任意边缘，把命令栏移到顶部或干脆不要，移动侧边栏的部件、省略部件，改动建造图标的列数和侧边栏尺寸，摆放消息、计时器、横幅和工具提示，并添加自己的按钮和文本。没有该文件时，游戏外观与原版完全一致。

玩家也可以在游戏内[拖动部件](#a-players-own-layout)，把自己的摆放保留在任何 mod 布局之上。

## 文件去向

把 `veraui.ini` 放进 [mod 文件夹](modding.md#the-mods-folder)，与其他文件放在一起，或放进 mod 的 `expandmdNN.mix`。[游戏文件夹](modding.md#the-game-folder)里的 `veraui.ini` 同样有效，无论有没有 mod；mod 自己的文件优先。改动后重启游戏。

该文件只改变你看到的内容。在线玩家不需要相同的文件，它也不在比赛比对的文件之列。打进存档后它就成为存档的一部分，比赛会像比对 mod 文件夹中其他文件一样比对它。

旧版 VERA20k 不读取该文件，或跳过不认识的键并提示玩家。若你的 mod 需要该布局，请在 mod 的 [`mod.ini`](modding.md#modini) 中用 `Needs=` 声明。

每个布局都从原版界面开始，而原版界面本身就是游戏内置的 `veraui.ini`：[`src/ui/veraui_default.ini`](../../src/ui/veraui_default.ini)。它列出比赛屏幕的每个部件及其类型、位置、图片和命令。其 `GDI` 布局是盟军界面，`Nod` 布局是苏联和尤里使用的界面，写法是相对 `GDI` 的改动。其中每个值都是原版值，你的文件会覆盖它。

[`docs/examples/veraui.ini`](../examples/veraui.ini) 是可直接复制的示例，含三个布局，均使用原版图片：

- 盟军得到镜像屏幕：侧边栏在左，命令栏在顶，修复与出售互换、外交与选项互换，选项卡从右到左。
- 苏联的侧边栏沿屏幕底部摆放，面板并排；布局自带的两个按钮、比赛时钟和第二个建造图标网格中，网格始终显示步兵。
- 尤里得到更宽的侧边栏，含三列建造图标且没有顶部按钮，需要自备更宽的图片才显得完整。其计时器位于战场右上角，工具提示留在屏幕一角。

## 一个小例子

```ini
[Layouts]
GDI=Mine

[Mine.Radar]
Y=52

[Mine.Repair]
X=33
```

这会把盟军雷达下移 4 像素，并把修复按钮移到苏联的位置。其余一切不变。

## 更新旧布局

游戏读取现有文件时不做转换。若你的 mod 或手工编辑的玩家文件用了旧键，请在现有布局名下的部件中更新。下例使用 `Mine`。

| 旧文件中的写法 | 现在应写 |
| --- | --- |
| `[Mine] Version=1` | 删除 `Version`。若 mod 需要游戏版本，请在 `mod.ini` 中用 `Needs=`。 |
| `[Mine] Parts=Field,Side` | 把 `Parts=Field,Side` 移到 `[Mine.Screen]`，以继续隐藏命令栏。 |
| `[Mine.Radar] MapX`, `MapY`, `MapWidth`, `MapHeight` | 把这些值移到 `[Mine.Minimap]` 的 `X`、`Y`、`Width`、`Height`。雷达框自身的 `X` 和 `Y` 留在 `[Mine.Radar]`。 |
| `[Mine.Tabs] Step` | 保留选项卡组的 `X` 和 `Y`。把 `Mine.Buildings`、`Mine.Defenses`、`Mine.Infantry`、`Mine.Vehicles` 的 `X` 分别设为 0、一步、两步、三步。`Step=-29` 时这些值是 `0`、`-29`、`-58`、`-87`。 |
| `[Mine.Cameos] ScrollX`, `ScrollY`, `ScrollStep` | 在 `[Mine.ScrollDown]` 中把 `X` 设为 `ScrollX`；在 `[Mine.ScrollUp]` 中把 `X` 设为 `ScrollX + ScrollStep`。两个按钮的 `Y` 都设为 `ScrollY`。旧默认值为 `ScrollX=39`、`ScrollY=7`，盟军位置步长 46，苏联和尤里位置步长 45。 |
| `[Mine.Field] Parts` | 在显式列表中包含 `Tooltip`。原先的 `Parts=None` 改用 `Parts=Tooltip`。 |
| 添加的按钮带 `Label=Stop` | 用 `Label=GUI:Stop` 显示译后的词。字符串表中没有匹配条目的字面 `Stop` 会显示为 `MISSING:'Stop'`。 |

若你在原版部件上写了 `Type`，可以省略它并继承其类型。若添加的部件与新的内置部件同名（如 `Minimap` 或 `Vehicles`），请在该部件的小节及其父部件的 `Parts` 列表中同时改名。

旧 **编辑布局** 命令保存的位置已经是部件名下的 `X` 和 `Y`，例如 `[OwnGDI.Radar]`。布局和部件保持原名时，这些位置仍然有效。若 mod 改了其中任一名称，请更新玩家文件中的该小节，或再次拖动该部件并保存。

## 哪一方使用哪个布局

`[Layouts]` 为每一方各一行：先是方名，再是你给其布局起的名字。

```ini
[Layouts]
GDI=Mine
Nod=Mine
Default=Plain
```

- 方名是 `rulesmd.ini` 中 `[Sides]` 下的名称。原版游戏中，`GDI` 是盟军，`Nod` 是苏联，`ThirdSide` 是尤里。
- `Default=` 适用于没有自己那一行的每一方。
- 既没有自己那一行、也没有 `Default=` 的一方保留原版界面。
- 多个方可以共用一个布局。

## 一个布局

布局是一棵部件树。每个部件有一个以布局名和部件名命名的段，中间用点分隔：`[Mine.Radar]`。其键就是该部件的属性：

| 键 | 含义 |
| --- | --- |
| `Type` | 部件类型。它决定该部件还能有哪些键 |
| `Parts` | 它内部的部件，按绘制顺序 |
| `X`, `Y` | 它在所属部件中的位置 |
| `Art`, `Frames`, `Palette`, `Color` | 其图片和颜色。见[图片和颜色](#pictures-and-colours) |

布局从使用它那一方的原版界面开始。你只写要改的内容：写入的键替换该部件的对应键，其余所有键保持不变。

所有数字都是原版侧边栏的像素，侧边栏宽 168。游戏中的侧边栏尺寸选项会放大整个界面，包括你的布局。

### 从另一个布局或部件开始

布局自己的段 `[Mine]` 只有一个键 `Base=`：它起始的布局。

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

`LeftLow` 就是 `Left`，但雷达下移 12 像素。没有 `Base=` 的布局从使用它那一方的原版界面开始：盟军用 `GDI`，苏联和尤里用 `Nod`。这两个名字也可以写进 `Base=`。

部件也可以有 `Base=`：布局中另一个部件的名字。该部件未写入的每个键都来自那个部件。原版的选项卡和按钮就用了它，因此 `Options` 是 `Diplomacy`，但有自己的位置、图片和命令。

### 某一方自己的图片

键名后带 `@` 和一方名称，就只对该方有效：`Art@Yuri=radary.shp` 是尤里的雷达帧。三个方名是 `Allied`、`Soviet` 和 `Yuri`；不带 `@` 的键适用于没有自己那一行的每一方。

### 图片和颜色 <a id="pictures-and-colours"></a>

原版部件绘制其图片键所指的 SHP 文件。`Art=` 是部件自身的图片。建造图标还有四个：每行之后的 `RowArt=`、没有可建造内容的那一行之后的 `EmptyRowArt=`、最后一行之下的 `EndArt=`，以及再往下的 `FootArt=`。写入键即可改用自己的文件：

```ini
[Layouts]
Default=Mine

[Mine.Repair]
Art=myrepair.shp

[Mine.Radar]
Art@Soviet=myradar.shp
Palette@Soviet=myradar.pal
```

- 文件可以散放在游戏或 mod 文件夹中，也可以放在 MIX 里。
- 图片用侧边栏调色板（`sidebar.pal`）绘制。带 `Palette=` 的部件用该调色板绘制，雷达就是这样。
- `Frames=` 按顺序列出部件使用的帧。原版修复按钮有 `Idle,On,Disabled,Flash,FlashOn`：你的文件需要这五帧。文件缺少的帧会绘制第 0 帧，或什么都不画。
- 游戏找不到的文件会保留原版图片。游戏日志会指出文件名。
- 内置文件为某一方写入的键，会压过你不带 `@` 的键。尤里的雷达是 `Art@Yuri=radary.shp`，所以要改尤里的雷达得写 `Art@Yuri=`。
- 每一方的侧边栏使用该方布局的图片。它们随比赛从 mod 文件加载：玩家自己的文件改不了它们。

颜色有名称。内置文件命名该方的文字颜色：

```ini
[Colors]
SideText=164,210,255
SideText@Soviet=255,255,0
SideText@Yuri=255,255,0
```

文件中的 `[Colors]` 段会修改这些颜色并添加你自己的名称。颜色写作 `r,g,b` 或 `r,g,b,a`，每项 0 到 255，带 `@` 和一方名时只对该方有效。部件的颜色键可以引用颜色名，也可以直接写 `r,g,b`：

| 部件 | 键 | 它给什么上色 |
| --- | --- | --- |
| `Money` | `Color` | 金钱、地图图片的边框，以及叠加在战场上的文字 |
| `Cameos` | `LabelColor` | 建造图标的标签和鼠标所指图标的边框，以及添加到侧边栏的按钮和文本 |

两者在内置文件中都是 `SideText`，因此改 `SideText` 会同时改两者：

```ini
[Colors]
SideText@Soviet=255,96,64

[Mine.Cameos]
LabelColor=255,255,255
```

### 按钮和金钱

原版按钮可以发出另一条命令：`Diplomacy`、`Options`、`Repair`、`Sell`、`ScrollDown` 或 `ScrollUp` 上的 `Command=` 可以取[命令](#commands)中的任意名称。点击后发出该命令，而不是按钮自身的命令；图片以及按下、平时的显示方式保持不变。

```ini
[Mine.Repair]
Command=StopObject
```

金钱数字可以显示另一个值，并站在底板上的其他位置：

| 键 | 含义 | 原版 |
| --- | --- | --- |
| `Value` | 显示什么：[值](#values)之一 | `Credits`。观战者显示比赛已进行了多久 |
| `Align` | 底板上的 `Left`、`Center` 或 `Right` | `Center` |

两个键都可以带 `@` 和一方名，写法同图片。游戏没有的命令或值会保留原版。

## 屏幕

屏幕分为三个大部件：

| 部件 | 它是什么 |
| --- | --- |
| `Field` | 战场 |
| `Side` | 侧边栏 |
| `Bar` | 命令栏：原版屏幕底部的一排按钮 |

侧边栏先占屏幕的一条边。命令栏占用剩余部分的顶部或底部，战场得到其余部分。

| 部件 | 键 | 含义 | 原版 |
| --- | --- | --- | --- |
| `Side` | `Hold` | 侧边栏所在的边：`Left`、`Right`、`Top` 或 `Bottom` | `Right` |
| `Side` | `Width` | 左侧或右侧侧边栏的宽度。16 或更大 | 168 |
| `Side` | `Height` | 顶部或底部侧边栏的高度。16 或更大 | 168 |
| `Side` | `Float` | `yes` 把侧边栏铺在战场上：战场和命令栏随后使用其下方的整个屏幕 | `no` |
| `Bar` | `Hold` | 命令栏所在的边：`Top` 或 `Bottom` | `Bottom` |

这会把侧边栏放在左边，命令栏放在顶部：

```ini
[Mine.Side]
Hold=Left

[Mine.Bar]
Hold=Top
```

屏幕本身是 `Screen` 部件。没有命令栏的屏幕把它从 `Screen` 的 `Parts=` 中省略：

```ini
[Mine.Screen]
Parts=Field,Side
```

此时按钮消失，但快捷键仍然有效。`Field` 和 `Side` 还不能省略。

### 顶部或底部的侧边栏

侧边栏在左或右时与屏幕同高、宽为 `Width`；在顶或底时与屏幕同宽、高为 `Height`。

其部件不会自动重排。每个部件仍在 `X`、`Y` 指定的位置，从侧边栏左上角量起；因此底部侧边栏需要给原本会挂在它下方的部件安排新位置：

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

金钱、顶部按钮和雷达留在前 168 像素内。带修复、出售和选项卡的面板移到它们旁边，建造图标再往外移。侧边栏按高度能容纳多少行建造图标就显示多少行：此处为两行。

没有部件绘制的地方，侧边栏为黑色。自备的更宽图片会填满它。

## 部件及其位置

`X` 和 `Y` 表示部件左上角的位置，从它所属部件的左上角量起。移动某个部件时，它内部的部件随之移动。

| 部件 | 它是什么 | 内部 | 原版 `X`、`Y`（盟军） | 原版 `X`、`Y`（苏联、尤里） |
| --- | --- | --- | --- | --- |
| `Credits` | 金钱后的底板（`credits.shp`） | `Side` | 0, 0 | 0, 0 |
| `Money` | 金钱数字。其 `X` 从底板中央量起 | `Credits` | 0, 2 | 0, 2 |
| `Top` | 两个顶部按钮后的条带（`top.shp`） | `Side` | 0, 16 | 0, 16 |
| `Diplomacy` | 外交按钮（`diplobtn.shp`） | `Top` | 11, 4 | 14, 5 |
| `Options` | 选项按钮（`optbtn.shp`） | `Top` | 83, 4 | 86, 5 |
| `Radar` | 雷达框（`radar.shp`） | `Side` | 0, 48 | 0, 48 |
| `Minimap` | 框内的地图图片 | `Radar` | 16, 1 | 16, 1 |
| `Middle` | 修复、出售和选项卡后的面板（`side1.shp`） | `Side` | 0, 158 | 0, 158 |
| `Repair` | 修复按钮（`repair.shp`） | `Middle` | 20, 8 | 33, 7 |
| `Sell` | 出售按钮（`sell.shp`） | `Middle` | 84, 8 | 85, 7 |
| `Tabs` | 四个选项卡按钮 | `Middle` | 26, 39 | 20, 39 |
| `Buildings`、`Defenses`、`Infantry`、`Vehicles` | 每个一个选项卡按钮（`tab00.shp` 到 `tab03.shp`） | `Tabs` | 横向 0、29、58、87，纵向 0 | 横向 0、32、64、96，纵向 0 |
| `Cameos` | 建造图标、其后的行（`side2.shp`）及其下方的部件（`side3.shp`） | `Side` | 0, 227 | 0, 227 |
| `ScrollDown`、`ScrollUp` | 两个滚动按钮（`r-dn.shp`、`r-up.shp`），从最后一行的底部量起 | `Cameos` | 39、7 和 85、7 | 39、7 和 84、7 |
| `Power` | 电力条。与建造图标各行同高 | `Side` | 5, 227 | 0, 227 |

`Side` 就是侧边栏本身。

有些部件还有更多键：

| 部件 | 键 | 含义 | 盟军 | 苏联、尤里 |
| --- | --- | --- | --- | --- |
| `Minimap` | `Width`, `Height` | 地图图片的尺寸 | 140, 108 | 140, 108 |
| `Cameos` | `Columns` | 每行多少张建造图标。1 到 8 | 2 | 2 |
| `Cameos` | `CellWidth`, `CellHeight` | 单张建造图标的尺寸 | 60, 48 | 60, 48 |
| `Cameos` | `CellX`, `CellY` | 第一张建造图标的位置，从部件左上角量起 | 22, 1 | 22, 1 |
| `Cameos` | `ColumnWidth` | 从一列左边缘到下一列左边缘 | 63 | 64 |
| `Cameos` | `RowHeight` | 从一行顶部到下一行顶部。它也决定侧边栏能容纳多少行。16 或更大 | 50 | 50 |
| `Cameos` | `Footer` | 最后一行下方留空的高度，供滚动按钮使用 | 33 | 25 |
| `Power` | `Step` | 电力条每一小段的高度 | 3 | 3 |

每个选项卡和每个滚动按钮都在各自的 `X`、`Y` 处。以下让选项卡从右到左排列：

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

尺寸来自你的图片：

- 按钮或选项卡与其图片一样大。
- 建造图标后的行按 `side2.shp` 的高度重复。若你的图片高度不是 50，请把 `RowHeight` 设为相同高度。
- 图片永远不会被拉伸。更宽的侧边栏或更多列，需要自备更宽的图片垫在后面。

## 省略部件

容纳其他部件的部件上的 `Parts=` 指明它拥有其中哪些。不在列表中的部件不绘制、不响应点击，其内部部件也一起消失。原版列表为：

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

以下布局没有顶部条带，也没有出售按钮：

```ini
[Mine.Side]
Parts=Credits,Radar,Middle,Cameos,Power

[Mine.Middle]
Parts=Repair,Tabs
```

- 顺序即绘制顺序：两个面板重叠时，后绘制的在上。按钮和选项卡始终位于面板之前。
- `Parts=None` 保留部件但清空它：`[Mine.Top]` 配 `Parts=None` 会绘制没有按钮的条带。
- 列表只能列出原版在该处容纳的部件。`Sell` 还不能从 `Middle` 移到 `Top`。
- 省略部件只是把它移出屏幕。修复、出售、选项卡和选项的快捷键仍然有效，雷达也仍会带声音开关。

## 在战场上 <a id="on-the-battlefield"></a>

战场有四个自己的部件：

| 部件 | 它是什么 | 它位于哪里 |
| --- | --- | --- |
| `Messages` | 左上角的文字行：聊天、EVA 和任务文本 | 从其框的左上角开始。每行与框同宽 |
| `Timers` | 超级武器和任务计时器 | 从其框的右下角向上堆叠 |
| `Banner` | 表示胜利或失败的图片或文字 | 在其框的中央 |
| `Powers` | mod 开启时 [Phobos](phobos.md) 的超级武器按钮列 | 战场左边缘 |

`Messages`、`Timers` 和 `Banner` 在战场内各有一个框。原版中框就是整个战场。以下键移动并调整其大小：

| 键 | 含义 | 原版 |
| --- | --- | --- |
| `Hold` | 框所依据的战场角或边：`TopLeft`、`Top`、`TopRight`、`Left`、`Middle`、`Right`、`BottomLeft`、`Bottom` 或 `BottomRight` | `TopLeft` |
| `X`, `Y` | 框从该处向内多远开始 | 0, 0 |
| `Width`, `Height` | 框的尺寸。`Rest` 表示战场剩余部分 | `Rest` |

这些数字是屏幕像素。侧边栏尺寸选项不会缩放这些部件。

以下给计时器一个位于战场顶部、高 120、下移 8 像素的框：

```ini
[Mine.Timers]
Hold=TopRight
Y=8
Height=120
```

计时器从框的右下角向上堆叠，因此第一个位于右边缘向下 128 像素处，后续的在其上方。

以下让消息从 180 像素处开始，避开浮在左侧的侧边栏：

```ini
[Mine.Messages]
X=180
```

`Powers` 没有框。其 `X`、`Y` 把该列从自身位置向右、向下移动。

战场的 `Parts=` 指明它拥有四个中的哪些，以及工具提示：

```ini
[Mine.Field]
Parts=Messages,Timers,Banner,Powers,Tooltip
```

不在列表中的部件不绘制。游戏仍会播放其声音，聊天键也仍然有效。

### 工具提示

`Tooltip` 是光标处的小文本框。它在战场的 `Parts=` 列表中；不含它的列表不绘制工具提示。

| 键 | 含义 | 原版 |
| --- | --- | --- |
| `Hold` | `Cursor`，或屏幕的角/边，用来把每个工具提示限制在其中：同样是上面九个词 | `Cursor` |
| `X`, `Y` | 用 `Cursor` 时：从光标向右、向下多远。用角时：从该角向内多远 | 12, 16 |

```ini
[Mine.Tooltip]
Hold=BottomLeft
X=8
Y=8
```

## 添加按钮和文本 <a id="adding-buttons-and-text"></a>

布局可以添加自己的部件，分两种：点击后发出命令的按钮，以及显示值的文本。

给新部件起名，把名字放进 `Side` 或 `Field` 的 `Parts=`，并为它写一个带 `Type=` 的段：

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

这会在侧边栏放一个停止按钮，并把比赛时钟放在战场右上角。

| 键 | 含义 |
| --- | --- |
| `Type` | `Button` 或 `Text`。`Row`、`Column` 和 `CameoGrid` 见下文 |
| `Command` | 对按钮：点击执行什么。见[命令](#commands) |
| `Label` | 对没有图片的按钮：上面的文字。它是游戏字符串表中某一行的名称（如 `GUI:Stop`），显示该行文本；表中没有的名称显示为 `MISSING:'name'`，与游戏其他地方相同（未加载字符串表时则显示名称本身）。没有 `Label` 时，按钮标签是其命令名，按同样方式查找 |
| `Art` | 对按钮：其图片，例如 `mybutton.shp` 这样的 SHP 文件。第 0 帧是按钮，第 1 帧是按下状态。它使用侧边栏调色板（`sidebar.pal`），与命令栏按钮相同 |
| `Value` | 对文本：显示什么。见[值](#values) |
| `Hold` | `Side` 或 `Field` 部件的角或边，取[战场](#on-the-battlefield)中的九个词。省略时为 `TopLeft` |
| `X`, `Y` | 部件从该处向内多远 |
| `Width`, `Height` | 部件尺寸。省略时与文字或图片一样大。图片永远不会被拉伸 |

- 在 `Side` 中数字是侧边栏像素，部件会随侧边栏尺寸选项缩放。在 `Field` 中是屏幕像素。
- 添加的部件绘制在原版部件之上。文字使用该方文字的颜色。没有图片的按钮是带边框的方框，标签在框内；战场上的文本站在黑色背景上，与计时器相同。
- 把按钮图片文件放进 mod 文件夹，或使用游戏自带的文件（如 `button06.shp`）。找不到文件时，按钮改为显示其标签。
- 有段但不在任何 `Parts=` 列表中的部件不会显示。
- 新部件要有自己的名字：不能叫 `Money`、`Radar` 或其他原版部件的名字。

### 行和列

`Row` 或 `Column` 容纳按钮和文本，并把它们依次摆放，因此它们不需要自己的 `X`、`Y`：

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

这会把三个按钮并排放在战场底边中央。

| 键 | 含义 |
| --- | --- |
| `Type` | `Row` 从左到右摆放部件，`Column` 从上到下 |
| `Parts` | 它容纳的按钮和文本，按顺序 |
| `Gap` | 相邻部件之间的像素。省略时为 0 |
| `Hold`, `X`, `Y` | 行或列在 `Side` 或 `Field` 中的位置，写法同按钮 |
| 行上的 `Width`、列上的 `Height` | 下一个部件会越过它时另起一行 |

- 部件只能出现在一个列表中：行或列的列表，不能再同时出现在 `Side` 或 `Field` 的列表中。
- 在行或列内，部件自己的 `Hold`、`X`、`Y` 不生效。`Width` 和 `Height` 仍会调整其大小。
- 行或列还不能容纳另一个行或列。

用一行可以搭出自己的命令栏。在 `Screen` 上写 `Parts=Field,Side` 省掉原版命令栏，并使用命令栏自带的图片：`button00.shp` 到 `button10.shp` 依次是 `Team01`、`Team02`、`Team03`、`TypeSelect`、`Deploy`、`AttackMove`、`Guard`、`Beacon`、`Stop`、`PlanningMode` 和 `Cheer`。

### 更多建造图标网格

`CameoGrid` 在侧边栏中显示某个选项卡的建造图标，位于侧边栏自带网格的旁边：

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

| 键 | 含义 |
| --- | --- |
| `Tab` | 显示哪个选项卡的建造图标：`Building`、`Defense`、`Infantry` 或 `Vehicle` |
| `Columns` | 每行多少张图片，1 到 8。省略时用侧边栏自带的列数 |
| `Rows` | 显示多少行，1 到 60。省略时为 2 |
| `Hold`, `X`, `Y` | 第一张图片在 `Side` 中的位置，写法同按钮 |

- 它的工作方式与侧边栏自带网格相同：点击建造，右键按住或取消，工具提示、时钟和就绪标签也相同。
- 鼠标滚轮在网格上滚动，一格一行。它没有滚动按钮。
- 它只能放在 `Side` 中，且没有自己的背景：图片直接画在该处已有内容之上。
- 图片的大小和间距与 `Cameos` 的设定相同（`CellWidth`、`CellHeight`、`ColumnWidth`、`RowHeight`）。
- 要同时显示四个选项卡，就为每个选项卡各加一个网格。然后可以把 `Cameos` 从 `Side` 中省略，把 `Tabs` 从 `Middle` 中省略。

### 命令 <a id="commands"></a>

按钮发出游戏已有的命令，就像你按下了对应按键：

- 键盘文件（`keyboardmd.ini`）绑定到按键的任意名称：`StopObject`、`GuardObject`、`DeployObject`、`ScatterObject`、`ToggleRepair`、`ToggleSell`、`CenterBase`、`Options`、`PlaceBeacon`、`TeamSelect_1` 到 `TeamSelect_10`、`TeamCreate_1` 到 `TeamCreate_10`、`StructureTab`、`InfantryTab` 等。它们就是游戏键盘选项页上的命令。
- `uimd.ini` 中命令栏按钮的名称：`Team01`、`Team02`、`Team03`、`TypeSelect`、`Deploy`、`AttackMove`、`Guard`、`Beacon`、`Stop`、`PlanningMode` 或 `Cheer`。按钮随后执行该命令栏按钮的动作。

只在按住按键时才生效的命令（如 `CameraUp`）用按钮不会做任何事。

### 值 <a id="values"></a>

| 值 | 它显示什么 |
| --- | --- |
| `Credits` | 你的金钱，按侧边栏数字的计数方式 |
| `Power` | 基地产生的电力 |
| `Drain` | 基地消耗的电力 |
| `Name` | 你的玩家名 |
| `Time` | 比赛已进行了多久 |
| `Kills` | 你摧毁的单位和建筑数 |
| `Losses` | 你损失的数量 |

## 玩家自己的布局 <a id="a-players-own-layout"></a>

玩家可以在比赛中移动部件，无需写文件。

1. 比赛中按 **编辑布局** 键：Ctrl+Alt+E（Mac 上为 Control+Option+E），除非你在键盘选项页改过。也可以打开菜单，选择 **选项**，再选 **界面**，然后点 **编辑布局**。每个可移动部件都会显示轮廓和名称，战场中央出现 **保存** 和 **重置** 按钮。
2. 用鼠标左键拖动部件。它会跟随光标。
3. 点 **保存** 保留移动结果。在此之前，鼠标只会移动部件。

- **重置** 把你这一方的部件放回 mod 设定的位置，没有 mod 时放回原版位置。点 **保存** 也会保留重置结果。
- 再按一次该键或按 Esc 会不保存退出：一切恢复到开始时的状态。

可拖动的部件：侧边栏中所有会绘制的部件，从面板到按钮、选项卡、滚动按钮和地图图片；战场上的 `Messages`、`Timers` 和 `Banner`，各自通过所在位置的小手柄拖动；以及布局添加的每个按钮、文本、行、列和建造图标网格。

游戏把你移动的结果保存在自己的 `veraui.ini` 中，位于 [VERA20k 文件夹](modding.md#the-vera20k-folder)。它与 mod 的文件同类，因此你也可以用本页任意键手工编写。

- 你的文件覆盖在 mod 文件之上。它只改自己写入的键；其余一切保持 mod 的设定。
- mod 为某一方提供了布局时，该方保留该布局，你的改动记在该布局名下：名为 `Low` 的 mod 布局对应 `[Low.Radar]`。换用其他 mod 或不用 mod 时，这些改动不会被使用。
- mod 保持原版的一方会得到你自己的布局，名为 `Own` 加方名：`[OwnGDI.Radar]`。
- 重置和保存会把你这一方的布局从文件中移除：其各段以及 `[Layouts]` 中给它命名的行，因此使用同一布局的另一方也会被重置。什么都不剩时，文件会被删除。你也可以手工删除某个段或整个文件。
- 把侧边栏或命令栏放到另一条边不能靠拖动：要在文件里写 `Hold=`。

## 尚未支持

内置文件为每个原版部件写入以下键，但本版本还不能修改它们。你可以省略，或写出原版值。其他值会被跳过，游戏会提示你。

| 键 | 用途 |
| --- | --- |
| 原版部件上的 `Type` | 部件类型：`Screen`、`Battlefield`、`Box`、`Tooltip`、`Panel`、`Image`、`Text`、`Button`、`Tab`、`Radar`、`Minimap`、`CameoGrid`、`PowerBar` 或 `CommandBar`。布局只能添加 `Button`、`Text`、`Row`、`Column` 或 `CameoGrid` |
| `Radar`、`Tabs`、`Cameos`、`Power` 和 `Bar` 上的 `Parts` | 它们内部的部件：地图图片、四个选项卡和两个滚动按钮都留在原位 |
| `Hold`, `Width`, `Height` | 部件的边和尺寸，用于侧边栏自带部件和 `Field`。`Rest` 表示剩余部分 |
| 添加文本上的 `Font` 和 `Align` | 绘制文本所用的字体，以及文字在框中的位置 |
| 添加部件上的 `Frames`、`Palette`、`Color` | 添加的按钮图片始终取侧边栏调色板的第 0、1 帧；添加部件的颜色按[图片和颜色](#pictures-and-colours)设置 |
| 原版选项卡上的 `Tab` | 选项卡按钮的另一条带 |

三个大部件保留各自的边：它们没有 `X` 或 `Y`。命令栏不能放在左侧或右侧，其按钮目前也不能在此修改。布局可以添加[按钮、文本、行、列和建造图标网格](#adding-buttons-and-text)，但还不能添加其他类型的部件；既不是原版部件、也不属于上述类型的段会被跳过。

## 如果你写错了

文件中的错误永远不会让游戏停止。

| 文件中的情况 | 游戏会怎么做 |
| --- | --- |
| 不认识的键或部件 | 跳过 |
| 不是整数的值 | 跳过并保留原值 |
| 过大或过小的数字 | 使用允许范围内最接近的数字 |
| `Parts=` 列表中的名称不是任何部件，或该部件被放在别处 | 跳过该名称，保留列表其余部分 |
| 按钮的 `Command=` 游戏没有，或文本的 `Value=` 不显示 | 省略该部件 |
| `[Layouts]` 中命名的布局在文件中不存在 | 该方保留原版界面 |
| `Base=` 没有指向任何布局，或 `Base=` 行形成循环 | 改从该方的原版界面开始 |
| `@` 后的词不是 `Allied`、`Soviet` 或 `Yuri` | 跳过该键 |

比赛开始时，会有一条消息指出第一个被跳过的行。所有被跳过的行都在 [VERA20k 文件夹](modding.md#the-vera20k-folder)的 `logs/ra2.log` 中：搜索 `VERAUI.INI`。

本文件不区分大小写：`rowheight=` 与 `RowHeight=` 效果相同。游戏的其他 INI 文件则区分大小写。

## 与 Phobos 搭配

在带 [Phobos](phobos.md) 的构建中，某一方的 [`Sidebar.GDIPositions=`](phobos-sidebar-gdi.md) 仍决定该方从盟军数字还是苏联数字开始。布局中的数字再叠加在其上。

Phobos 自己的超级武器按钮列位于战场左边缘，紧挨左侧的侧边栏。布局用 [`Powers`](#on-the-battlefield) 移动它。
