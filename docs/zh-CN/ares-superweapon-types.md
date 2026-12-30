---
layout: default
title: "适用于原版 Chronosphere、Nuke、Dominator 和 Genetic Mutator 的可选 Ares 处理程序"
lang: zh-CN
---

# 适用于原版 Chronosphere、Nuke、Dominator 和 Genetic Mutator 的可选 Ares 处理程序

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

带 `ares.mix` 的游戏在每个构建中都会读取并播放这些键（[Ares](ares.md)）；其他游戏保留原来的超级武器。

```ini
[ChronoSphereSpecial]
Chronosphere.KillTeleporters=yes
Chronosphere.KillCargo=yes
SW.Range=5,5
SW.PostDependent=ChronoWarpSpecial

[CLEG]
Chronoshift.Allow=no

[NukeSpecial]
Nuke.Payload=NukePayload
Nuke.TakeOff=NUKETO
Nuke.PsiWarning=PSIWARN
Nuke.SiloLaunch=yes
SW.Damage=1500
Light.Red=120

[NUKE]
NukeFlash.Duration=45
PreImpactAnim=NUKEBALL

[PsychicDominatorSpecial]
Dominator.FireAtPercentage=50
Dominator.PermanentCapture=no
Dominator.CaptureImmuneToPsionics=no
SW.Deferment=30

[GeneticConverterSpecial]
Mutate.IgnoreCyborg=yes
Mutate.KillNatural=no
```

这些移植遵循 Rust 代码旁引用的已安装 Ares 3.0 主体（`Misc/SWTypes/` 处理器和 `Ext/SWType` 钩子）；不会加载 Ares DLL。

## 重定向

在 Ares 游戏中，原版 `Type=` 的 ChronoSphere、ChronoWarp、MultiMissile、PsychicDominator 和 GeneticConverter 会交给各自的 NewSWType 处理器，走[通用键](ares-superweapon-common.md)介绍的调度：每个处理器的 Initialize 在带该段的第一次规则遍历中设置默认值，其 LoadFromINI 读取自己的键，自定义动作取代 `Action=`，`PreClick`/`PostClick` 来自处理器的 Flags，`PreDependent` 为 -1。它的 Activate 取代原版的 Launch 分支；被拒绝的 Activate（没有 ChronoSphere 来源的 ChronoWarp、没有发射井或载荷的 Nuke）会落回原版分支。随后通用 Launch 计一次发射、播放该类型的 `EVA.Activated`、结算 `Money.Amount`、构建 `SW.Animation`、播放 `SW.Sound`、抬起雷达事件并打印 `Message.Launch`，每一项都可能被 Flags 跳过；它还会记住阵营最后使用的 Super（`SWLastIndex`），PostClick 的 Super 以它作为来源。

力盾保留原版处理器，只是和 Protect 一样，罩住圆内占有任一格的每座建筑，而不只是中心在圆内的建筑。铁幕、伞降、间谍飞机、闪电风暴和心灵启示使用它们的 Ares 重定向。

## 心灵启示

Ares 的 `Type=PsychicReveal` 用 `SW.Range` 同时决定目标光标和探索区域。单个正值给出目标周围的一个圆；宽度加正高度给出一个矩形。`SW.Range=-1` 直接从图标揭示可玩地图。范围缺失或为 `SW.Range=-1,-1` 时使用 `[CombatDamage] PsychicRevealRadius`，上限为 10。

## 超时空传送仪

ChronoSphere 记录目标格，并在其上以 `SW.AnimationHeight`（默认 5）的高度循环 `SW.Animation`（否则 `ChronoPlacement=`），只显示给所有者的队伍；玩家点击时，若 `SW.PostDependent` 指向某个 ChronoWarp 就选它，否则选第一个 ChronoWarp。它的 Flags 跳过通用动画、EVA、金钱、雷达事件、消息和清理。

ChronoWarp 从阵营最后使用的 Super 出发，那个 Super 必须是 ChronoSphere，并使用该类型的键：雷达事件、`Chronosphere.BlastSrc`/`.BlastDest`（否则 `ChronoBlast=`/`ChronoBlastDest=`），以及其 `SW.Range`（默认 3x3）上每个通过 `SW.AffectsHouse`/`SW.AffectsTarget`（默认步兵和单位）和 `Chronoshift.Allow` 准入的 Techno。被定住、在空中和正在扭曲的 Techno，没有 `Chronosphere.AffectsUnwarpable` 的 `Warpable=no` 者，没有 `.AffectsIronCurtain` 的铁幕保护者，以及陆上战争工厂中的单位，都留在原地。`Organic=` 者在 `.KillOrganic` 下死亡（传送者只在 `.KillTeleporters` 下死亡）；`.KillCargo` 杀死其余单位的乘客。`Foot` 的目的地是自己的坐标加上目标格的偏移；其移动器的轨迹被强制到自己的坐标，因此扭曲结束后 `Drive` 的目的地仍留在源格，单位会开回去（见第 2 部分）。

## 核弹

充能完毕的核弹从所有者第一个位于 `SW.RangeMinimum`/`.RangeMaximum` 内、已供电的 `NukeSilo=` 发射场发射（除非是一次性授权或 `Nuke.SiloLaunch=no`）：发射井的导弹显示 `Nuke.PsiWarning`（为 none 则不警告）和 `Nuke.TakeOff`（否则 `NukeTakeOff=`）。否则 `Nuke.Payload` 立即落在该格上。盟友客户端会看到雷达事件；`SW.ActivationSound`（否则 `DigSound=`）播放。下落的核弹在设置了 `SW.Damage` 和 `SW.Warhead` 时使用该类型的载荷。

任何子弹的命中都遵循其弹头的 `NukeFlash.Duration` 和 `PreImpactAnim`（`NUKE` 弹头默认为 30 和 `NUKEBALL`）；超级武器的核弹还会升到地面、抬起雷达事件，并默认闪光 30 帧，除非 `Light.Enabled=no`。`PreImpactAnim.Moves` 让等待中的子弹停在自己的动画上。

## 心灵支配者

充能完毕的支配者在 `SW.Deferment` 帧后启动状态机：在目标格上方播放 `Dominator.FirstAnim`（否则 `DominatorFirstAnim=`），高度 `Dominator.FirstAnimHeight`（750），播放 `SW.ActivationSound`、`Message.Activate`；在其帧数的 `Dominator.FireAtPercentage` 处发动打击：`Dominator.Ripple` 的屏幕波纹、`Dominator.SecondAnim`、GetDamage/GetWarhead（`SW.Damage`/`SW.Warhead`，否则 `DominatorDamage=`/`DominatorWarhead=`），并且在 `Dominator.Capture` 下，`SW.Range` 上（默认 `DominatorCaptureRange=` 的扩散范围）每个通过 SW 过滤和 `.CaptureMindControlled`、`.CapturePermaMindControlled`、`.CaptureImmuneToPsionics` 准入的 Techno 加入发射者，`.PermanentCapture` 时为永久，并由 `.ControlAnim` 环绕。已有一个运行时再次发射会打印 `Message.Abort`（`Msg:DominatorActive`）。它运行期间，`Light.*` 给场景染色：`Light.Enabled=no` 保持正常光照，`Light.Ambient` 和 `Light.Red`/`.Green`/`.Blue` 替换 Dominator 光照的值。核弹闪光在开始时也以同样方式采用其类型的 `Light.*`。

## 基因突变者

有 `Mutate.Explosion`（否则 `MutateExplosion=`）时，造成一次 `SW.Damage`（10000）的范围命中；否则 `SW.Range`（默认 3x3）上的每个步兵失去其 Strength：`Natural=` 者在 `Mutate.KillNatural` 下用 `C4Warhead=`，其他单位用该弹头，并在 `Mutate.IgnoreCyborg`/`.IgnoreNotHuman` 下放过 `Cyborg=`/`NotHuman=` 者。通用 Launch 构建 `SW.Animation`（否则 `IonBlast=`），并播放 `SW.Sound`（否则 `GeneticMutatorActivateSound=`）。

## 不包括在内

核弹闪光之后的重新点亮（CurrentNukeType）没有应用。其他原版重定向、`NoCursor`/`Cursor` 和 Ares 触发事件仍在这个移植之外；下面的第 2 部分列出它添加了什么、还有哪些仍然不在其中。

## 第 2 部分：建筑的时间转移、腾出空间、间谍飞机

```ini
[General]
ChronoInfantryCrush=no

[ChronoSphereSpecial]
SW.AffectsTarget=all
Chronosphere.AffectsUndeployable=yes
Chronosphere.BlowUnplaceable=no

[GAPILE]
Chronoshift.IsVehicle=yes

[HTNK]
Chronoshift.Crushable=no

[SpyPlaneSpecial]
SpyPlane.Count=2
SpyPlane.Type=SPYP
SpyPlane.Mission=SpyplaneApproach
```

**建筑。** 通过 ChronoWarp 过滤器的建筑（`SW.AffectsTarget` 含建筑；`UndeploysInto=` 者在 `Chronosphere.AffectsUndeployable` 下；像车辆一样放置者，或单位受影响时 `Chronoshift.IsVehicle` 者在 `.ReconsiderBuildings` 下）会清空其坦克掩体、断开联系、在 `.KillCargo` 下失去乘客、不再成为目标（子弹失去它）、算作已扭曲出（其 AI 冻结）并离线。发射后 `ChronoDelay` 帧，它离开地图，并在目标周围第一个可放置它的格子上按原朝向返回（建筑只试目标本身，车辆试十圈）；否则回到原位，并且作为车辆或在 `.BlowUnplaceable`（默认）下，以 `C4Warhead=` 承受等同其 Strength 的伤害，记在发射者头上。被时间抹除持有的建筑仍会被移除。

**腾出空间。** 扭曲的物体会像以前一样杀死落点格上的单位，但 `Chronoshift.Crushable=no` 的物体像铁幕保护一样受到保护（改为到达者死亡）；在 `[General] ChronoInfantryCrush=no` 下，到达的步兵会死在任何非步兵物体上。

**单位开回去。** Ares 的扭曲会把单位的 `Drive` 或 `Ship` 轨迹强制到它扭曲出发的坐标。Teleport 状态、它们的 END 或 `Foot` AI 都不会重置暂存的移动器，所以它再次激活后，Process 会指向源格，单位便开回去，除非源格不可达；Launchpad 上的 Ares 错误报告 896231 描述了时间转移坦克开回去的回归。VERA 保留了这一行为。

**间谍飞机。** `Type=SpyPlane` 交给 Ares 处理器：已充能的发射会把 `SpyPlane.Count`（1）架 `SpyPlane.Type`（`SPYP`）飞机以 `SpyPlane.Mission`（`SpyplaneApproach`）任务派往该格，不抬起雷达事件，并播放 `EVA_SpyPlaneReady` 作为就绪线。

**单位交付。** `Deliver.BaseNormal=no` 的建筑不为电脑规划预留基地空间，放置它也不会扩展基地。

### 仍未包含在内

- EMPulse 和 `Type=DropPod`（第 4 部分加入 EMPulse 和 DropPod 读取器）。
- 建筑时间转移期间，它的灯保持亮着，隐身发生器继续隐身，且 `AboutToChronoshift` 没有读取器（Ares 自己的 CanWarpTarget 未移植）。
- 未知的 `SpyPlane.Type` 不发送任何东西（原生会越界读取），地图外目标格也不会被共享的虚拟格替换。

## 第 3 部分：闪电风暴

```ini
[LightningStormSpecial]
SW.Deferment=100
SW.Damage=300
SW.Range=8
Lightning.Duration=360
Lightning.HitDelay=6
Lightning.ScatterCount=3
Lightning.Clouds=WCCLOUD1
Lightning.BoltExplosion=EXPLOLB
Lightning.RadarOutage=120
Lightning.RadarOutageAffects=all
Light.Red=40

[GAPOWR]
LightningRod=yes
LightningRod.Modifier=0.5
```

`Type=LightningStorm` 交给 Ares 处理器：其 Initialize 把 `Lightning.ScatterCount` 设为 1、`.DebrisMin`/`.DebrisMax` 设为 2/4、`.RadarOutageAffects` 设为敌人，并设置 EVA 线（`EVA_LightningStormReady`、`EVA_LightningStormCreated`、`EVA_WeatherDeviceReady`）和消息（发射用 `TXT_LIGHTNING_STORM_APPROACHING`，激活用 `TXT_LIGHTNING_STORM`，中止用 `Msg:LightningStormActive`）。正在肆虐或倒计时的风暴拒绝发射，并为所有者打印 `Message.Abort`。发射会让该 Super 成为当前风暴，并在 `SW.Deferment`（否则 `LightningDeferment=`）之后以 `Lightning.Duration`（否则 `LightningStormDuration=`）启动；通用发射会说 `EVA.Activated`，但不打印消息，也不抬起雷达事件。

该风暴为当前时，原版风暴的 Start、Process、CreateCloudBolt 和 GroundStrike 遵循该类型的键，且每次抽取都是 `RandomRanged`：

- 倒计时每 225 帧在 `Lightning.PrintText`（否则 `LightningPrintText=`）下打印 `Message.Launch`，不带 EVA 线。
- 启动时会让 `Lightning.RadarOutageAffects` 指名的每个阵营雷达中断 `Lightning.RadarOutage`（否则 `LightningStormDuration=`）帧，打印 `Message.Activate`，播放 `SW.ActivationSound`（否则 `StormSound=`），并在 `SW.CreateRadarEvent` 下抬起雷达事件。它的 `Light.*` 给风暴光照染色。
- 每 `Lightning.HitDelay` 帧有一朵云聚集到该格上，每 `Lightning.ScatterDelay` 帧有一朵散开的云，在 `SW.Range` 内最多尝试 `Lightning.ScatterCount` 次（否则是边长 `LightningCellSpread=` 的正方形；高度大于 0 时也会限制距离）。若某格上的建筑是 `LightningRod=` 类型，或同格内紧邻该杆，则尝试会击中该杆，除非 `Lightning.IgnoreLightningRod`；距离云不到 `Lightning.Separation` 格的尝试会失败。
- 云是位于格子上方 `Lightning.CloudHeight` 处的 `Lightning.Clouds`（负高度取第一道闪电半幅图像高度）。打击采用 `Lightning.Bolts`、`Lightning.Sounds`、`SW.Damage`（乘以被击中杆的 `LightningRod.Modifier`）和 `SW.Warhead`，以 `Lightning.BoltExplosion` 爆炸（风暴当前时，该弹头对任何武器都适用），并抛出 `Lightning.DebrisMin`..`DebrisMax` 块 `Lightning.Debris`。未设置的列表回退到 `[General]` 中的列表。

在 Ares 游戏中，每场风暴（包括触发器引发的）从存活帧数过半起按列表顺序击打云朵；触发器引发的风暴在其他方面仍按原版规则。持续时间低于 -1 的核弹闪光永不结束。

### 第 3 部分之后仍未包含在内

- 建筑时间转移的光照和隐身发生器、`AboutToChronoshift` 和 Ares 的 CanWarpTarget（见第 2 部分的列表）；EMPulse 和 DropPod 属于第 4 部分。
- 风暴、核弹闪光或支配者处于活动状态时构建的调色板采用原版颜色，而不是该类型的 `Light.*`（钩子 `0x555E50`）。

## 第 4 部分：EMPulse 和 DropPod 读取器

```ini
[SuperWeaponTypes]
0=EMPulseSpecial

[EMPulseSpecial]
Type=EMPulse
SW.MaxCount=2
SW.RangeMaximum=-1
EMPulse.Linked=no
EMPulse.TargetSelf=no
EMPulse.PulseDelay=32
EMPulse.PulseBall=PULSBALL
EMPulse.Cannons=NAEMPC

[NAEMPC]
EMPulseCannon=yes
SuperWeapon=EMPulseSpecial
Primary=EMPulseShell
```

**原版 EMP 炮。** gamemd 仍保留《泰伯利亚之日》的 EMP 炮，作为 Missile 任务的另一条分支。带发射类型时，建筑先向阵营的 `NukeTarget` 发射武器 0 并排队 Guard。`EMPulseCannon=` 建筑随后把车身转向阵营的 EMP 目标，把炮管转到炮弹的弹道俯仰，在射击坐标显示 `PULSBALL`，等待 32 帧，并从炮塔枢轴发射武器 0 的炮弹。炮弹以重力按距离给出的发射速度的四分之三起步；若不行，以该速度的 1.25 倍重试弹道，否则俯仰取 `0xFA00`。然后 `Turret=` 类型的后坐分支就位，一次 Main 抽取选择 `Report=` 音效。最后炮管放平，建筑回到 Guard。原版数据从不会走到这里：只有 MultiMissile 发射会在发射井上排队 Missile，且没有原版类型设置 `EMPulseCannon=`。

**`Type=EMPulse`。** 处理器以 `SW.MaxCount` 1、`SW.RangeMinimum` 0、`SW.RangeMaximum` -1、攻击光标和无 AI 模式开始。发射场是 `EMPulse.Cannons` 中列出的类型、存活且已供电的建筑，无论它提供什么。没有该列表时，是提供 `EMPulseCannon=` 的建筑。每个站点的范围取该类型的范围；最大或最小值为负时，按武器 0 的 `Range=` 或 `MinimumRange=` 折算成整格。`EMPulse.TargetSelf` 下不需要目标（无动作），也不需要任何站点在范围内。发射设置阵营的 EMP 目标，并遍历阵营的建筑。范围内最多 `SW.MaxCount` 个站点（负数表示全部），或 `EMPulse.Linked` 下的任何站点，各自记住该 Super 和格子，并通过 Missile 任务发射。`EMPulse.TargetSelf` 下，每个站点改为在自己的坐标引爆武器 0 的子弹。列表中没有 `EMPulseCannon=` 的建筑只向该格发射武器 0，然后回到 Guard。炮台显示该 Super 的 `EMPulse.PulseBall`（允许为 none），并等待其 `EMPulse.PulseDelay`。通用发射、金钱和触发事件 75/77 与其他新类型一样工作。

**`Type=DropPod`** 的读取器在这里；第 5 部分加入它的发射。`DropPod.Minimum`、`.Maximum`、`.Veterancy`（2.0）和 `.Types` 每遍读取，`[General] DropPodTrailer=`、`DropPodTypes=`、`DropPodMinimum=` 和 `DropPodMaximum=` 也一样。每个类型引用都是一次 Find；未知名称跳过。处理器设置其 EVA 线和 DropPod AI 模式。

### 第 4 部分之后仍未包含在内

- `Type=DropPod` 的发射：见第 5 部分。
- 武器 0 为 `IsLaser=` 的 EMP 炮通过 vt+0x2C8 的激光分支（`0x0043E968`）瞄准炮管；VERA 使用 EMP 分支。没有弹道能到达该格时，原版炮管会取一个未初始化的字；VERA 的炮管算作已瞄准。
- 没有武器 0 的炮会让原版游戏崩溃（`0x0043E95A`）；VERA 让它停住。原版中不存在的 `PULSBALL` 会被越界读取；VERA 不显示任何东西。没有 `Report=` 的原版武器会除以零；VERA 不播放任何声音（与 Ares 的钩子 44D4CA 相同）。
- 被占用炮台的炮塔枢轴会走未占用时的分支：不读取占用者的移植。
- 建筑构造函数的炮管设置（`0x0043BA5E`、`0x0043BACB`）未移植；炮管从 Unlimbo 留下的位置开始。
- TargetSelf 爆炸在遍历过程中移除阵营的一栋建筑时，原生会跳过下一栋建筑（向量移位）；VERA 不会跳过。
- 调色板 `Light.*`（钩子 `0x555E50`）仍未应用（见第 3 部分）。

## 第 5 部分：DropPod 发射

```ini
[General]
DropPodTypes=E1,MTNK
DropPodMinimum=2
DropPodMaximum=4
DropPodTrailer=SMOKEY
DropPodWeapon=Vulcan2
DropPodHeight=2000
DropPodSpeed=75
DropPodAngle=0.79
DropPod=DROPPOD,DROPPOD2

[AudioVisual]
DropPodPuff=DROPEXP
AtmosphereEntry=PODRING

[DropPodSpecial]
Type=DropPod
DropPod.Types=MTNK
DropPod.Veterancy=1.0
```

`Type=DropPod` 现在分派到 SW_DropPod::Activate（`10070E40`、`sim::superweapon::drop_pod`）。没有类型（`DropPod.Types`，否则 `DropPodTypes=`）时拒绝，否则总会激活。一次 Scenario 抽取在 `DropPod.Minimum`/`.Maximum` 之间选出数量（否则用 `[General]` 中的一对）；每个单位的三次尝试各抽取一个类型（抽到 BuildingType 会结束投放），为发射者创建至少 `DropPod.Veterancy`（受 `VeteranCap=` 限制）的该单位，取当前格附近可供轮式移动通过的格（`Find_Nearby_Passable_Cell @ 0x0056DC20`），并在该格对其开放时用 TechnoExt::CreateWithDroppod（`10044030`）让它降落。随后第二次抽取决定从该格八个邻居中的哪一格开始行走；单位可以进入的第一个格成为当前格。仍处于 limbo 的单位会被删除。

CreateWithDroppod 给 `Foot` 装上 gamemd 的 DropPod 移动器，叠加在它自己的移动器之上（VERA 把吊舱保存为 `Foot` 的 `DropPodFlight`；设置期间，`FootClass::AI` 的 Process 由吊舱执行），把该格发布为 `NavCom`，排队 Guard 并朝北。吊舱的 Move_To（`0x004B6040`）把 `Foot` 放到地面之上 `DropPodHeight=`（1500）处，沿 `DropPodAngle=`（pi/2，读取时夹入 [pi/8, 3pi/8]）向 +X 回推，若该点离开战场则向 -X，并显示 `AtmosphereEntry=`。其 Process（`0x004B5B70`）每帧沿该角度移动 `Foot` `max(height / 10 + 2, DropPodSpeed=)`（40）；每三帧，`DropPodWeapon=` 扫射该格附近的一点，造成两倍 Damage，除非那里站着盟友。落地后，`Foot` 在自己的 Location 以 `DropPodPuff=` 和 `DropPod=` 的第 0 项（从远侧进入时为第 1 项）再次离开 limbo，待机，开始其任务并散开；被拒绝的 Unlimbo 会炸出 100 `C4Warhead=` 并让它留在 limbo。原版 RulesClass 的键只在 Ares 游戏中保留：没有任何原版路径会安装 DropPod 移动器。

电脑阵营通过 Ares AI 的 DropPod 模式（`PickTarget` `10038640`，分支 `0x13`）发射：一次 Scenario `RandomRanged(1, 4)` 选出区域（北、东、南、西），`HouseClass::PickRandomCellInZone @ 0x00501AC0` 在其中选一个随机格（距基地 `RandomRanged(radius, 2 * radius)` 个 `leptons`，半径夹入 `0x300..0x800`，朝向由一次原始抽取决定，夹入与区域朝向相差 `0x2000` 以内，并夹入战场），该处附近可供 `Foot` 通行的格（`Find_Nearby_Passable_Cell`，1x1，允许桥）就是目标，除非它为空或 `CanFireAt` 拒绝。同一移植中的区域 0 是基地返回搜索（`House500200`）使用的区域。

| gamemd 钩子 | Ares.dll | 名称 | 处理方式 |
| --- | --- | --- | --- |
| `0x4B5EB0` | `1005C8B0` | DropPodLocomotionClass_ILocomotion_Process_Smoke | 已移植：`DropPodTrailer=`（未设置时 SMOKEY）每 6 帧，无论是否有武器。 |
| `0x4B5F9E` | `1005C890` | DropPodLocomotionClass_ILocomotion_Process_Report | 已移植：没有 `Report=` 的武器不播放报告音；Main 抽取保留。 |
| `0x4B619F` | `1005C870` | DropPodLocomotionClass_ILocomotion_MoveTo_AtmosphereEntry | 已移植：未设置时不播放 AtmosphereEntry 动画。 |

### 第 5 部分之后仍未包含在内

- 负的 DropPod 数量在原生会循环约 2^32 次尝试；VERA 一次也不做。
- CreateWithDroppod 的 SetDestination 只运行 `Foot` 尾部（`NavCom` 和吊舱的 Move_To），不运行类设置器的前导；`Teleporter=` 单位的设置分支不会被走。它的 See(0, 0) 重复了 Unlimbo 的揭示。
- 吊舱飞行期间，Is_Moving、层和任务的 Move_To 会到达 `Foot` 自己的移动器，而该移动器原生保持挂起、不被询问；在空中发现目标的 Guard 可能留下一个 `Drive` 目的地。
- 越过 `DropPod=` 末尾的着陆（没有第 0 项，或远侧进入没有第 1 项）在原生会越界读取；VERA 不显示吊舱。
