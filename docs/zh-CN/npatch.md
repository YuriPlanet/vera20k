---
layout: default
title: "NPatch 兼容性"
lang: zh-CN
---

# NPatch 兼容性

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

NPatch 是《尤里的复仇》上一款历史悠久的二进制补丁，比基于 DLL 的 Ares、Phobos 扩展更早。VERA20K 用 Rust 实现了它受支持的行为。NPatch 存在于每个构建中，由游戏数据开启，和 Ares 一样：在规则各层、所选模式或地图中加入 `NPatch=yes` 即可开启该扩展；单个功能键只开启那一项功能。全局缺陷修复链需要 `NPatch=yes`。

```ini
[General]
NPatch=yes
```

`[General] NPatch=` 是显式总开关。`yes` 开启所有 NPatch 路径，即使没有任何 NPatch 专属键；`no` 即使存在这类键也全部关闭；缺省时交由下面的键判断。该键只是普通读取，它的存在本身不会开启 NPatch。日志会写明是这个答案，还是某个起决定作用的 NPatch 专属键。

这里的「NPatch」指整个家族：CnCVK 的原始 NPatch 及其 SE/AE 版、LH_Mouse 2011 年在它们之上做的 NPExt 扩展，以及当前的 NPSE 2.0 延续版。NPExt 比原始 NPatch 新，但比 NPSE 2.0 #359（2026-07-07）旧；`NPatch=yes` 开启的是已实现的家族，并不表示后续每个 NPSE 构建都已移植。

缺陷修复链更严格：`RuleSet::npatch_fixes` 只在 `NPatch=yes` 时开启。单个 NPatch 键开启它自己的功能路径（它指定的伞盖、AI 队列或建造上限行为），而不是每一项 NPExt 修复。`NPatch=no` 或总开关缺省时，修复保持关闭，但它们的自动功能探测仍会运行。

玩家的启动设置 `[VERA] NPatch=Auto|On|Off`（选项 → 游戏选项 → 扩展）是更强的外层答案，并从一次启动保留到下一次。**On** 启用所有 NPatch 功能与 NPExt 修复，连 `[General] NPatch=no` 也一并覆盖；**Off** 忽略总开关和所有功能键；**Auto** 沿用上面的数据答案。处理后的规则携带该设置，因此存档、回放和每个对端都会得到同一答案，实际生效的开关也纳入联网约定（`settings.npatch` 与 `settings.npatch_fixes`）；载入对局开始时还会比对地图或模式可能改变的 NPatch 答案。

没有总开关时，`rules::npatch_switch` 按对局、依据任何一个只有 NPatch 读取器才会读到的键来判断（`VehicleParachute`、`DisableParallelAIQueues` 或其 ext173 名称 `DisableAIParallelProduction`、`EnableAIBuildLimitation`、某个 TechnoType 的 `AIBuildLimit=`、某个 BuildingType 的 `AIPlanningCount=`、`OverlayWalls`、`PlayableCountries`、`SideGateOne/Two`）。原版数据一个都不含，因此原版对局按 gamemd 运行。这里没有构建特性：直接 `cargo run` 就带有这段代码，随包提供 `NPatch=yes` 或 NPatch 键的 mod 就会按 NPatch 运行。

较早的自动示例依然有效：

```ini
[General]
VehicleParachute=VEHCHUTE
DisableParallelAIQueues=no
```

处理各趟读取的键会随处理后的规则一起传递（`ProcessedRulesLayers::npatch_inputs`），因此存档、回放和每个对端都从同一批文件得出同一答案。在开关出现之前写下的存档会以空读取列表转换，并保持 NPatch 关闭，与当时这些对局的玩法一致（[存档兼容性](save-compatibility.md) 列出了每种布局）。

`[General] VehicleParachute=` 为空投的非步兵选择伞盖，未设置时回退到 `Parachute=`；步兵仍用 `Parachute=`。该名称沿用既有的动画引用与资产加载所有者，包括空层保留与 `none` 清除。依据是 NPSE 2.0 #359 的 ReadGeneral（`0xC31005..0xC31017`）与 ObjectClass::Paradrop（`0x5F5ADD`、`0xC2B0E4`、`0xC2FA75`、`0xC2F939`），来自[作者提供的发布网盘](https://zhytat.ysepan.com/)。伞降炸弹及其 `IsBomb=` 分支不在当前伞降下降实现之内。

逐建筑的 `AIPlanningCount=` 在种子选择前重复合适的基地计划候选（`0x5056C1 → 0xC2C331`）。读取器只存一个字节；原生有符号循环比较会重复 1–127 次，而零和高位计数只保留一项。既有规划器与 RNG 所有者负责产生的候选向量。

逐类型的 `AIBuildLimit=` 用既有的已追踪与已生产计数所有者限制 AI 生产（`Factory_AI`，`0xC335A0..0xC33726`）。正的限额计入 limbo 工厂对象；非正限额用绝对值比对两个计数器，零则封锁该类型。达到上限会清除当前选择，但不推进基地计划。因此被封顶的建筑可能拖住建造。

NPSE 的海军载具选择沿用既有的机动选择所有者。House Update 依次询问陆地和海上通道（`0xC33AB0`），共用采矿车判定与队伍选择器。Suggest_New_Object 读取生产者的通道（`0xC2F130`）；退出、放弃和建造上限拒绝会清除相应选择（`0xC33940`、`0xC33B50`、`0xC33570`）。这些路径在游戏数据开启 NPatch 时运行（`rules::npatch_switch`）。

旧的 `[General] EnableAIBuildLimitation=yes` 开关把同一比较用于 `BuildLimit=`（NPExt ext173 读取器 `0xC2D132`，闸门 `0xC2CF67`）。它默认为否。这是与[较早的 NPExt 发行版](https://ppmforums.com/topic-29537/npatch-extended-finally-released/)的兼容；NPSE #359 用 `AIBuildLimit=` 取代了该全局开关。若 VERA 规则集显式同时设置两者，两条限制都会在生产开始前生效。清除选择既不会跳过未满足的建筑计划节点，也不保证机动选择器会挑到未封顶的类型。

`[General] DisableParallelAIQueues=` 默认为否；该键会开启 NPatch。NPatch Extended（ext173）把同一全局开关写作 `DisableAIParallelProduction=`（「是否应阻止 AI 工厂『克隆』单位」）。ext173 的 `ReadGeneral` 钩子到达 `0xC2BDDA..0xC2BDE7` 处的读取器，写入 `Rules+0x640`，紧挨着 `Rules+0x641` 处的 `EnableAIBuildLimitation`；`0xC2D482` 管控同样的五个计数器。VERA 先读 NPSE 名称，缺失或无法解析时回落到 ext173 名称。[PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) 讨论的 2022 年前后修订版按类型设置该名称；这里只查 `[General]`，因此类型节里的键会保持未读，而不会驱动这个全局开关。NPSE 原生读取器保留当前字节（`0xC30303..0xC3031A`）；Rules 构造函数把它清零（`0x66569B`）。为「是」时，Factory_AI 在兼容、分配与建造之前（`0xC2F07C`）预留五个房屋生产计数器之一：飞机、陆地载具、海军载具、步兵和建筑。只有载具会按 `Naval=` 拆分。既有的房屋 AI 生产所有者会保存并哈希这些计数器。

机动出口在其原生类别准入前缀处释放，之后放置失败也不会留下残留；建筑在成功 Unlimbo 后释放（`0xC33940`、`0xC2F184`、`0xC2F1A3`）。放弃会在退款前释放被持有对象的房屋（`0xC2EFB4`）。失败的启动与 PointerExpired 保留其预留。释放与开关无关，并把有符号负数计数钳到零，与原始钩子一致。

## 无 Ares 时的额外阵营

`[Sides]` 已注册第四及之后的阵营；国家的 `Side=` 选择它。NPatch 开启而 Ares 关闭时，VERA 从 Side 3 开始读取同一个 Ares 每阵营节。节名就是 `[Sides]` 的键（`[Fourth]`、`[Fifth]`……），字段使用 Ares 原名：

```ini
[Sides]
...
Fourth=x
Fifth=y

[Fourth]
Crew=PLA
Engineer=PLAENG
Technician=PLATECH
DefaultDisguise=PLA
SurvivorDivisor=100
AI.BaseDefenses=FACAN,FASAM
AI.BaseDefenseCounts=25,22,6
ParaDrop.Types=PLA
ParaDrop.Num=8
EVA.Tag=...
Sidebar.MixFileIndex=4
CampaignScore.Background=...
CampaignScore.Name=...
CampaignScore.Transmission=...
CampaignScore.Score=...
MultiplayerScore.Background=...
MultiplayerScore.Name=...
MultiplayerScore.Sidebar=...
MultiplayerScore.Palette=...
ToolTipColor=...
MessageTextColor=...

[Fifth]
Crew=...
Sidebar.MixFileIndex=5
```

这些不是 NPatch 的别名：Ares 开启时按同样的键读取；两个扩展都关闭时一个也不读，保留原版路径。`Sidebar.MixFileIndex=4` 加载 `sidec04.mix`，`5` 加载 `sidec05.mix`，以此类推；未写时使用该阵营的初始化值（Side 3 及之后为尤里行）。不再有 NPatch 的 `Fourth*`、`FourthLoad`、`[Maximums] _StillUseYuriUI`、EVAMD `Fourth=`、S04/MP04 或 `sidec04` 默认回退；需要非原版文件或颜色时，在该阵营的 Ares 节里直接写对应键。

`NPatch=yes`、启动设置 **On**，或任意一个 NPatch 专属键会开启额外阵营读取器。仅有 Ares SideExt 键不会开启 NPatch，因此 Ares mod 不会被误判为 NPatch。

NPatch 只补 Ares 没有的选项：

```ini
[General]
; 第三及之后的 Side 使用按索引的列表（Side 0/1 保留原版门）
SideGateOne=,,YAGATE,FGATE,XGATE
SideGateTwo=,,YAGATE,FGATE,XGATE
OverlayWalls=2,26,243,250,6
PlayableCountries=9
```

`OverlayWalls` 的第 N 项把 Side N 映射到它的墙覆盖物；缺项保留原版 GAWALL、NAWALL、尤里墙和第四墙回退。同一列表也回答普通墙体查询与火花碰撞。`SideGateOne/Two` 是按 Side 索引的门列表：空的逗号位保留索引，因此 `SideGateOne=,,YAGATE,FGATE,XGATE` 把 `YAGATE` 放在 Side 2、`FGATE` 放在 Side 3、`XGATE` 放在 Side 4。门的覆盖物等于该 Side 的 `OverlayWalls` 项时，门才能站在自己房屋的墙上；对应覆盖物的受损墙可以重建。`PlayableCountries` 是 Random 抽取可到达的最高 Country 索引；缺省保留原版 `9`。它同时限制原版抽取和 NPatch 开启时的 Ares 加权抽取。这些键只属于 NPatch，出现即开启 NPatch；上面的额外阵营 Ares 键不会。

## 缺陷修复链（NPExt 变更日志）

NPatch 还承载了本实现采纳的 NPExt（NPatch Extended）缺陷修复：每条链修的都是原版游戏自带的缺陷，因此在开启 NPatch 数据时，它们是对原生行为有意、有记录的偏离，而不是对齐修复。清单及其策略见 [#3024](https://github.com/YuriPlanet/vera20k/issues/3024)。原版数据不会开启其中任何一条。另有两条无关的修正存在于每个构建：正在放出单位时被夺取的战争工厂仍会把单位放完（[#3593](https://github.com/YuriPlanet/vera20k/issues/3593)）；像夜鹰这样在地面被摧毁的 `Crashable=` 运输单位会让乘客出来，而不是把他们摔死（[#2958](https://github.com/YuriPlanet/vera20k/issues/2958)）。每项已实现的修复都在改动它的 Rust 代码旁记录其 issue、所采纳的 NPExt 变更条目，以及缺陷所在的原生位置。各节按 #3024 的行为链划分。

### 规则与重复 INI 读取

- #2928（NPExt 条目 5）：缺少 `PrismSupportModifier=` 的 `[General]` 趟次会原样保留已存百分比，而不是再乘一次 100（`ReadGeneral67114F`，缩放位于 `0x0067116E`）。Ares 构建保留 Ares 自己的重缩放（`RulesClass_Addition_General_PrismSupportModifier`，`0x1005D040`），它会让大多数值在每次无键趟次后少一。
- #2929（NPExt 条目 88）：既不写 `Pip=` 也不写 `OccupyPip=` 的 Rules 趟次会保留已存帧。`ReadPip`（`0x004748A0`）从相邻名称数组中该已存帧的槽位推导 `ReadString32` 默认值（`0x0081B9B0`），于是帧 3 每趟都重读「red」，11/12 重读 Ammo/Tiberium，导致 pip 漂移。Process 所有者在第一趟之前从层栈决定该开关（`NPatchInputs::fixes_from_layers`，也就是投影后 `RuleSet::npatch_fixes` 读的同一个所有者），并交给类型处理器；已存名称仍会扫描，未知名称仍返回 1。第一趟不变。

### 超武与 AI 策略

- #2933（NPExt 条目 86）：秘密实验室的启动分配在剩余选项中均匀抽取，移除已授予项，并为后续实验室重新填满整个列表。原生 `AssignSecretLabProduction68C050`（`68C112..68C1B5`）用抽到的位置去对照原始数组——范围收缩、重复授予——并在实验室数量超过类型时提前返回，让所有实验室空转。NPExt 的确切改写未被反汇编；这里实现的是报告所述的修正后契约。实验室不超过类型数时抽取范围与原生一致；每重新填满一个实验室就多一次抽取。
- #2935（NPExt 条目 9）：AI 超武集结点挑选（`AI_FindBestRallyTarget50CBF0`，选择 `0x0050CF38..0x0050D16B`）会跳过完全隐形的条目，而不是让它的 `RandomRanged(0, best + 10)` 抽取压过所有真实候选。
- #2936（NPExt 条目 11）：预先选定的 ChronoWarp 点击在其配对 Sphere 被持有时会被拒绝，且不写入（IsSuspended，由 `Update_Owned_Supers @ 0x0050AF10` 在低电量或无在线提供者时对 IsPowered Sphere 设置）。原生 `Fire_SW @ 0x004FAE50` 通过 ClickFire 的 PostClick 豁免（`0x006CB933..0x006CB95F`）发射该传送，然后在被持有时清除 Sphere 的就绪并重启其倒计时（`0x004FAEA6..0x004FAEC1`）。
- #2938（NPExt 条目 80）：心灵控制塔打击的区域伤害把击杀记在控制塔所有者名下。原生传的是雷暴的房屋槽位（`0x00A9FACC`）——没有活动风暴时为空——因此建筑击杀既不得分，也不计入摧毁建筑数。

### 战斗目标、命令、开火与伤害资格

- #2985（NPExt 条目 77）：潜航且 `LandTargeting=1` 的单位会拒绝陆上的地形对象。原生 T41（`0x006FC7EB..0x006FC868`）只对 Cell 目标读取陆地类型；树是 Object 目标，且其鱼雷为 `AG=yes`，于是潜艇和海豚能强制攻击岸边树木。
- #2982（NPExt 条目 66）：驻军击杀付给射手，而不是队列中的下一个占用者。FireAt 在子弹击杀前推进建筑的射击索引（`0x006FF031..0x006FF085`），Record_The_Kill 的分支 4（`0x00702F98..0x00702FEA`）读取的是推进后的槽位，因此单个占用者可能完全拿不到记功。射手是往回一步的轮转槽位。若占用者在开火与击杀之间离开，则保留记录下来的陈旧槽位残留。
- #2937（NPExt 条目 41）：被动索敌扫描（`TechnoClass::Greatest_Threat @ 0x006F8DF0` 的候选闸门）拒绝无敌候选。原生 G1..G13 闸门没有无敌分支——铁幕只在接收端生效——所以自动索敌会把火力倾泻到铁幕内的单位上。夺取与占领扫描（掩码 `0x200`、`0x8000`、`0x10000`）保持原生。
- #2942（NPExt 条目 7）：时间抹除只付一次受阵营限制的老兵奖励。原生把 Update 的 `VeterancyStruct::Add`（`0x0071A917..0x0071A978`，无阵营判定）与 Record_The_Kill 的奖励（`0x00702D40`，对盟友置零）一起结算——友方目标付一次，敌方目标付两次。
- #2945（NPExt 条目 54）：连发中途的 NULL `Assign_Target`（`0x006FCF5B`）保留连发槽位而不是重置，使被打断的连发得以续接，完整 ROF 仍会分隔连发——取消不再跳过装填。
- #2955（NPExt 条目 10）：警戒热键的采矿车回落（`Guard730D60` 的 Unit slave-manager/Harvester 分支）要求下达者拥有所有权。原生把这个无所有权分支与 MegaMission 执行器的无所有者改派配对（Queue `0x004C73B9`），于是被卷入选中的他方采矿车可能卡在区域警戒上。
- #2961（NPExt 条目 72）：开火错误格子分支（`0x006FC7EB..0x006FC868`）只读 LandTargeting，因此 `NavalTargeting=6` 的射手（狗、恐怖与混乱无人机）能强制攻击水面或海滩格子。在 NPatch 下该射手类型（`+0x600`）会拒绝该格子；其他射手不变。
- #2968（NPExt 条目 65）：HP 恰好等于 `strength >> 1` 时算黄色一侧，因此落在其上的这一击就是 `DamageState::Yellow` 跨越（黄色 Tags 39/42，受损建筑提示），而它的下一击不再是第二次跨越。原生 `Object5F5390` 只在 `half <= previous && post < half` 时回答 Yellow，所以正好在边界时仍停留在 Damaged，`BuildingClass::ReceiveDamage @ 0x00442230` 的结果表（`0x00442476`）也就从未触发全局 `BuildingDamageSound` 请求（`0x00442706`）。
- #2963（NPExt 条目 4）：已锁定坠毁的飞机（`Crashable` 锁在撞击前仍持有）既不开火，也不接受新射击。原生 T19（`0x006FC2D2`）只检查下坠字节 `+0x8D`，而 Techno 目标闸门 T12..T18（`0x006FC1B6`）没有坠毁分支，于是火箭飞行兵能在下坠途中开火，也会被瞄准到撞击为止。被动索敌扫描已拒绝 `Health == 0` 的残骸；这里覆盖显式与强制攻击。`GameEntity::is_ai_alive` 保留其坠毁分支，因此 Crashable 残骸仍会更新到落地。
- #2981（NPExt 条目 55）：击杀的老兵奖励按接收者**自己**房屋的造价系数折算。原生 `Record_The_Kill`（`0x00702ED1..0x00702FD4`）把每个接收分支都按受害者的房屋计价，于是受害者房屋的工业工厂或国家折扣会扭曲杀手的晋升速度。
- #2950（NPExt 条目 38）：辐射不会再次杀死已经 Health 0 的步兵。步兵辐射（`0x004DA554..0x004DA635`）没有 Health 闸门，而 `TechnoClass::ReceiveDamage` 在 Health 0 时再次报告 Dead（`0x0070202E`），于是死在辐射场内 `InfDeath=1/2` 弹头下的士兵会第二次走死亡阶梯。在 NPatch 下辐射步骤在其读取格子之前返回。
- #2957（NPExt 条目 26）：寄生体在其飞行器宿主于飞行中死亡时，会在宿主的空中坐标弹出并在那里坠毁。原生的 `CanPlaceAtVictim` 拒绝空中受害者（`0x0062AB52`），`GetReleaseCoords`（`0x0062AC30`）把弹出吸附到击杀点下方的地面格，于是恐怖机器人会把飞行器丢在地面高度。在 NPatch 下释放保留受害者的世界坐标（含 Z），放置所有者执行 `FootClass::Crash` 而不是站立命令；Ares 的投弹分支让位于它。原版保持地面吸附。
- #2952（NPExt 条目 92）：对被选中弹头无法影响的目标做非强制攻击点击时，不产生攻击动作。GetFireError 检查 Verses 与心灵控制，而不检查 ReceiveDamage 的 `Radiation=`/`ImmuneToRadiation=`（`0x701BFE`）、`PsychicDamage=`/`ImmuneToPsionicWeapons=`（`0x701C31`）或 `Poison=`/`ImmuneToPoison=`（`0x701C64`）闸门，因此 `shot_is_illegal` 通过共享的 `warhead_type_immunity` 所有者询问接收者的类型免疫。Psychedelic/ImmuneToPsionics 组合仍排除在外（T26 检查已拒绝它），强制命令仍是覆盖，Infiltrate/C4 分支保留其建筑命令。原版不变。
- #2947（NPExt 条目 44）：非主槽位中的 `Suicide=` 武器仍会执行该类型的 `DeathWeapon`。原生死亡分支读取 `CurrentWeaponNumber`（`+0x138`，炮手的 IFVMode 或 0），因此一个改过的 `Explodes=no` 类型发射副武器自爆时只会自毁，目标毫发无损。自身数据包把这次开火标记为自杀，该分支在开关下把发射槽位视为已编号；射击不会发射，因此恐怖分子与 IFV 乘客保留原生的单次爆炸。原版不变。
- #2944（NPExt 条目 14）：波保留 FireAt 的武器索引，其持续几何重新读取该槽位的 `GetFLH`，而不是硬编码的 `GetFLH(0)`（`0x00762AF0`、`0x00762CA9`）；声波格子伤害（`WaveClass::DamageArea @ 0x0075F330`、`0x0075F395`）读取该槽位的 `AmbientDamage` 与弹头；辐射光束的 `SpawnRadBeam` 锚点（`0x006FD620`）跟随开火槽位。原版通过 `TELE` 的 Secondary `MagneShake` 与 FV 的 `Weapon10/11` 到达 FLH 分支；声波分支在原版数据中处于休眠。原版保留主槽位，波的索引保持未设置，因此原版状态哈希不变。
- #2949（NPExt 条目 43）：单位 `Burst=1` 的一击会消耗双槽奇偶，使 FLH 横向镜像交替神盾的导弹发射；原生的余数把索引回绕到 0，每发都从同一侧出膛。只有单位采用它——DESO 与 SHK 是步兵，保留原生槽位——存储索引仍为 0/1，多槽连发不变。

### 武器、波与抛射物：来源、路径与射程

- #2946（NPExt 条目 59）：声波武器与运行中的电火花/火焰/电磁炮系统的 GetROF 提前返回（`0x006FCFE0..0x006FD036`）也会带上 ROF 能力缩减（`0x006FD0E2..0x006FD14C`），因此老兵与精英海豚、乌贼和效果武器保留装填加成。
- #2948（NPExt 条目 84）：跨结构桥的 InRange 起爆上限（`0x006F74D7..0x006F7504`）会查询抛射物的 `SubjectToCliffs=`——无视悬崖的抛射物可以轰击高三层以上的桥面；遵守悬崖的抛物线射击仍被拒绝。
- #2951（NPExt 条目 99）：导弹的飞行器目标死亡，或在有归航坪、不在空中时寿命耗尽，会丢失目标而不是改取地面格。原生的 PointerExpired 修补（`LoseTarget468430` / `PointerExpired468517` 的格子替换）把低空飞行器当作普通目标，于是击落一架正在降落的飞机的防空火力会飞进空军基地。归航坪（Aircraft+0x6CC）在飞行器整个生命周期内保持设置，因此停靠与起飞中的飞机也会走该分支。
- #2986（NPExt 条目 85）：磁波在其被持有的目标离开所有者武器 0 的 `Range=` 后衰减。原生的追踪衰减（`WaveClass::Update_Wave @ 0x00762AF0`）跳过类型 3，于是磁暴光束会无限距离跟随目标。其他类型 2172 轻子的界限会在原版 MagneticBeam 的 12 格射程内终止光束。

### 建筑放置、建造、经济与传感器

- #2930（NPExt 条目 53）：选中建筑的环半径（`GetSensorRange @ 0x004566B0`）不再查询 `SensorArray=`——`SensorArray=yes` 的建筑回落到其普通武器射程半径，而不再绘制 `CloakRadiusInCells=`。隐形发生器分支保持原生行为。
- #2953（NPExt 条目 17）：海军工厂的集结点只接受已解析的水面格。原生 `SetRallyPoint`（`0x00443860`）在两栖区解析点击，于是该区内的陆地格被接受，舰船搁浅。被拒绝的点击仍播放集结点提示音，而开局船坞若偏移格是陆地则没有集结点。
- #2965（NPExt 条目 6）：被拒绝的 `UndeploysInto=` 转换（`BuildingClass::Mission_Selling @ 0x00449C30`，Unlimbo 退款尾部 `0x0044A16B..0x0044A176`）会随建筑一起删除从未放置的 limbo 单位。原生保留它，于是它的 `Add_Tracking @ 0x004FF700` 计数持续计入 ShortGame 的 BaseUnit 总和，失败闸门（`HouseClass::Update` `0x004F8E92..0x004F8F77`）也就从不宣告被清空的房屋失败。这是 #2965 的一部分：拆解已在出售的船坞是另一处 VERA 与原生之间的差距。
- #2966（NPExt 条目 34）：`CanBeOccupied=` 建筑在红血及以下拒绝所有进入者，包括所有者（`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`，`IsRedHP` 位于 `0x00457D8F`），于是从战斗碉堡放出、被自家房屋弄到红血的步兵再也无法重新进驻。在 NPatch 下建筑自己的房屋豁免；其他房屋仍被拒绝。
- #2971（NPExt 条目 95）：由 MultiplayPassive 房屋拥有的科技建筑（`NeedsEngineer=`）会跳过 Grand_Opening 的 Idle18 + Active3..6 填充，而夺取时重跑 `Grand_Opening`（`BuildingClass::ChangeOwner`，`0x00448CEF`）会在非被动房屋拥有它后填上这些空槽。原生在首次开启时就填充（`0x0044632E..0x00446374`），没有所有权分支，于是场景放置的无主油井也会出油。为真实房屋放置时保留原生填充；交还给被动房屋的建筑保留现有槽位。
- #2978（NPExt 条目 18）：棱镜支援链行走（`0x0044B357..0x0044B4BD`）拒绝处于 body 状态 0 的塔（Building+534），于是未完工的塔在基地建设期间不再贡献光束。正在出售的塔处于同一状态，也会被拒绝。
- #2972（NPExt 条目 12）：玩家建造的 `SensorArray=` 建筑在开启时就会盖上 `SensorsSight=` 与 `DetectDisguiseRange=` 圆圈，尽管处于 Construction 任务；limbo 只移除这份盖下的沉积。原生 `AddSensorArrayAt @ 0x00455820` 拒绝生效中的 Construction 任务（已建成的 NAPSIS 仍持有的任务），而移除时又重读了当前所有者与有符号的 `CloakRadiusInCells=` 字节，留下负的边缘计数并抹掉夺取者的覆盖。建造者在被夺取后保留自己的圆圈（原生所有者不对称，残留）。此开关开启时，Ares 的计数传感器槽位不在此路径内。
- #2960（NPExt 条目 71）：工业工厂不折扣有机 VehicleType（海豚、乌贼）。原生 `TechnoTypeClass::Cost_Of`（0x00711F00）按 RTTI 选择 UnitsCostBonus 槽位，没有有机分支，于是 `FactoryPlant` 也乘了它们；NPatch 保留国家的 `Cost*Mult`，去掉工厂系数。
- #2954（NPExt 条目 49）：仍在建造中的战争工厂（`Building+534` 为 0）会扣住已完成的载具而不放出。原生 `Factory_AI` 只管生产开始，出口（`BuildingClass::Exit_Object @ 0x00443C60`）与传送带的 `PLACE` 尾部没有建造准入，于是载具离开未完工的工厂进入自己的占地并卡住。扣留只覆盖 `WeaponsFactory=` 生产者；克隆缸、医院、兵营、运输与增援出口保留全部原生准入，手动 `PLACE` 也会把完成对象留到之后的出口。

### 移动、坠毁、弹出、驻军与生命周期

- #2934（NPExt 条目 4）：`MakeInfantry=` 动画结束（`AnimClass::AI @ 0x00423AC0`，被拒 Unlimbo 分支 `0x00424B23`）会释放失败的创建，而不是把它留在 limbo。原生下，对被占用格子施放基因突变器会在每个完成的帧分配一个新野蛮人，且从不销毁被拒的那个——只要格子被堵住，对象就无界增长。动画仍会回退阶段并重试。
- #2956（NPExt 条目 19，第 1–3 部分）：被磁暴线圈举起的单位不是自航行的——被持有的移动不播放移动音效，按自身普通 `Speed=` 飞行而不是类型更高的 `JumpjetSpeed=`，投放既不播放坠毁语音也不播放坠毁音效。原生让受害者自己的步兵移动音效尾部跑在被持有的喷气路径上（`FootClass::AI @ 0x004DA530`），其跳过还会丢掉该尾部的 Main RNG 抽取（`0x004DAACB`），在 `0x54AD5C` 复制 Jumpjet 块，并抬起投放边缘的坠毁锁（`0x004DEBD3..0x004DEC5F`）。变更日志中「被持有飞行器死亡」的说法有误：原生先取飞行器死亡爆炸（`0x0041661F`），再 `Crash`（`0x00416694`）与 Jumpjet 投放（`0x0054AF33..0x0054AF60`），VERA 已经按这条路径下落。
- #2967（NPExt 条目 52）：没有环形出口时的手动驻军释放，在 NPatch 下是空操作，而不是 `KillOccupants(NULL)`（`SellBuilding @ 0x004580A9`，无出口分支 `0x00458180..0x00458190`），于是被围墙困住的驻军不再无击杀记录地消失。
- #2983（NPExt 条目 69）：水面 `DoAction` 重映射（`InfantryClass::Do_Action @ 0x0051D6F0`）把 Down 像 Walk/Stop 一样映射到 Tread，于是被命令在水面卧倒的谭雅或海豹使用踩踏姿势，而不是原生的游泳/站立不一致。

### 夺取、心灵控制、举升与反击

- #2939（NPExt 条目 81）：C4 爆破——按建筑当前生命值的一发致命强制数据包（`BuildingClass::Update`）——仍会在死亡尾声前触发所有者的 NotifyUnderAttack 警报。原生的非致命受击响应块从未为这个数据包运行。
- #2977（NPExt 条目 42）：已持有攻击目标的 AI 受害者不再因每次被命中而覆盖任务（`ShouldRetaliate` 的既有目标分支，`0x0070884A`）。原生只把该分支用于人类房屋，于是集火会把任何 AI 防御者重新对准最新的攻击者。报告描述的战斗要塞/棱镜塔充能循环就是同一次重新瞄准；它没有单独的运行时复现。
- #2943（NPExt 条目 13）：`BalloonHover=no` 直升机的坠毁也走 DeathWeapon 分支，而不只是 `BalloonHover=yes` 分支（`FootClass` 坠毁结尾）；坠毁的直升机无论悬浮还是坠落都会发射死亡武器。
- #2959（NPExt 条目 58）：乌贼所有者被击败、吞噬者死亡时，宿主的 `ParalysisTimer` 会随掉落的 `Parasite.Victim` 链接一起清除。原生只清除链接（`0x004D998C..0x004D99A4`），让舰船永久瘫痪。
- #2962（NPExt 条目 74，第 1、2 部分）：对正在举升的磁暴线圈按 Stop 会释放举升（`0x004C75F8` 尾部），而衰减的波——切换目标或追踪结束时——会释放仍被它持有的受害者。原生的 IDLE 事件只清无线电、目的地与目标，于是光束结束了而受害者还在飞。
- #2973（NPExt 条目 30）：夺取建筑会清除其他实体仍在指向它的攻击目标（`ChangeOwner` 任务尾部，`0x00448CEF`），并且当目标已与安放者结盟时 C4 会被拒绝，因此谭雅或鲍里斯无法炸掉这次夺取。
- #2974（NPExt 条目 62）：驻军心灵单位的控制链接跟随最外层运输外壳，而不是其陈旧的存储位置；原点使用 `TechnoClass+0x11C` 链。
- #2975（NPExt 条目 63）：选中战斗要塞或运输单位时，会通过 `CaptureManagerClass::DrawLinks` 显露坐在里面的心灵单位的控制链接。
- #2976（NPExt 条目 64）：所有者处于隐形状态的控制环不绘制，直到所有者解除隐形；动画及其状态不受影响。
- #2969（NPExt 条目 68）：工程师夺取被心灵控制的建筑会解除旧控制者的链接。原生 `TechnoClass::ChangeOwner` 只清 +2E0 的原始所有者，于是 `CaptureManager` 节点、+2C0 控制者、圆环与 +2CC 房屋控制者都存活下来，建筑继续计入控制者的上限。在 NPatch 下，普通结构转移先对旧控制者调用 `FreeUnit`，再用 +2E0 写入清除 +2CC；心灵控制释放保持自己的顺序。

### UI、呈现、音频与场景生命周期

- #2931（NPExt 条目 79）：场景切换会清除屏幕震动。原生的偏移是全局 Map 的 `+4`/`+8`（`0x0087F7E8`），只在战斗输入运行时衰减（`0x004F4BB0`），于是震动中途退出会让下一局带着残余镜头移动开始。
- #2932（NPExt 条目 82-83）：国家的初始老兵列表适用于侧边栏中每个可训练类别，而海军类型永远不会获得间谍授予的战争工厂老兵标记（只用其国家的初始老兵）。
- #2940（NPExt 条目 89）：仅处于超级武器选择状态时，按下编队键或切换维修/出售都会取消它，与这些 Display 设置器本就会清除的模式一致（`0x004AC660`、`0x004AC8C0`、`0x00731205`）。
- #2941（NPExt 条目 95）：即使暂停闸门拒绝该边缘，按键释放也会清除按住状态，因此被按住的滚动键无法在暂停或失焦后继续移动镜头。
- #2970（NPExt 条目 73）：进入 Selling 任务的建筑立即释放其加特林 `Report=` 循环，而不是等到第 2 阶段的 limbo 释放（`0x006F6C6B`），因此被出售的加特林炮是安静的。
- #2979（NPExt 条目 28）：动作判定的传送梯级也会在实体目标上捕捉仍在传送进入的演员。原生把传送进入分支限制在 Cell 目标，于是尚未现身的时间军团兵会落到攻击梯级的纯武器射程备选，并在友军上显示强制攻击光标。该梯级在传送进入期间会应答所有对象目标，包括敌人。
- #2980（NPExt 条目 45）：T 类型选择种子集不再扩充 `DeploysInto`/`UndeploysInto` 对应类型（`TypeSelect__BuildSeedTypeIDs @ 0x00732D10`，Type+0x404/+0x408），于是选中 MCV 时按 T 只收集 MCV，不会连带建造厂，反之亦然。Ares 构建跟随 `TypeSelectUseDeploy=`。
- #2984（NPExt 条目 70）：心灵控制解除音效只为涉及的两方播放——（原）控制者与单位回归的所有者。原生发出的是无房屋过滤的普通定位 VocAt，于是每个玩家都听得见。
- #2964（NPExt 条目 15）：`Spawned=yes` 的飞行器不可选中。原版 `ObjectClass::CanBeSelected`（0x005F6C30）只读 `Selectable=`，其 `TechnoClass::IsControllable`（0x00700C40）的拒绝又让该类型仍能被框选；NPExt 的 ext173 钩子（`0x5F6C5C -> 0xC2D1DB`，`WhatAmI==2`，`[type+0xD54]`）堵上了这一点。只有 NPExt 构建会改变；NPSE 2.0 保留原始行为。

## 原始项目与作者

VERA20K 用 Rust 实现文档所述行为。它既不加载也不修补 `gamemd.exe`，也不重新分发 NPatch 二进制文件。

NPatch（NewPatch）是由前 RockPatch 开发者 **CnCVK（VK）** 创建的、基于 RockPatch 的 YR 平台。该项目有多个版本：

- **NPatch 1.00** —— 由 CnCVK 发布的原始版本。
- **NPatch Extended（NPExt）** —— 由 **LH_Mouse** 于 2011 年 1 月作为 NPatch SE/AE 的扩展发布；其手册为 NPExt #169（2011），并致谢 pd 与 CnCVK。它比原始 NPatch 新，但比 NPSE 2.0 旧。VERA 的旧版 `EnableAIBuildLimitation` 路径引用 NPExt 的 `ext173` 读取器（`0xC2D132`，闸门 `0xC2CF67`）。
- **NPatch Special Edition（NPSE）** —— CnCVK 的 NPatch 下载页上的安装包 #0020。**NPSE 2.0 #359** 的手册与变更日志由 **lydjjlyd** 撰写；其最新条目日期为 2026-07-07。
- **NPatch Autumn Edition（NPAE）** —— 同一页面上的安装包 #0011。

NPSE 2.0 手册致谢其测试者 **我爱二次元**、**蓝天白云fd**、**好人先昇**、**行少** 与 **凌敏SHOS**。该手册及其发行版是上文 `0xC3xxxx` 地址的来源。

简体中文：[扩展支持与原作者](credits.md)。

<a id="cross-extension-compatibility"></a>
## 跨扩展兼容性

Ares、Phobos 与 NPatch 彼此正交、可以混用。Ares 与 NPatch 存在于每个构建中，由游戏数据开启（[Ares](ares.md)、`rules::npatch_switch`），Phobos 已移植的部分也是如此；Phobos 的其余部分尚未移植，因此没有构建包含它（[Phobos](phobos.md)）。

无论 Ares 是否在运行、其他能力是否编译进来，每个已实现的功能都必须照常工作。一条链可以依赖另一个**能力自身**的状态（例如只有 Phobos 类型才会读取的 Phobos 键），但不得假设其他功能不存在，也不得重新占有另一个能力已经拥有的状态。当两个扩展触及同一处原生位置时，一方按原生优先级胜出，另一方保留自己的所有者——Phobos 的辐射激活取代原版激活、同时为缺少该能力的构建保留原版替代，就是要遵循的模式。

额外阵营只有一套键：Ares 的每阵营节（`[Fourth]`、`[Fifth]`……）。Ares 关闭时，NPatch 为 Side 3 及之后开启同一个读取器，但不再定义并行的 `[General] Fourth*`、`[AI] FourthBaseDefenses=`、EVAMD `Fourth=` 或 `FourthLoad` 集合。因此 Ares 与 NPatch 不会逐字段冲突：两者读同一个键，唯一回退是该阵营的初始化值。

构建能力按组合记录：某个组合的存档无法在另一个组合中加载，所以混合构建永远不会读到单扩展构建写出的存档。NPatch 在成为逐局开关后离开了该矩阵：每个构建都携带它，带 NPatch 键的对局通过规则摘要而非构建标记与原版对局区分。仍带 `npatch` 特性的构建写出的存档会写明该能力，并被当前构建拒绝，同时指出不匹配之处。
