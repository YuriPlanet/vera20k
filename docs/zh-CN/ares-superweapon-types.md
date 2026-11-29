---
layout: default
title: "适用于库存 Chronosphere、Nuke、Dominator 和 Genetic Mutator 的可选 Ares 处理程序"
lang: zh-CN
---

# 适用于库存 Chronosphere、Nuke、Dominator 和 Genetic Mutator 的可选 Ares 处理程序 <a id="optional-ares-handlers-for-the-stock-chronosphere-nuke-dominator-and-genetic-mutator"></a>

[English](../ares-superweapon-types.md) · **简体中文** · [Deutsch](../de/ares-superweapon-types.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


搭载 `ares.mix` 的游戏会在每个版本中读取并播放这些键 ([Ares](ares.md))；其他游戏保留原来的超级武器。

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

这些端口遵循 Rust 旁边引用的已安装的 Ares 3.0 主体（`Misc/SWTypes/` 处理程序和 `Ext/SWType` 挂钩）；没有加载 Ares DLL。

## 重定向 <a id="the-redirect"></a>

在 Ares 游戏中，库存 `Type=` ChronoSphere、ChronoWarp、MultiMissile、PsychicDominator 和 GeneticConverter 被交给它们的 NewSWType 处理程序，在调度 [the common keys](ares-superweapon-common.md) 中介绍：每个处理程序的初始化在第一个规则传递中设置其默认值，其 LoadFromINI 读取其键，自定义操作替换 `Action=`、`PreClick`/`PostClick` 来来自处理程序的标志和`PreDependent` 是-1。它的Activate 取代了库存的Launch 外壳；被拒绝的激活（没有 ChronoSphere 源的 ChronoWarp、没有发射井或有效载荷的 Nuke）会落入库存箱。然后，通用 Launch 计算射击次数、播放类型的 `EVA.Activated`、结算 `Money.Amount`、构建 `SW.Animation`、播放 `SW.Sound`、引发雷达事件并打印 `Message.Launch`（除非 Flags 跳过它），并记住 House 的最后一个 Super (SWLastIndex)，PostClick Super 将其用作其源。

铁幕和力盾保留了他们的库存管理人员。伞降、间谍飞机、闪电风暴和心灵揭示使用他们的Ares重定向。

## 心灵启示 <a id="psychic-reveal"></a>

Ares `Type=PsychicReveal` 使用 `SW.Range` 作为其目标光标和探索区域。单个正值给出围绕目标的一个圆，宽度和正高度给出一个矩形。 `SW.Range=-1` 直接从客串中展示可玩地图。不存在的范围或 `SW.Range=-1,-1` 使用 `[CombatDamage] PsychicRevealRadius`，上限为 10。

## 超时空传送仪 <a id="chronosphere"></a>

ChronoSphere 存储单元并在其上循环`SW.Animation`（否则`ChronoPlacement=`）`SW.AnimationHeight`（默认5），显示给所有者的团队；当玩家点击命名 ChronoWarp 时，会选择`SW.PostDependent`，否则选择第一个 ChronoWarp。它的旗帜跳过了常见的动画、EVA、金钱、雷达事件、消息和清理。

ChronoWarp 来自 House 的最后一个 Super，它必须是 ChronoSphere，具有该类型的键：雷达事件，`Chronosphere.BlastSrc`/`.BlastDest`（其他 `ChronoBlast=`/`ChronoBlastDest=`），以及 `SW.AffectsHouse`/`SW.AffectsTarget`（默认步兵和单位）承认的 `SW.Range`（默认 3x3）上的每个 Techno 和`Chronoshift.Allow`。固定的、空中的和扭曲的技术，没有`Chronosphere.AffectsUnwarpable`的`Warpable=no`，没有`.AffectsIronCurtain`的窗帘和陆战工厂中的单位。 `Organic=` 会在 `.KillOrganic` 下死亡（传送器仅适用于 `.KillTeleporters`）； `.KillCargo` 杀死了其他人的乘客。脚的目的地是它自己的坐标，移动了目标单元格的偏移量；它的运动机的轨迹被强制到它自己的坐标，一旦曲速结束，驱动器的目的地就会离开源块，因此单元会驱动回来（参见第 2 部分）。

## 核弹 <a id="nuke"></a>

一枚带电的核弹从`SW.RangeMinimum`/`.RangeMaximum`（除非一次性授权或`Nuke.SiloLaunch=no`）内拥有者的第一个动力`NukeSilo=`发射场发射：发射井的导弹显示`Nuke.PsiWarning`（无：无警告）和`Nuke.TakeOff`（否则`NukeTakeOff=`）。否则`Nuke.Payload`会立即掉落在电池上。联盟客户看到雷达事件； `SW.ActivationSound`（否则`DigSound=`）播放。落下的核武器在设置时使用`SW.Damage` 和`SW.Warhead` 类型的有效负载。

任何子弹的影响都遵循其弹头的`NukeFlash.Duration`和`PreImpactAnim`（`NUKE`弹头默认为30和NUKEBALL）；超级武器的核武器也会升到地面，引发雷达事件并默认闪烁 30 帧，除非`Light.Enabled=no`。 `PreImpactAnim.Moves` 将等待的子弹保持在其动画上。

## 心灵支配者 <a id="psychic-dominator"></a>

带电的支配者在 `SW.Deferment` 帧后启动其状态机： `Dominator.FirstAnim` (else `DominatorFirstAnim=`) `Dominator.FirstAnimHeight` (750) over the cell, `SW.ActivationSound`, `Message.Activate`;在 `Dominator.FireAtPercentage` 的帧中，攻击：`Dominator.Ripple` 的屏幕波纹、`Dominator.SecondAnim`、GetDamage/GetWarhead（`SW.Damage`/`SW.Warhead`，其他 `DominatorDamage=`/`DominatorWarhead=`）以及`Dominator.Capture`，`SW.Range` 上的每个 Techno（默认 `DominatorCaptureRange=` 传播），SW 过滤并`.CaptureMindControlled`、`.CapturePermaMindControlled`、`.CaptureImmuneToPsionics` 承认加入发射者，永久与`.PermanentCapture` 在一起，由`.ControlAnim` 环住。当一次运行时第二次启动会打印 `Message.Abort` (`Msg:DominatorActive`)。它的 `Light.*` 在运行时对场景进行着色：`Light.Enabled=no` 保持正常灯光，`Light.Ambient` 和 `Light.Red`/`.Green`/ `.Blue` 替换 Dominator 灯光的值。 Nuke Flash 在启动时以相同的方式获取其类型 `Light.*`。

## 基因突变者 <a id="genetic-mutator"></a>

使用`Mutate.Explosion`（否则`MutateExplosion=`）击中`SW.Damage`的一处区域（10000）；否则`SW.Range`（默认3x3）上的每个步兵都会获得其力量：`C4Warhead=`为`Natural=`，`Mutate.KillNatural`为其他人的弹头，保留`Cyborg=`/`NotHuman=`在`Mutate.IgnoreCyborg`/`.IgnoreNotHuman`下的`Cyborg=`/`NotHuman=`。通用 Launch 构建`SW.Animation`（否则`IonBlast=`）并播放`SW.Sound`（否则`GeneticMutatorActivateSound=`）。

## 不包括在内 <a id="not-included"></a>

不应用核武器闪光的后续重新点亮（CurrentNukeType）。其他库存重定向、`NoCursor`/`Cursor` 和 Ares 触发事件保留在该端口之外；下面的第 2 部分列出了它添加的内容以及仍然保留的内容。

## 第 2 部分：建造时移、腾出空间、间谍飞机 <a id="part-2-building-chronoshift-make-room-spy-plane"></a>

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

**建筑物。** ChronoWarp过滤器承认的建筑物（`SW.AffectsTarget`与建筑物，`UndeploysInto=`在`Chronosphere.AffectsUndeployable`下，像车辆一样放置，或`Chronoshift.IsVehicle`在`.ReconsiderBuildings`下，当单位受到影响时）清空其坦克掩体，断开其联系人，在`.KillCargo`下失去乘客，不再成为目标（子弹失去它），算作扭曲（其人工智能冻结）并离线。 `ChronoDelay` 发射后的帧，它离开地图，并像以前一样返回到其目标周围的第一个可以放置它的单元格（仅目标本身为建筑物，十个环为车辆）；否则，它会返回到原来的位置，并且作为载具或在`.BlowUnplaceable`（默认）下，将其强度视为`C4Warhead=` 归于发射者的伤害。被时间擦除所控制的建筑物仍会被移除。

**腾出空间。** 扭曲的物体会像以前一样杀死其着陆单元上的物体，但`Chronoshift.Crushable=no`物体像铁幕物体一样受到保护（到达的物体会死亡），而随着`[General] ChronoInfantryCrush=no`到达的步兵会死于任何非步兵的东西。

**单位向后行驶。**Ares扭曲迫使单位的驾驶或船舶轨迹到达其扭曲的坐标。 Teleport 中没有任何内容说明，它们的 END 或脚 AI 会重置隐藏的运动机，因此一旦它再次激活，其到源单元的处理路径和单元就会驱动回来，除非源无法访问； Launchpad 上的 Ares 错误报告 896231 描述了时间转移坦克的回归。维拉保留了这个。

**间谍飞机。** `Type=SpyPlane` 前往Ares处理程序：带电发射将 `SpyPlane.Count` (1) 飞机发送至单元 `SpyPlane.Mission` (SpyplaneApproach) 中的 `SpyPlane.Type` (`SPYP`) 飞机，不引发雷达事件并播放 `EVA_SpyPlaneReady` 作为其就绪线。

**单位交付。** `Deliver.BaseNormal=no` 建筑物没有为计算机的规划预留基础空间，并且放置它也不会扩展基础。

### 仍未包含在内 <a id="still-not-included"></a>

- EMPulse 和`Type=DropPod`（第 4 部分添加了 EMPulse 和 DropPod 读取器）。
- 在建筑时间转移期间，它的灯保持亮起，隐身发生器保持隐身状态，并且`AboutToChronoshift`没有读取器（Ares自己的CanWarpTarget未移植）。
- 未知的 `SpyPlane.Type` 不发送任何内容（本身读取超出范围），并且地图外目标单元不会被共享虚拟单元替换。

## 第三部分：闪电风暴 <a id="part-3-lightning-storm"></a>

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

`Type=LightningStorm` 转到 Ares 处理程序：其初始化设置 `Lightning.ScatterCount` 1、`.DebrisMin`/`.DebrisMax` 2/4、`.RadarOutageAffects` 敌人、EVA 线（`EVA_LightningStormReady`、`EVA_LightningStormCreated`、`EVA_WeatherDeviceReady`）和消息（`TXT_LIGHTNING_STORM_APPROACHING` 用于启动，`TXT_LIGHTNING_STORM`对于激活，`Msg:LightningStormActive` 对于中止）。肆虐或倒计时的风暴拒绝发射，为其所有者打印`Message.Abort`。发射使超级风暴成为当前风暴，并在`SW.Deferment`（否则`LightningDeferment=`）之后以`Lightning.Duration`（否则`LightningStormDuration=`）开始；普通发射会说`EVA.Activated`，但不会打印任何消息，也不会引发雷达事件。

当该风暴当前时，库存风暴的 Start、Process、CreateCloudBolt 和 GroundStrike 遵循类型的键，并且每次抽奖都是 `RandomRanged`：

- 倒计时在`Lightning.PrintText`（否则`LightningPrintText=`）下每225帧打印`Message.Launch`，没有EVA线。
- 启动时会屏蔽每个 House `Lightning.RadarOutageAffects` 名称的雷达，对于 `Lightning.RadarOutage` (else `LightningStormDuration=`) 帧，打印 `Message.Activate`，播放 `SW.ActivationSound` (else `StormSound=`)，并在 `SW.CreateRadarEvent` 下引发雷达事件。它的`Light.*` 使暴风雨的光芒着色。
- 每 `Lightning.HitDelay` 帧都会有一朵云聚集在单元格上，每 `Lightning.ScatterDelay` 帧就会有一朵分散的云，在 `SW.Range` 内部最多会尝试 `Lightning.ScatterCount`（否则是一个 `LightningCellSpread=` 的正方形；高于 0 的高度也会限制距离）。尝试在一个建筑物为 `LightningRod=` 类型的牢房或同一牢房中紧邻的牢房进行尝试时，会击中该杆，除非 `Lightning.IgnoreLightningRod`；在云的 `Lightning.Separation` 单元内的尝试失败。
- 云位于像元上方 `Lightning.Clouds` 和 `Lightning.CloudHeight` 处（负高度取第一个螺栓的一半图像高度）。攻击会带走`Lightning.Bolts`、`Lightning.Sounds`、`SW.Damage`（乘以击中杆的`LightningRod.Modifier`）和`SW.Warhead`，用`Lightning.BoltExplosion`爆炸（对于该弹头，在风暴当前时从任何武器），并投掷`Lightning.DebrisMin`..`DebrisMax`碎片`Lightning.Debris`。未设置的列表回退到 `[General]` 列表。

在《Ares》游戏中，每次风暴都会有一个触发器，从一半的帧中按列表顺序击打云朵；触发风暴否则会保持股票规则。持续时间低于 -1 的核闪光永远不会结束。

### 第 3 部分之后仍未包含在内 <a id="still-not-included-after-part-3"></a>

- 建筑 chronoshift 的灯光和斗篷发生器 `AboutToChronoshift` 和 Ares 的 CanWarpTarget（参见第 2 部分的列表）； EMPulse 和 DropPod 是第 4 部分。
- 在风暴、核武器闪光或统治者处于活动状态时构建的调色板采用库存颜色，而不是类型的`Light.*`（钩子`0x555E50`）。

## 第 4 部分：EMPulse 和 DropPod 读取器 <a id="part-4-empulse-and-the-droppod-readers"></a>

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

**库存电磁脉冲炮。** gamemd 仍然拥有泰伯利亚之阳的电磁脉冲炮作为导弹任务的另一支武器。对于射击类型，建筑物首先向房屋的 NukeTarget 发射武器 0 并排队守卫。然后`EMPulseCannon=`建筑物将其身体转向房屋的EMP目标，并将其枪管转向炮弹的弹道俯仰，在其射击坐标处显示`PULSBALL`，等待32帧，并从其炮塔枢轴发射武器0的炮弹。炮弹以重力给出的距离的发射速度的四分之三开始；以该速度的 1.25 倍重试电弧，否则节距为 0xFA00。然后炮塔=类型的反冲臂和一个主抽选`Report=`声音。最后，桶水平，建筑物回到警卫队。零售数据永远不会到达那里：只有多导弹发射队列导弹，在筒仓上，并且没有零售类型集`EMPulseCannon=`。

**类型 = EMPulse。** 处理程序以 `SW.MaxCount` 1、`SW.RangeMinimum` 0 和 `SW.RangeMaximum` -1、攻击光标和无 AI 模式开始。发射场是 `EMPulse.Cannons` 中列出的类型的建筑物，无论它提供什么，它都是有活力和有动力的。如果没有这份清单，它就是一座提供`EMPulseCannon=` 的建筑。每个站点的范围是类型的范围，负的最大值或最小值取自武器 0 的 `Range=` 或 `MinimumRange=` 的整个单元格。在`EMPulse.TargetSelf`下不需要目标（不需要操作），并且范围内不需要有任何站点。这次发射设定了众议院的电磁脉冲目标，并在众议院的建筑物中行走。范围内直至`SW.MaxCount`站点（负数：全部），或`EMPulse.Linked`下的任何站点，每个站点都会记住超级和细胞并通过导弹任务进行射击。在`EMPulse.TargetSelf`下，每个武器都在自己的坐标处引爆武器0的子弹。一座非 `EMPulseCannon=` 的登记建筑只会向牢房发射武器 0，然后返回警卫。一门大炮显示超级的`EMPulse.PulseBall`（不允许）并等待它的`EMPulse.PulseDelay`。常见的启动、金钱和触发事件 75/77 与其他新类型一样工作。

**Type=DropPod** 这里有它的读者；第 5 部分添加了发布。每次读取`DropPod.Minimum`、`.Maximum`、`.Veterancy` (2.0) 和`.Types`，`[General] DropPodTrailer=`、`DropPodTypes=`、`DropPodMinimum=` 和`DropPodMaximum=` 也是如此。每个类型引用都是一个 Find；跳过未知名称。处理程序设置其 EVA 线和 DropPod AI 模式。

### 第 4 部分之后仍未包含在内 <a id="still-not-included-after-part-4"></a>

- `Type=DropPod` 的发布：参见第 5 部分。
- 一门武器为 0 为 `IsLaser=` 的电磁脉冲炮通过 vt+0x2C8 的激光臂 (`0x0043E968`) 瞄准其炮管； VERA 使用 EMP 臂。当没有电弧到达单元时，库存桶会接受一个未初始化的字；维拉的枪管算作瞄准。
- 没有武器0的大炮使股票游戏崩溃（`0x0043E95A`）；维拉把车停了下来。不存在的库存`PULSBALL` 被读取越界；维拉什么也没表现出来。没有`Report=`的库存武器除以零； VERA 不播放任何内容（就像 Ares 的钩子 44D4CA 一样）。
- 被占用的大炮的炮塔枢轴占据未被占用的武器：不会读取占用者的端口。
- 建筑施工人员的桶组（`0x0043BA5E`、`0x0043BACB`）未移植；桶从 Unlimbo 离开的地方开始。
- TargetSelf 爆炸会在步行过程中移除房屋的一栋建筑，并跳过本机中的下一座建筑（矢量移动）；维拉没有跳过它。
- 调色板`Light.*`（挂钩`0x555E50`）仍然没有应用（参见第3部分）。

## 第 5 部分：DropPod 启动 <a id="part-5-the-droppod-launch"></a>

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

`Type=DropPod` 现在分派到 SW_DropPod::Activate (`10070E40`, `sim::superweapon::drop_pod`)。它拒绝没有类型（`DropPod.Types`，否则`DropPodTypes=`），否则总是激活。一个场景抽签选择`DropPod.Minimum`/`.Maximum`之间的计数（否则`[General]`对）；每个单元的三次尝试中的每一次都会绘制一个类型（BuildingType 结束掉落），为至少具有 `DropPod.Veterancy`（以 `VeteranCap=` 为上限）的发射器创建它，获取当前单元 (`Find_Nearby_Passable_Cell @ 0x0056DC20`) 附近的 Wheel 单元，并在单元打开时使用 TechnoExt::CreateWithDroppod (`10044030`) 将其降落在那里。然后进行第二次抽签，选择从该单元格的八个邻居开始行走的位置；该单元可能进入的第一个单元成为当前单元。仍处于不确定状态的单位将被删除。

CreateWithDroppod 提供了 Foot gamemd 的 DropPod 运动，搭载在它自己的之上（VERA 将 pod 保持为 Foot 的 `DropPodFlight`；当它设置时，FootClass::AI 的 Process 是 pod 的），将单元发布为 NavCom，排队 Guard 并面向北方。 pod 的 Move_To (`0x004B6040`) 将脚 `DropPodHeight=` (1500) 置于地面之上，沿着 `DropPodAngle=`（pi/2，读取夹入 [pi/8, 3pi/8]）向 +X 运行，或者当该点离开运动场时向 -X 运行，并显示 `AtmosphereEntry=`。其进程 (`0x004B5B70`) 将脚 `max(height / 10 + 2, DropPodSpeed=)` (40) 沿角度移动一帧；每第三帧，`DropPodWeapon=` 都会扫射单元附近的一个点，造成两倍的伤害，除非有盟友站在那里。在地面上，脚再次在其位置与`DropPodPuff=`和`DropPod=`项目0（远端入口的项目1）离开边缘，闲置，开始其任务并分散；被拒绝的 Unlimbo 吹了 100 `C4Warhead=` 并使其陷入困境。普通RulesClass密钥仅保留在Ares游戏中：没有普通路径安装DropPod运动机。

计算机之家通过 Ares AI 的 DropPod 模式（PickTarget `10038640`，情况 0x13）发射它：一个场景 `RandomRanged(1, 4)` 选择一个区域（北、东、南、西），`HouseClass::PickRandomCellInZone @ 0x00501AC0` 中的一个随机单元（`RandomRanged(radius, 2 * radius)` 轻子离开底座，半径夹在 0x300..0x800 中，沿着面对区域 0x2000 范围内的原始平局，夹入游戏场），并且附近的脚单元（`Find_Nearby_Passable_Cell`，1x1，允许桥）是目标，除非它是空的或 CanFireAt 拒绝它。同一端口的区域 0 是基地返回搜索 (House500200) 使用的区域。

| gamemd 钩子 | Ares.dll |名称 |处置 |
|---|---|---|---|
| `0x4B5EB0` | `1005C8B0` | DropPodLocomotionClass_ILocomotion_Process_Smoke | DropPodLocomotionClass_ILocomotion_Process_Smoke |移植：`DropPodTrailer=`（未设置：SMOKEY）每 6 帧，无论是否有武器。 |
| `0x4B5F9E` | `1005C890` | DropPodLocomotionClass_ILocomotion_Process_Report | DropPodLocomotionClass_ILocomotion_Process_Report |移植：没有`Report=`的武器没有报告声音；主要抽签仍然存在。 |
| `0x4B619F` | `1005C870` | DropPodLocomotionClass_ILocomotion_MoveTo_AtmosphereEntry | DropPodLocomotionClass_ILocomotion_MoveTo_AtmosphereEntry移植：未设置时没有 AtmosphereEntry 动画。 |

### 第 5 部分之后仍未包含在内 <a id="still-not-included-after-part-5"></a>

- 负的 DropPod 计数本机会循环约 2^32 次尝试；维拉什么也没做。
- CreateWithDroppod 的 SetDestination 仅运行 Foot tail（NavCom 和 pod 的 Move_To），而不运行类 setter 的序言； `Teleporter=` 单元的设定臂未被占用。它的 See(0, 0) 重复了 Unlimbo 的揭示。
- 当吊舱飞行时，Is_Moving、层和任务的 Move_To 到达脚自己的运动机，该运动机本身保持悬浮状态并且未被询问；发现空中目标的守卫可以留下驾驶目的地。
- 超过 `DropPod=` 末尾的着陆（没有项目 0，或者远端条目没有项目 1）本身读取超出范围； VERA 显示没有 pod。

