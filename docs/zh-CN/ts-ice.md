---
layout: default
title: "泰伯利亚太阳冰"
lang: zh-CN
---

# 泰伯利亚太阳冰 <a id="tiberian-sun-ice"></a>

[English](../ts-ice.md) · **简体中文** · [Deutsch](../de/ts-ice.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


《火焰风暴》的雪地地图上有冰块，它们会融化。一辆重型车辆驶入冰面，发出声音，冰面裂开；较重的车辆或冰上已经破裂的装置会使其破裂并下沉，停在那里的所有其他车辆也是如此。过了一会儿，裂缝结冰了，地图上标记为冰的开放水域又重新长出来。尤里的复仇仍然读取规则键，但没有冰代码。选择小冲突中的**冰湖**来尝试易碎的冰。两个基地隔着一条冰冻的捷径面对面。灰熊击碎新鲜的冰，犀牛和天启坦克突破，两岸都在湖周围提供了一条干燥的路线。

**北极圈 16 - 冰雪通道**也可在遭遇战中找到。其30个起始位置和公路桥梁来自*北极圈16*，由LingGuGu上传到VERA地图库。冰变体为三个中央宝石岛各增加了一条南北通道，并在西北和东南两侧增加了交叉口。这两张地图都可以使用原始的 YR 游戏数据离线工作。 Windows 安装程序将[Arctic map](../maps/Arctic_Circle_16_Ice_Passages.map) 放入`VERA20k/Maps` 中。在 macOS 和 Linux 上，游戏会在首次启动时将其从应用程序复制到配置文件的 `Maps` 文件夹中。您可以编辑该文件或将其删除。选择小冲突中的地图来玩冰河穿越。地图会自动启用它们。

## 在地图中使用捆绑的冰块 <a id="use-the-bundled-ice-in-a-map"></a>

从尤里的复仇雪地地图开始。在地图本身中设置这些键：

```ini
[Basic]
NewINIFormat=4
IceGrowthEnabled=yes

[Map]
Theater=SNOW
VeraIce=yes

[General]
IceCrackingWeight=2.0
IceBreakingWeight=4.0
```

即使选择了模组，此地图选项也会加载尤里的复仇雪地和维拉的冰。使用模组自己的雪地砖的地图应该使用其剧院配置。在车辆能够通过的地方涂上冰。四个捆绑套装使用固定的图块编号。每个图块都有一个单元格，位于子图块 0 处。

|瓷砖|画什么 |
| --- | --- |
| 4096–4159、4160–4223、4224–4287 | 三种冰风格。每组中的第一块瓷砖是固体冰。为有裂纹的瓷砖添加 16，或为开放水域添加 63。偏移量 1-15 使冰变得光滑，17-62 则在冰旁边汲取水。 |
| 4288–4335 | 三组 16 块海岸瓷砖。从 4288、4304 或 4320 开始。为北单元边缘的雪堆添加 1，向东添加 2，向南添加 4，向西添加 8。岸边使用海滩运动。留下坚固的冰孔，以便坦克可以进入。 |

例如，在湖上涂上瓷砖 4096，至少有两个单元格宽，并为重型车辆留下一条干燥的路线。在 World-Altering Editor 中，选择 **Edit → Toggle IceGrowth** 并刷掉可能重新冻结的细胞。在永久性水上使用 **Clear IceGrowth**。每个`IsoMapPack5` 单元记录的最后一个字节保存该标志（1 或0）。新制作的裂缝也有自己的凝固计时器。地图的规则可以设置`IceGrowthRate=`、`IceSolidifyFrameTime=`以及每辆车的`Weight=`。 Retail YR 将两个权重阈值设置为 50.0。 Ice Lake 将阈值设置为 2 和 4，并赋予 `MTNK`、`HTNK` 和 `APOC` 权重 2、4 和 5。[Ice Lake map](../src/map/bundled/vera-ice-lake.map)

### 在编辑器中绘制图块 <a id="paint-the-tiles-in-an-editor"></a>

安装程序将`vera_ice.mix` 和`vera_ice_tiles.ini` 一起提供。在 Windows 上，打开 `vera20k.exe` 旁边的 `Terrain` 文件夹。在 macOS 和 Linux 上，启动游戏一次，然后在 VERA20k 设置文件夹中打开`VERA.INI` 旁边的`Terrain`。 macOS 上的默认值为`~/Library/Application Support/VERA20k/Terrain`，Linux 上的默认值为`~/.local/share/VERA20k/Terrain`。 VERA 维护这些发布文件。在您自己的编辑器或 mod 文件夹中进行任何编辑。

在具有尤里的复仇配置文件的世界改变编辑器中：

1. 使用单独的编辑器数据目录来访问您的 YR 文件。将[vera_ice.mix](../Terrain/vera_ice.mix) 从配置文件的`FileManagerConfig.ini` 复制到搜索目录中。在`[MIXFiles]` 下，添加`N=vera_ice.mix`，将`N` 替换为下一个未使用的号码。
2. 从库存 `SNOWMD.INI` 的编辑专用副本开始。将现有`[General]` 部分中的四个ice 条目替换为[vera_ice_tiles.ini](../Terrain/vera_ice_tiles.ini) 中的值。附加同一文件中的五个 `[TileSet0083]` 到 `[TileSet0087]` 部分。库存雪使用图块 0–963。第一个添加的部分将间隙保留到 4096。
3. 重新打开编辑器并加载雪图。在图块浏览器中选择 **VERA Ice 1**、**VERA Ice 2**、**VERA Ice 3** 或 **VERA Ice Shore**。使用上面的键保存您的地图。您可以通过打开冰湖示例来检查设置：其中央交叉点应在两岸显示冰，并在远离中间的地方显示开放的水池。
4. 将完成的地图放入VERA的`Maps`文件夹中。仅与其他玩家共享地图文件。 VERA 在加载地图时提供艺术品。 [game files notice](../LEGAL.md#game-files) 涵盖了捆绑的瓷砖艺术。

编辑器按影院中的顺序对图块进行编号，并在其文件管理器配置中支持命名的 MIX 存档。 [World-Altering Editor terrain loader](https://github.com/CnCNet/WorldAlteringEditor/blob/83596ba0b1bdbb5ab6ac229b781c330aac0e4333/src/TSMapEditor/Rendering/TheaterGraphics.cs#L290-L363)·[Editor file configuration](https://github.com/CnCNet/WorldAlteringEditor/blob/83596ba0b1bdbb5ab6ac229b781c330aac0e4333/src/TSMapEditor/Config/Default/FileManagerConfig.ini)

## 使用模组的冰剧场 <a id="use-a-mods-ice-theater"></a>

模组可以提供自己的雪冰图形。 Theatre INI 为三个冰组各分配了 64 个方块，冰岸组至少分配了一个方块。零售 `SNOWMD.INI` 用零块命名所有四组。因此，库存地图不运行冰计时器或额外的随机抽取，并且保存时会带有空的冰原。

```ini
; SNOWMD.INI (the theater), numbered as Tiberian Sun's SNOW.INI
[General]
Ice1Set=31        ; three tilesets of 64 ice tiles each (Ice01, Ice02, Ice03):
Ice2Set=32        ; 0 solid ice, 1-15 smoothed edges, 16 cracked,
Ice3Set=33        ; 17-62 ice/water edges, 63 open water
IceShoreSet=34    ; must hold tiles (Ishore, 48), or ice stays off
ShorePieces=12    ; ice beside these tiles takes an edge piece
WaterSet=21       ; open water, which a break may take in

; RULESMD.INI (or a map), with Tiberian Sun's values
[General]
IceCrackingWeight=2.0   ; a unit at least this Weight= cracks the ice it drives onto
IceBreakingWeight=4.0   ; at least this heavy, it breaks it (retail YR: 50.0 for both)

[AudioVisual]
IceGrowthRate=1.5           ; minutes between growth passes; 0 turns growth off
IceSolidifyFrameTime=1000   ; frames before a crack freezes over
IceCrackSounds=ICECRAK1,ICECRAK2,ICECRAK3   ; one plays at random per crack (not in YR)

; the map
[Basic]
IceGrowthEnabled=yes    ; growth and freezing over (default yes)
```

- 一辆载着`Weight=`到达冰上的车辆至少`IceBreakingWeight=`打破了那里的冰；至少有一个`IceCrackingWeight=`能够破解它，如果它已经破解了，就可以破解它。步兵和飞机永远不会裂冰。泰伯利亚之日的冰系 TMP 都将其陆地标记为冰系；剧院在装载时会将每个家庭的 17 至 63 块瓷砖变成水，因此只有坚固、光滑和破裂的冰才能承载地面单位。
- 一个裂缝随机取出三个家庭中的一个破裂的瓷砖，以最大音量播放`IceCrackSounds=`之一，然后再次冻结`IceSolidifyFrameTime=`帧。它的侧面也有裂纹，也随之冻结。
- 仅当所有四个单元格都装有冰或水时，才需要从单元格中取出一个 2x2 块，沿着断路器的面进行中断。每个都变成碎冰（每个单元都有水），并且它周围的冰会重新边缘化。这些牢房内的步兵和飞机被清除而没有造成任何伤亡；它们的触发事件 48 和 29 首先触发。其他车辆都会下沉，但两栖车辆（`MovementZone=Amphibious`、`AmphibiousCrusher`、`AmphibiousDestroyer`）除外，它们仍漂浮在水面上。破冰的单位无论其移动区域都会下沉。一个下沉单位沿其正面每格漂流 3 个轻子，向下漂流 9 个，一旦沉入地面超过 400 个轻子，就会消失，在没有攻击者的情况下算作损失。一个 `Wake` 动画标记了每一个。一个在下沉时被杀死的单位会继续下沉，直到消失。
- `Wall=yes` 或 `Fire=yes` 弹头会击碎其击中的冰块，或打破裂开的冰块，除非它在该牢房上方的桥面爆炸。
- 每隔`IceGrowthRate=` 分钟，随着`IceGrowthEnabled=yes`，前两个家族的碎冰和开放水域会在地图的 IsoMapPack5 标记为冰的单元格上重新冻结。
- 导航、雷达和小地图会跟随每次变化，并保存冰块。导航区在破冰帧结束时重建一次。

Firestorm 2.0证据：Read_Theater`0x4F3950`（设置键）及其土地块`0x4F54A5..0x4F5562`（边缘和水块是水）； RandomIceSet `0x4F89B0`; Update_Ice `0x51EB40`、Smooth_Ice `0x51EF90`、Edge_Ice `0x51FB30` 及其表 `0x6D3C04`；裂纹_冰`0x520670`； Break_Ice `0x520870` 及其足迹表`0x8058E0`； Grow_Ice`0x520D20`； Solidify_Ice`0x520EB0`； Recalc_Ice `0x52C580`; LogicClass::AI 步骤`0x506EB7..0x506F6B` 和`0x506F84`； UnitClass::Per_Cell_Process `0x651890..0x651975`;爆炸_伤害`0x4601B4..0x46024F`； UnitClass::AI 接收器 `0x64DFA3..0x64E122` 及其漂移表 `0x80F818`；场景构造函数`0x5DAAF0..0x5DAAFB`（增长计时器）。 gamemd 读取 ReadGeneral `0x66F192`/`0x66F1B8` 和 ReadAudioVisual `0x66B523`、`0x66B543` 和 `0x66B550..0x66B596` 处的规则键，并将 `IceGrowthEnabled=` 保留在 Scenario+0x34A8 处。代号：`sim::world::ice`、`map::resolved_terrain::ice`、`rules::ice_rules`以及`sim::world::sinking`的冰臂。

残差：Firestorm 在每张雪地图上运行冰块，无论其设置如何； VERA 需要真正的瓷砖，因此只有部分布景的剧院没有冰块。 Firestorm在每个规则层读取之前清空裂纹声音列表； VERA 保留命名密钥的最后一层。断路器通过其 OnBridge 状态（而不是 Firestorm 的高度测试）算作桥上的，并且通过单元的桥头（而不是其桥标志）算作爆炸。火焰风暴会从单位到达的任何单元格中破裂并破裂，因此足够重的船只或气垫船会在其下方破裂开水；维拉需要将装置放在冰上。在《泰伯利亚之日》和《火焰风暴》中，只有民用`WINI`（`Weight=4.0`，地面单位）达到`IceBreakingWeight=`，并且每个悬停或两栖单位的权重默认为1.0（TechnoType构造函数`0x63ADB2`），因此它们达到的情况不会发生变化。 Firestorm 的 Take_Damage 没有读取下沉标志，因此有一个单位在冰下沉时被杀死，并爆炸并消失； VERA 保留了 gamemd 正在下沉的船体（`0x00738493`、`0x007364A1`），该船体会爆炸并最终沉没。 Firestorm 在每次中断时重建区域 (Recalc_Ice)； VERA 在帧结束时重建它们一次，因此区域连接滞后于该帧内的新土地（模拟比例偏差）。泰伯利亚之日没有发布冰块的变体图像，因此 VERA 像火风暴一样应用于主图像的土地块永远不会遇到一个； mod的变体保留自己的土地。 `Weight=` 保持浮点精度，因此阈值内的权重可能会有所不同。冰在匹配点处钩入 gamemd 自己的到达和爆炸代码，因此到达 gamemd 会提前结束（对接、登上运输机、被吸收），或者提前结束的爆炸不会造成任何裂缝。正如《Firestorm》中的那样：爆炸的破坏使击中单元四次；面向西北的方向使下沉的单位垂直向下漂流；破裂的裂缝将永远保留在冻结列表中； Edge_Ice 会重新绘制开放水域，即使它没有变化；水算作易碎，没有 `WaterSet=` 瓷砖的 0 到 12 算作水； Break_Ice 会沉没单元格地面列表 (Cell+0x70) 的占用者，而不是其上方桥面上的占用者 (Cell+0x74、`0x454780`)。 VERA 的其他沉没装置读者将沉入冰层的沉船视为沉船（没有目标，没有命令）。
