---
layout: default
title: "随机地图附加内容"
lang: zh-CN
---

# 随机地图附加内容 <a id="random-map-extras"></a>

[English](../random-map-extras.md) · **简体中文** · [Deutsch](../de/random-map-extras.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


适用于小冲突、局域网和在线房间的 VERA 功能；原版游戏没有这样的观点。

在“生成地图”对话框中，“高级”按钮从“基本”到“**高级**”，然后到“**附加**”。高级视图一次显示七个滑块；它自己的垂直滚动条（箭头或拖动）将剩余的六个滚动到视图中。附加视图具有用于共享地图的工具以及添加到生成器制作的地图的选项。每个选择都从“原始”或“关闭”开始，所有这些选项的地图都与以前相同。在房间中，主持人的额外人员会使用随机地图的选项进行旅行，并且每个玩家的游戏都会根据这些选项构建相同的地图。

生成地图后，单击**保存**并为其命名。要稍后播放，请打开 **选择地图 → 随机地图**，选择其名称并单击 **使用地图**。 VERA 在`Maps/Random Maps/` 中保存新的存档。选择地图中的文件夹还列出了早期版本保存的种子。

## 高级——构建滑块 <a id="advanced-building-sliders"></a>

三个 VERA 滑块在最初的七个滑块之后打开高级滚动范围。全部都是 0..100 并且默认为 0，这使得原始生成器的行为保持不变：

|滑块|它有什么作用 |
|---|---|
| 科技大楼 | 0 保留中立科技建筑的原始随机计数；座位越高，座位越多，最多可达40个。 |
| 废弃 | 中立的、无动力的战斗建筑——建筑场、营房、战斗实验室和战争工厂——位于远离起点的空地上，取自现行规则的`[AI]`建造列表。 |
| 伤害 | 随机损坏整个地图上的每个中立建筑。对于饱受战争蹂躏的城市来说，较高的数值会毁坏更多的建筑物，并使它们的生命值较低。 |

被遗弃的设备总是断电且损坏。损害适用于科技建筑、城镇、农场和废弃建筑；当它与额外战争伤害重叠时，健康状况越差获胜。这三个都保存在`.SED`（`VeraTechBuildings`、`VeraDerelicts`、`VeraDamage`）中并乘坐共享代码；读回它们存在之前的代码，所有三个都为 0。

科技建筑滑块保留种子的原始位置，并根据要求的总数添加开放地面上的建筑物。在拥挤的地图上，可能容纳的人更少。废弃开始断电；科技建筑和城镇保持平常的电力。

## 高级 — 中性脚滑块 <a id="advanced-neutral-foot-sliders"></a>

在高级滚动范围内的构建滑块之后，还有另外三个 VERA 滑块。全部都是 0..100，默认为 0，不会添加任何内容。每个单位都将英尺大小的单位散布在清澈的空地上——并且，对于规则规定的类型，只能站在水面上、公海上——远离起点，在**中立**房屋上，远离自己的随机溪流。对象共享可用空间。种子保留其地形、矿石和起始点。

|滑块|它有什么作用 |
|---|---|
| 平民 | 添加民用步兵和民用车辆（`Civilian=yes`，或无法在多人游戏中启动的`TechLevel=-1`车辆——城镇已经使用的公共汽车、出租车和卡车）。 0 只保留原来城镇的人流量。 |
| 动物 | 分散规则的`Name=Animal …`单位：牛、熊、猴子、骆驼和恐龙。只在水里生活的物种，例如勃朗特 (`MovementZone=Water`)，会进入大海。 |
| 中立捍卫者 | 让玩家可建造的单位保持中立和敌对——人类可以建造的步兵、坦克和海军（E1、GI、坦克、驱逐舰、潜艇……）。适合守卫废墟、漫游巡逻和争夺海域。 |

从 `TechLevel>=0` 为中立防御者选择类型、所有者、建造先决条件和武器；玩家可以建造的支援和运输类型被排除在外（矿工、工程师、间谍、MCV），直升机也被排除在外，因为它们需要机场垫。 `AllowedToStartInMultiplayer` 故意不是测试：零售规则标记了 138 种类型 `no`——每一种海军舰艇、卫士 GI 和坦克的重型表亲——这用于将滑块缩小到六种基本步兵和坦克。海军船体和其他仅限水的船体在水面上行驶，因此凸起的滑块可以驻防海洋和陆地。

这些类型是从规则中读取的，而不是硬编码的，因此 mod 免费获得自己的平民、动物和可构建单位：只有 mod 定义的类型才能出现。步兵保留其步兵类别，车辆保留其车辆类别，与游戏的类型注册表完全相同。这些滑块保存为 `VeraCivilians`、`VeraAnimals` 和 `VeraWild`（0..100，仅在大于 0 时写入）并放入共享代码中；读回它们存在之前的代码，所有三个都为 0。

## 工具 <a id="tools"></a>

- **共享代码：**复制选项的短代码。使用它的朋友会得到相同的地图。
- **使用代码：**从剪贴板读取代码并立即构建该地图。
- **上一张地图：** 返回到在此之前生成的地图。
- **我的预设：** 将选项保留为您自己的最多五个预设之一，然后通过“预设”按钮提供这些预设。

## 选择 <a id="choices"></a>

|行|价值观 |它有什么作用 |
|---|---|---|
| 矿田 | 原创，1 到 9 | 在同一块土地上绘制其他矿田。 |
| 城镇 | 原创，1 到 9 | 在同一块土地上绘制其他城镇（建筑物大于 0）。 |
| 基本房 | 关、开 | 清除每个基地周围的树木，并且更喜欢最紧凑的基地有更多空间的地图。 |
| 海上通道 | 关、开 | 更喜欢每个基地附近都有大致相同水域的地图。 |
| 公平井架 | 关、开 | 为每个基地提供一个相同距离的科技建筑：一座石油井架，除非 `FairTech=` 指定了另一个。 |
| 中心宝石 | 关闭、小、大 | 在地图中间放置一个宝石场。 |
| 道路 | 关、开 | 从每个基地到地图中间铺一条路。 |
| 心情 | 原创、黄金时刻、红色黄昏、月光、阴天、毒雾 | 以一种心情而不是一天中某个时间的灯光照亮地图。 |
| 战争损害 | 关闭，一些，重 | 城镇和农场建筑开始受损。科技大楼保持完整。 |
| 乡村 | 关闭，一些，很多 | 将农庄分散在远离基地的开阔土地上。 |
| 地标 | 关、开 | 地图中央矗立着一座纪念碑。 |
| 城镇围栏 | 关、开 | 在城镇建筑物的两侧设置栅栏；街道保持开放。 |

基地房间和海上通道以公平开始的方式搜索种子。其他选择在生成器完成后运行，每个选择都来自自己的随机流，因此它们永远不会移动种子生成的内容。

## 对于改装者 <a id="for-modders"></a>

模组可以在其自己的 `RMGMD.INI` 的 `[Extras]` 部分中更改 Extras 的位置以及情绪如何照亮地图：游戏文件的副本，然后将其替换（请参阅[modding](modding.md)）。游戏本身的副本没有`[Extras]`，因此应用以下默认值：

```ini
[Extras]
Farms=CAFARM01,CAFRMA,CABARN02,CATS01,CAFARM02,CAFRMB,CAWT01
Landmarks=CAWSH12,CAPARS11,CAEURO05,CASTL04,CAWASH19,CAWASH14,CAWASH15,CAMEX01
FairTech=CAOILD          ; one of [AI] NeutralTechBuildings=
; Derelicts defaults to the Rules' [AI] BuildConst, BuildBarracks, BuildTech
; and BuildWeapons lists. Set it here to override that derivation.
FarmFence=CAFNCW         ; an overlay
TownFence=CAFNCB         ; an overlay
GoldenHour=90,125,98,55  ; ambient light, red, green, blue, in percent
RedDusk=62,135,70,55
Moonlight=52,55,85,130
Overcast=68,88,92,98
ToxicHaze=70,80,120,60
```

- 列表以逗号分隔，名称周围的空格将被删除。
- 建筑物仅在规则定义的地方使用，并且其艺术存在于地图的剧院中。
- 多个牢房的`Farms=`建筑物是农庄围绕的农舍；其余的人站在他们旁边。
- `Derelicts=` 是废弃滑块所在的建筑物。如果不存在，它们源自有效规则的`[AI] BuildConst=`、`BuildBarracks=`、`BuildTech=` 和`BuildWeapons=` 列表，因此模组自己的建筑物也成立。设置它会覆盖推导。建筑物仅在规则定义及其戏剧艺术存在的地方使用。派生列表有意省略：

  - 发电厂——游戏中已经部署了科技发电厂，因此废弃的发电厂是多余的。
  - 雷达塔——来自废弃工厂的电力将为雷达和埃菲尔铁塔供电，而供电的埃菲尔铁塔会攻击地图上的每个人。没有废弃的工厂，就没有这样的问题。
  - 矿石精炼厂——尤里的精炼厂会向任何靠近的东西射击，而中立建筑不应该这样做。
  - 海军造船厂和研磨机——开阔地上的造船厂看起来不对，研磨机不是战斗建筑。
- 情绪需要四个整数，以百分数`[General] TemperateAmbientLight=` 和`TemperateAmbientRed=`、`TemperateAmbientGreen=` 和`TemperateAmbientBlue=` 给出一天中的时间。数量较少的心情保持其默认值。水平灯保持一天中的时间。

## 保存的地图和代码 <a id="saved-maps-and-codes"></a>

保存的随机地图 (`.SED`) 将每个未关闭的选项保留为其自己的键 `[RandomMap]`：`VeraOreVariant=`、`VeraTownVariant=`、`VeraMood=`、`VeraRuins=`、`VeraCountryside=`、`VeraLandmark=`、`VeraFences=`、`VeraCentreGems=`、`VeraFairTech=`、`VeraRoads=`、 `VeraBaseRoom=` 和 `VeraSeaAccess=`，每个都是从 1 开始的数字。六个高级滑块保存为 `VeraTechBuildings=`、`VeraDerelicts=`、`VeraDamage=`、`VeraCivilians=`、`VeraAnimals=` 和 `VeraWild=`，每个 0..100，仅在大于 0 时写入。

共享代码是`VR1-`，然后是五个字符组。它包含制作它的 VERA20k 版本、每个选项、种子和附加内容，并以支票结尾，因此拒绝输入错误的代码。它省略了地图的描述。字母可以是任何一种情况，`I`、`L` 和`O` 读作`1`、`1` 和`0`。来自另一个 VERA20k 版本的代码仍然可以读取，但对话框警告该地图可能有所不同，因为另一个版本的生成器可以从相同的选项构建另一个地图。新的六滑块代码明确标记了人口字段。滑块加载之前的代码全部六个为零。早期的开发版本使用三滑块标志来表示六个值。当相同的字节适合两种格式时，VERA 读取原始的三滑块布局。

## 代码 <a id="code"></a>

- `src/map/rmg/extras.rs`：选择和`[Extras]`。
- `src/map/rmg/embellish.rs`：选项、遗弃滑块和三个中性脚滑块添加到地图中。
- `src/map/rmg/tech_catalog.rs`：将模组的平民、动物和可建造单位从规则解析到生成滑块从中提取的目录中。
- `src/map/rmg/build.rs`（`war_damage`、`apply_derelicts_and_damage`）和`src/map/rmg/settings.rs`（情绪）。
- `src/map/rmg/phases/tech_buildings.rs`：原创技术展示位置。科技建筑滑块添加到`embellish.rs` 中。
- `src/map/rmg/options.rs`：`.SED` 密钥和共享代码。
- `src/ui/skirmish_shell/layout.rs` 和`state/random_map_setup.rs`：高级行及其滚动条。
- `src/ui/skirmish_shell/state/random_map_extras.rs`：附加视图。
- `src/app/os_clipboard.rs`：剪贴板。
