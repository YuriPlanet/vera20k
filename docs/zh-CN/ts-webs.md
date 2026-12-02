---
layout: default
title: "泰伯利亚之日的网"
lang: zh-CN
---

# 泰伯利亚之日的网

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

Firestorm 的半机械收割者（Cyborg Reaper）发射网状胶囊，把步兵钉在原地。尤里的复仇删掉了这些网相关的键，VERA 按 Firestorm 2.0 的做法读取它们。除非规则文件或地图在弹头上设置 `Webby=yes`，否则它们始终关闭。原版尤里的复仇没有任何 INI 会这样设置，所以原版玩法与从前一致。

```ini
; RULESMD.INI（或地图）
[WebMass]
Webby=yes                ; 命中时网住步兵，而不造成伤害
WebDuration=600          ; 网住一人的帧数（默认 300）
WebDurationVariation=25  ; 每人再随机上下浮动这么多帧（默认 25）
WebRadius=2              ; 命中点周围被网住的格数（默认 2）
Particle=WebSys          ; 在这些格子里绘制的网

[CYBORG]
IsWebImmune=yes          ; 网不作用于这种步兵

[AudioVisual]
WebbedInfantry=WEBGUY    ; 被网者按哪个动画的图像来绘制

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
Struggle=0,6,0           ; 被网者播放的帧，取自 WebbedInfantry 的图像
```

- Webby 弹头不造成范围伤害。命中点 `WebRadius` 以内的每一格（一个圆，`dx*dx + dy*dy <= WebRadius*WebRadius`）都会放上该弹头的 `Particle=` 系统；随后，在访问下一格之前，站在那里的每个对象各挨一次零伤害命中。与命中点高度相差超过三层的格子，用它的桥面高度而不是地面高度。
- 不是 `IsWebImmune` 的步兵会被网住 `WebDuration`，再随机加上 `-WebDurationVariation..WebDurationVariation`。新网只有在不短于剩余时间时才会替换现有的网。他不受任何伤害。车辆、建筑以及免疫网的步兵不受影响。
- 被网者从随机帧开始播放 `Struggle`。他不能移动、开火、部署或重新隐形，玩家也无法给他下命令。若他当时在走，就停在原地。网的时间耗尽后，他趴下进入 `Prone`，然后继续。
- 设置了 `WebbedInfantry` 时，`Struggle` 用该动画的图像绘制；没设置则用他自己的图像。类型没有 `Struggle=` 就无法挣扎：他仍被网住，保持当时的动作。
- 同时拥有 Webby 武器和另一件武器的单位，只对能被网住的步兵使用网枪，其他目标一律用另一件武器：已被网住或免疫网的步兵、车辆、建筑、桥格。只有一件网枪的单位对什么都用网枪（见残留）。电脑的索敌扫描不会选中一个已被网住、且剩余网时长超过其网枪持续时间四分之一的步兵。
- 若车辆选中的是网枪，而目标步兵剩余网时长超过该枪持续时间的四分之一，它会放弃该目标并回到 Guard，而不是开火。只有一件网枪的车辆会这样处理。有两件武器的车辆不会对已被网住的步兵选网枪，于是继续用另一件武器打他（见残留）。
- `BehavesLike=Web` 的粒子停在原地播放动画，直到 `EndStateAI`。带 Webby `Warhead=` 的网粒子每帧都会把所在格的步兵重新网住。其他弹头在那里不起作用：它造成的命中是零伤害，而 Firestorm 会忽略零伤害。原版 Firestorm 的 `[Web]` 中 `Warhead=none`。

Firestorm 2.0 的证据：弹头键在 `WarheadTypeClass::Read_INI` `0x0066EE30`（默认值来自构造函数 `0x0066EB10`），`IsWebImmune` 在 `InfantryTypeClass::Read_INI` `0x004DA8E0`，`WebbedInfantry` 在规则 AudioVisual 读取器（`0x005C8498`）；`BulletClass::Detonate` `0x004465B0` 的 Webby 分支；`InfantryClass::Take_Damage` `0x004D2380` 的网分支；`InfantryClass::Doing_AI` `0x004D8A20` 与 `Get_Image_Data` `0x004D9030`；`Is_Immobilized`（`0x004D5B10`）及其各调用点；`TechnoClass::What_Weapon_Should_I_Use` `0x00629F20`、`Evaluate_Object` `0x0062D516` 与 `UnitClass::Firing_AI` `0x0064E7A3`；粒子 AI `0x005A7170`（系统）与 `0x005A4310`（粒子），以及 BehavesLike 名称表 `0x00707B20` 与 `0x00707D0C`。代码：`sim::combat::world_receiver::web_burst`、`Simulation::infantry_take_web`、`sim::particles::web` 与 `rules::warhead_type::WarheadWeb`。

残留：

- 地图之外，Firestorm 仍会访问大 `WebRadius` 能触到的格子，并在其虚拟格上放一个网系统。VERA 跳过这些格子。
- 被网者的 `Struggle` 从随机帧开始。Firestorm 用的是场景之外的另一个生成器（`0x0074BE20`，在 `0x004D6643`）。VERA 对这次动作调用只有一处移植，用的是场景的生成器，与尤里的复仇一致。只有带网的玩法才会绘制它。
- 网系统不属于任何阵营，与 Firestorm 相同。`Particle=` 为空则不生成任何东西。树木不会被命中，因为零伤害对它们不起作用。
- Firestorm 在载入游戏时会重置步兵的网。VERA 保留它。
- Firestorm 会对被网者触发 53 号事件（Paralyzed）。尤里的复仇把这个编号用于别的事件，所以 VERA 不触发。
- Firestorm 的选武器流程会先丢弃当时完全不能开火的武器，例如正在装弹的那件。VERA 保留尤里的复仇的检查，并把网规则排在其后。Firestorm 两件武器共用一个装弹计时器（`+0x128`，在 `Can_Fire` 中读取，`0x0062FA12`），所以每次射击后两件都算在装弹，选择便回落到主武器。于是主武器为网枪的单位会对着被网者举起网枪，放下他并回到 Guard。在 VERA 里，它会改用另一件武器打他。网枪在副武器位时，两款游戏都不会放下他。
- 电脑的网过滤排在尤里的复仇自己的目标检查之后、计分之前，而不是 Firestorm `Evaluate_Object` 里的位置。两者都只是否掉一个目标，所以顺序不影响结果。
- Firestorm 的选武器不检查两件武器是否都存在。只有一件网枪的单位，对无法网住的目标会选中那个空槽位并压住火力（`UnitClass::Firing_AI` `0x0064E7CD`）。尤里的复仇在槽位为空时优先返回主武器（`0x006F3391`），VERA 保留了这一点，于是这种单位对什么都开网枪：对车辆开，对只剩四分之一网时长的被网者也开，在对方趴下之前又把他网住。原版 Firestorm 的收割者有两件武器。
- 已部署的步兵（例如沙袋后的 GI）会像其他人一样挣扎，之后趴下进入 `Prone`，且不再是部署状态。Firestorm 没有部署步兵，尤里的复仇没有网，所以这是 VERA 的选择。
