---
layout: default
title: "泰伯利亚之日网"
lang: zh-CN
---

# 泰伯利亚之日网 <a id="tiberian-sun-webs"></a>

[English](../ts-webs.md) · **简体中文** · [Deutsch](../de/ts-webs.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


火风暴的机械人收割者发射网状胶囊，将步兵固定在原地。尤里的复仇掉落了网络密钥。 VERA 像 Firestorm 2.0 一样读取它们。它们会一直保持关闭状态，直到规则文件或地图在弹头上设置`Webby=yes`。零售版《尤里的复仇》INI 没有，所以库存游戏的玩法和以前一样。

```ini
; RULESMD.INI (or a map)
[WebMass]
Webby=yes                ; a hit webs infantry instead of hurting anything
WebDuration=600          ; frames a web holds a man (default 300)
WebDurationVariation=25  ; plus or minus this many frames, drawn per man (default 25)
WebRadius=2              ; cells around the impact that get webbed (default 2)
Particle=WebSys          ; the web drawn in each of those cells

[CYBORG]
IsWebImmune=yes          ; webs leave this infantry alone

[AudioVisual]
WebbedInfantry=WEBGUY    ; the animation whose shapes a webbed man is drawn from

[WebSys]
HoldsWhat=Web
BehavesLike=Web
Lifetime=30

[Web]
BehavesLike=Web
MaxEC=80
EndStateAI=10
StateAIAdvance=2
DeleteOnStateLimit=yes
```

```ini
; ARTMD.INI
[E1Sequence]
Struggle=0,6,0           ; the frames a webbed man plays, from WebbedInfantry's image
```

- 威比弹头不会造成区域伤害。撞击的`WebRadius`内的每个单元（一个圆圈，`dx*dx + dy*dy <= WebRadius*WebRadius`）都会获得弹头的`Particle=`系统。然后，在访问下一个单元格之前，站在那里的每个物体都会受到零伤害的打击。距离撞击高度超过三层的牢房使用其桥面而不是地面。
- 不是 `IsWebImmune` 的步兵被蹼为 `WebDuration` 加上随机的 `-WebDurationVariation..WebDurationVariation`。只有当不短于剩余时间时，新的网才会取代他当前的网。他没有受到任何伤害。车辆、建筑物和免疫网络的步兵都被留在一边。
- 一个有蹼的人从随机帧中播放`Struggle`。他不能移动、开火、部署或重新隐形，玩家也不能命令他。如果他正在走路，他就会停在原地。当网络耗尽时，他躺在`Prone` 中并继续。
- 当设定该键时，从`WebbedInfantry`的图像中汲取了挣扎。没有它，就会使用该人自己的形象。没有`Struggle=`的类型无法挣扎：无论他在做什么，他仍然被束缚。
- 拥有Webby武器和另一种武器的单位只能向它可以织网的步兵发射织网枪，而它的其他武器则向其他一切物体发射：有蹼的或免疫织网的人、车辆、建筑物、桥梁单元。一个单位，其唯一的武器网可以向一切物体发射（参见残差）。计算机的目标扫描不会选择一个已经被蹼超过其网枪持续时间四分之一的人。
- 一辆选择武器为其网枪的车辆，瞄准了一名在该枪持续时间超过四分之一的时间里仍然被网缠住的人，将他扔下并返回警卫队而不是开火。唯一武器是网枪的车辆可以做到这一点。拥有两种武器的人不会选择网枪来对抗蹼人，因此它会不断向他发射另一种武器（参见残差）。
- `BehavesLike=Web` 粒子停留在原处并活动直到`EndStateAI`。带有威比 `Warhead=` 的网粒子每帧都会再次将牢房中的人网住。任何其他弹头在那里都不起任何作用：它的命中造成零伤害，而火风暴会忽略这一点。 Retail Firestorm 的`[Web]` 有`Warhead=none`。

Firestorm 2.0证据：弹头键在`WarheadTypeClass::Read_INI``0x0066EE30`（默认来自构造函数`0x0066EB10`），`IsWebImmune`在`InfantryTypeClass::Read_INI` `0x004DA8E0`，规则视听阅读器中的`WebbedInfantry`（`0x005C8498`）； `BulletClass::Detonate` `0x004465B0` 的威比分支； `InfantryClass::Take_Damage` `0x004D2380` 的网络手臂； `InfantryClass::Doing_AI` `0x004D8A20` 和 `Get_Image_Data` `0x004D9030`； `Is_Immobilized` (`0x004D5B10`) 及其读者； `TechnoClass::What_Weapon_Should_I_Use` `0x00629F20`、`Evaluate_Object` `0x0062D516` 和 `UnitClass::Firing_AI` `0x0064E7A3`；粒子AI`0x005A7170`（系统）和`0x005A4310`（粒子）以及BehavesLike名称表`0x00707B20`和`0x00707D0C`。代码：`sim::combat::world_receiver::web_burst`、`Simulation::infantry_take_web`、`sim::particles::web` 和 `rules::warhead_type::WarheadWeb`。

残差：
- 在地图之外，Firestorm 仍然会访问大型 `WebRadius` 到达的单元格，并在其虚拟单元格上放置一个网络系统。 VERA 跳过这些单元格。
- 蹼人的斗争从随机的框架开始。 Firestorm 从场景之外的生成器中提取它（`0x0074BE20`，`0x004D6643`）。 VERA 的动作调用的单一端口使用场景，就像尤里的复仇那样。只有带有网的游戏才会绘制它。
- 网络系统不属于任何家庭，就像《Firestorm》一样。空的 `Particle=` 不会产生任何东西。树木不会被击中，因为零损坏对它们没有任何作用。
- 当游戏加载时，Firestorm 会重置男人的网。维拉保留了它。
- Firestorm 在蹼人身上引发触发事件 53（瘫痪）。 《尤里的复仇》将该数字用于另一场比赛，因此 VERA 不会提高该数字。
- 火焰风暴的武器选择首先会掉落当时根本无法开火的武器，例如正在装弹的武器。维拉保留了《尤里的复仇》的支票，并在他们之后制定了网络规则。 Firestorm 两种武器都有一个装弹计时器（`+0x128`，读入 `Can_Fire` `0x0062FA12`），因此每次射击后，两种武器都会读取为装弹，并且选择会回到主武器。因此，一个主要是网枪的单位会在重新装弹时将其瞄准一个网人，将其扔下并返回守卫。在 VERA 中，它用另一种武器向他开火。由于网络枪是次要的，所以两款游戏都不会放弃他。
- 计算机的网络过滤器在《尤里的复仇》自己的目标检查之后运行，就在得分之前，而不是在《Firestorm》的`Evaluate_Object` 中运行。他们每个人只会降低一个目标，因此顺序不会改变。
- 火风暴的武器选择并不询问这两种武器是否存在。一个单位，其唯一的武器网会选择其空插槽来放置任何它无法连接的东西，并保持火力（`UnitClass::Firing_AI` `0x0064E7CD`）。尤里的复仇的选择首先在插槽空时回答了第一个问题（`0x006F3391`），而维拉保留了这一点，所以这样的单位会向所有东西发射网枪：向车辆发射，并在一个有蹼的人身上留下四分之一的网后，在他躺下之前再次将他网住。零售火风暴的死神有两种武器。
- 一名部署的步兵，例如沙袋后面的大兵，会像其他人一样挣扎，然后躺在`Prone`中，不再部署。火焰风暴没有部署步兵，尤里的复仇没有网，所以这是VERA的选择。
