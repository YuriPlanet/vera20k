---
layout: default
title: "泰伯利亚之日的冰面"
lang: zh-CN
---

---
layout: default
title: "泰伯利亚之日的冰面"
lang: zh-CN
---

# 泰伯利亚之日的冰面

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

Firestorm 的雪地地图上有会塌陷的冰。重型单位驶上冰面会发出声响并压出裂纹；更重的单位、或驶上已经开裂的冰的单位，会把冰压破并沉下去，站在那里的其他载具也一并下沉。过一段时间裂纹会重新冻结，地图标为冰面的开阔水域也会长回冰。尤里的复仇仍会读取这些规则键，但没有冰的实现。想在遭遇战里体验可破碎的冰，选**冰湖**。那两张基地隔着一条封冻的捷径对峙：灰熊会压裂新冰，犀牛与天启会直接压穿，两岸都有绕湖的干燥路线。

遭遇战里还有**北极圈 16 - 冰雪通道**。它的 30 个起始位置与公路桥取自 *Arctic Circle 16*，由 LingGuGu 上传到 VERA 地图库。冰面变体给三座中央宝石岛各加了一条南北通道，并在西北、东南两翼加了过口。两张地图都能用原版 YR 游戏数据离线运行。Windows 安装程序把[北极圈地图](../../data/Maps/Arctic_Circle_16_Ice_Passages.map)放进 `VERA20k/Maps`；macOS 与 Linux 上，游戏首次启动时会把它从应用内复制到配置档的 `Maps` 文件夹。你可以编辑或删除该文件。在遭遇战中选中该地图即可走冰面过口——地图会自动启用它们。

要玩八人版，在遭遇战的选图界面打开 **Commander’s Choice**，选择 **Ice Crossings**。**Arctic Circle - Ice Crossings** 保留原版北极圈的八个起点、桥梁和资源分布。中央湖面结冰，另有四条冰上通道。大型舰船能破冰开道，冰面重新冻结时坦克有可能压穿薄冰。

安装了《尤里的复仇》原版北极圈地图后，VERA 会在个人配置目录的 `Maps` 文件夹中生成一次 `8_Arctic_Circle_Ice_Crossings.yrm`。原版地图仍可选用。你可以编辑或删除这个冰面版本。

在使用 VERA 冰面的地图上，选中**疯狂伊文**，按住 **Ctrl** 对空冰格下达攻击命令。红色炸药出现后，趁引信燃尽前让伊文撤离。炸药按平时的引信时间引爆，能炸开半径三格内最多 29 格相连的冰面。冰上的单位可能落水。如果炸药下方的冰提前破裂，炸药就会沉入水中并失效。

<a id="use-the-bundled-ice-in-a-map"></a>
## 在地图里使用自带的冰

从一张尤里的复仇雪地地图起步，把下面这些键写进地图本身：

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

即使选中了某个 mod，这个地图选项也会加载原版尤里的复仇雪地地形加上 VERA 的冰。使用 mod 自带雪地图块的地图则应改用该 mod 的地形配置。在希望载具能通过的地方涂上冰。自带的四组图块使用固定编号：每块图块占一个格子，位于子图块 0。

| 图块 | 画什么 |
| --- | --- |
| 4096–4159、4160–4223、4224–4287 | 三种冰面样式。每组第一块是实心冰；加 16 是它的裂纹图块，加 63 是开阔水面。偏移 1–15 用来平滑冰缘，17–62 在冰旁画水。 |
| 4288–4335 | 三组各 16 块岸线图块，分别从 4288、4304、4320 起。加 1 表示北侧格子边缘有雪堆，2 为东、4 为南、8 为西。岸线使用 Beach 移动区。要在坦克能进来的地方留出实心冰的缺口。 |

例如沿湖面涂图块 4096、宽度至少两格，并为重型载具留一条干燥路线。在 World-Altering Editor 里选 **Edit → Toggle IceGrowth**，刷出允许重新结冰的格子；永久水域用 **Clear IceGrowth**。每条 `IsoMapPack5` 格子记录的最后一个字节保存该标志（1 或 0）。新生成的裂纹还有自己的凝固计时器。地图规则可以设置 `IceGrowthRate=`、`IceSolidifyFrameTime=` 以及每辆载具的 `Weight=`。原版 YR 把两个重量阈值都设为 50.0；冰湖把阈值设为 2 与 4，并给 `MTNK`、`HTNK`、`APOC` 分别设权重 2、4、5。[冰湖地图](../../src/map/bundled/vera-ice-lake.map)

### 冰层强度和分阶段结冰

要在雪地地图中加入薄弱区和舰船破冰，保留上面的冰面开关，将下列设置合并到地图中对应的小节。省略 `VeraIceRisk` 时，仍使用原有的重量阈值和全图结冰机制。

```ini
[General]
VeraIceRisk=yes
IceCrackingWeight=2
IceBreakingWeight=6

[AudioVisual]
IceGrowthRate=2.0825
IceSolidifyFrameTime=832
VeraThinIceFrames=625

[MTNK]
Weight=2
[HTNK]
Weight=4
[APOC]
Weight=5
```

达到开裂重量的车辆每驶入一格冰面，都会判定一次是否压穿冰层。每两点重量增加一个百分点的概率。读档后薄弱区的位置保持不变。薄弱区或已有裂纹的冰面概率翻倍，刚刚冻上的蓝色薄冰为正常冰面的四倍。这些倍率不叠加。达到 `IceBreakingWeight` 时直接压穿。在岸边，如果破冰范围会延伸到陆地上，则只压穿车辆所在的一格。车辆停在原地不会反复判定。

| 车辆 | 正常冰面 | 薄弱区或裂冰 | 新结薄冰 |
| --- | ---: | ---: | ---: |
| 灰熊 | 1% | 2% | 4% |
| 犀牛 | 2% | 4% | 8% |
| 天启 | 2.5% | 5% | 10% |

离线游戏使用 `GameSpeed=3` 时，按此设置，每格新破开的水面约 60 秒后结成薄冰，再过 30 秒冻实。普通裂纹约 40 秒后愈合。计时以模拟帧为单位，实际时长随游戏速度变化。`VeraThinIceFrames` 占用 `IceGrowthRate` 的最后一段时间。省略时，水面直接恢复成坚冰。启用薄冰阶段后，请将图块 4225 留给游戏使用，绘制坚冰可用 4224。

使用舰船运动方式、`SpeedType=Float`、`MovementZone=Water` 且重量至少为 3 的海军单位能以 40% 的速度破冰，开出一格宽的连续航道。小型舰艇可以沿水面跟进。被占用的格子要等船离开才能结冰，冰层再次破裂则重新计时。只有标记为可结冰的格子在游戏中破裂时才会启动计时。若已有单位类型使用 `SpeedType=FloatBeach`，VERA 会保留其移动规则，并关闭舰船破冰功能。

### 在编辑器里绘制图块

安装程序会同时提供 `vera_ice.mix` 与 `vera_ice_tiles.ini`。Windows 上打开 `vera20k.exe` 旁边的 `Terrain` 文件夹；macOS 与 Linux 上先启动一次游戏，再打开 VERA20k 设置文件夹里 `VERA.INI` 旁边的 `Terrain`。默认路径在 macOS 是 `~/Library/Application Support/VERA20k/Terrain`，Linux 是 `~/.local/share/VERA20k/Terrain`。这些随发布提供的文件由 VERA 维护，请在你自己的编辑器或 mod 文件夹里做改动。

在 World-Altering Editor 中使用尤里的复仇配置档：

1. 用一个能访问你 YR 文件的独立编辑器数据目录。把 [vera_ice.mix](../../data/Terrain/vera_ice.mix) 复制到配置档 `FileManagerConfig.ini` 所列的某个搜索目录里，在 `[MIXFiles]` 下加一行 `N=vera_ice.mix`，把 `N` 换成下一个未使用的编号。
2. 从原版 `SNOWMD.INI` 的编辑器专用副本开始。把它现有 `[General]` 节里的四个 ice 条目替换为 [vera_ice_tiles.ini](../../data/Terrain/vera_ice_tiles.ini) 中的值，再把同一文件里的 `[TileSet0083]` 到 `[TileSet0087]` 五个节追加进去。原版雪地使用图块 0–963，新增的第一个节负责占到 4096 的这段空隙。
3. 重开编辑器并加载一张雪地地图。在图块浏览器里选 **VERA Ice 1**、**VERA Ice 2**、**VERA Ice 3** 或 **VERA Ice Shore**，用上面的键保存地图。想检查配置是否正确，可以打开冰湖样例：它中央的过口应当在两岸都显示冰，而远离中间的池面应当是开阔水面。
4. 把完成的地图放进 VERA 的 `Maps` 文件夹，只把地图文件分享给其他玩家——加载地图时由 VERA 提供图块美术。[游戏文件声明](../../LEGAL.md#game-files)涵盖这些自带图块美术。

编辑器按图块在地形中出现的顺序编号，并在其文件管理器配置里支持具名 MIX 档案（遵循 World-Altering Editor 的地形图块排序与 `FileManagerConfig.ini` 档案配置）。

## 使用 mod 自带的冰地形

mod 可以提供自己的雪地冰面图形。地形的 INI 给三组冰面各 64 块图块，冰岸组至少一块。原版 `SNOWMD.INI` 把这四组都声明为零块，因此原版地图既不跑冰面计时器，也不多做随机抽取，存档里的冰面字段是空的。

```ini
; SNOWMD.INI（地形），编号与泰伯利亚之日的 SNOW.INI 相同
[General]
Ice1Set=31        ; 三套各 64 块冰面图块（Ice01、Ice02、Ice03）：
Ice2Set=32        ; 0 实心冰，1-15 平滑边缘，16 裂纹，
Ice3Set=33        ; 17-62 冰/水交界，63 开阔水面
IceShoreSet=34    ; 必须包含图块（Ishore，48），否则冰面不启用
ShorePieces=12    ; 紧邻这些图块的冰会取一块边缘块
WaterSet=21       ; 开阔水面，破碎时可能并入

; RULESMD.INI（或地图），使用泰伯利亚之日的数值
[General]
IceCrackingWeight=2.0   ; Weight= 达到此值的单位会压裂它驶上的冰
IceBreakingWeight=4.0   ; 达到此值就会压破（原版 YR 两者均为 50.0）

[AudioVisual]
IceGrowthRate=1.5           ; 两次生长之间的分钟数；0 关闭生长
IceSolidifyFrameTime=1000   ; 裂纹重新冻结所需的帧数
IceCrackSounds=ICECRAK1,ICECRAK2,ICECRAK3   ; 每次开裂随机播放一个（YR 中没有）

; 地图
[Basic]
IceGrowthEnabled=yes    ; 生长与重新冻结（默认 yes）
```

- 载具到达冰面时，`Weight=` 达到 `IceBreakingWeight=` 就把那里的冰压破；达到 `IceCrackingWeight=` 则压出裂纹，若冰已开裂则直接压穿。步兵与飞机永远不会压裂冰。泰伯利亚之日的冰面 TMP 都把自身标为陆地 Ice；地形在加载时把每个族里 17 到 63 号图块改成 Water，所以只有实心冰、平滑冰与裂纹冰能承载地面单位。
- 一条裂纹会从三个族里随机取一块裂纹图块，以最大音量播放 `IceCrackSounds=` 中的一个，并在 `IceSolidifyFrameTime=` 帧后重新冻结；与它相邻且同样开裂的边也随它一起冻结。
- 一次破碎会从该格起沿破碎者的朝向取一个 2x2 方块，且仅当四格全是冰或水时才成立。四格都变成碎冰（对任何单位都算水），周围的冰会重新计算边缘。这些格子上的步兵与飞机被移除，但不算击杀；它们对应的触发事件 48 与 29 先被触发。其他载具下沉，两栖单位（`MovementZone=Amphibious`、`AmphibiousCrusher`、`AmphibiousDestroyer`）例外，仍浮在水面。压破冰的那个单位无论移动区如何都会下沉。下沉单位沿其朝向每帧漂 3 个轻子、下坠 9 个轻子，沉到地面以下超过 400 个轻子后消失，记为一次无攻击者的损失；每个下沉单位都有一个 `Wake` 动画标记。下沉途中被击杀的单位会继续下坠，直到消失。
- `Wall=yes` 或 `Fire=yes` 弹头会压裂命中的冰，或压破已经开裂的冰——除非它是在该格上方的桥面上引爆的。
- 每隔 `IceGrowthRate=` 分钟，且在 `IceGrowthEnabled=yes` 时，前两个族的碎冰与开阔水面会在地图 `IsoMapPack5` 标记为冰的格子上重新结冰。
- 导航、雷达与小地图都会跟随每次变化，存档也会保留冰面。导航区在破冰所在帧结束时重建一次。

Firestorm 2.0 证据：Read_Theater `0x4F3950`（设置键）及其陆地补丁 `0x4F54A5..0x4F5562`（边缘与水面图块为 Water）；RandomIceSet `0x4F89B0`；Update_Ice `0x51EB40`、Smooth_Ice `0x51EF90`、Edge_Ice `0x51FB30` 及其表 `0x6D3C04`；Crack_Ice `0x520670`；Break_Ice `0x520870` 及其足迹表 `0x8058E0`；Grow_Ice `0x520D20`；Solidify_Ice `0x520EB0`；Recalc_Ice `0x52C580`；LogicClass::AI 的步骤 `0x506EB7..0x506F6B` 与 `0x506F84`；UnitClass::Per_Cell_Process `0x651890..0x651975`；Explosion_Damage `0x4601B4..0x46024F`；UnitClass::AI 的下沉段 `0x64DFA3..0x64E122` 及其漂移表 `0x80F818`；Scenario 构造函数 `0x5DAAF0..0x5DAAFB`（生长计时器）。gamemd 在 ReadGeneral `0x66F192`/`0x66F1B8` 与 ReadAudioVisual `0x66B523`、`0x66B543`、`0x66B550..0x66B596` 处读取规则键，并把 `IceGrowthEnabled=` 存在 Scenario+0x34A8。代码：`sim::world::ice`、`map::resolved_terrain::ice`、`rules::ice_rules`，以及 `sim::world::sinking` 的冰面分支。

残留：Firestorm 在任何雪地地图上都跑冰面逻辑，不管各组声明了什么；VERA 需要真实图块，所以只声明了部分组的地形没有冰。Firestorm 在每一层规则读取之前都会清空裂纹音效列表；VERA 保留最后一个点名列出了该键的层。破碎者是否在桥上，VERA 按其 OnBridge 状态判断，而非 Firestorm 的高度测试；爆炸则按格子的桥头判断，而非桥标志。Firestorm 会从单位到达的任意格子执行压裂与压破，所以足够重的舰船或气垫船会在自己身下压破开阔水面；VERA 要求单位位于冰上。在泰伯利亚之日与 Firestorm 中，只有民用 `WINI`（`Weight=4.0`，地面单位）能达到 `IceBreakingWeight=`，而所有悬浮或两栖单位都用默认权重 1.0（TechnoType 构造函数 `0x63ADB2`），因此它们能触发的情形都不会改变。Firestorm 的 Take_Damage 不读下沉标志，所以在那里，下坠途中被击杀的单位会爆炸并直接消失；VERA 保留 gamemd 的下沉船体（`0x00738493`、`0x007364A1`），先爆炸再走完下沉。Firestorm 在每次破碎时重建导航区（Recalc_Ice）；VERA 在帧末重建一次，所以该帧内区域连通性会滞后于新地貌（模拟尺度的偏差）。泰伯利亚之日没有提供冰面图块的变体图像，因此 VERA 像 Firestorm 一样施加到主图上的陆地补丁永远碰不到它；mod 的变体保留自己的陆地属性。`Weight=` 保持浮点精度，所以落在阈值附近的权重可能比较出不同结果。冰面逻辑挂在 gamemd 自身到达与爆炸代码的对应点上，因此被 gamemd 提前结束的到达（停靠、登上运输载具、被吸收）或提前结束的爆炸不会压裂任何冰。以下行为按 Firestorm 原样保留：一次爆炸的破碎会让命中格子执行四次；朝西北时可让下沉单位垂直下落；已破碎的裂纹会永久留在冻结列表里；Edge_Ice 即使开阔水面没有变化也会重画；水算作可破碎，且没有 `WaterSet=` 时 0 到 12 号图块都算水面；Break_Ice 只让格子地面列表（Cell+0x70）上的乘员下沉，不含其上方桥面上的（Cell+0x74，`0x454780`）。VERA 其他读取下沉单位的地方，会把沉入冰面的单位当作正在下沉的舰船处理（不锁定目标、不接受命令）。
