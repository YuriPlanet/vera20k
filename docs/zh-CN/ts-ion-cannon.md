---
layout: default
title: "泰伯利亚太阳离子炮"
lang: zh-CN
---

# 泰伯利亚太阳离子炮 <a id="tiberian-sun-ion-cannon"></a>

[English](../ts-ion-cannon.md) · **简体中文** · [Deutsch](../de/ts-ion-cannon.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


泰伯利亚之日的 GDI 离子炮从轨道向一个细胞发射一束光束。尤里的复仇保留了爆炸，其“离子炮打击”触发动作仍在使用，但放弃了超级武器，因此gamemd将`Type=IonCannon`读取为未知名称。 VERA 将其添加回来，阅读方式与 Firestorm 2.0 的阅读方式相同。零售RULESMD.INI仍然保留泰伯利亚之日的`[IonCannonSpecial]`和`Type=IonCannon`，但没有将其列在`[SuperWeaponTypes]`下，并且没有零售地图这样做，因此股票游戏像以前一样玩。

```ini
; A mod's RULESMD.INI, or a map
[SuperWeaponTypes]
; ...the retail entries 1 to 12, then:
13=IonCannonSpecial

[IonCannonSpecial] ; retail RULESMD.INI has these keys; a map repeats them
Type=IonCannon
Action=IonCannon   ; the player aims it at a cell
RechargeTime=8.5   ; minutes
IsPowered=true

[MYUPLINK]         ; the building that grants it
SuperWeapon=IonCannonSpecial

; The blast reads keys Yuri's Revenge already has:
[General]
IonBlast=RING1     ; the ring (the last SplashList= anim on water)
IonBeam=IONBEAM
[CombatDamage]
IonCannonDamage=751
IonCannonWarhead=IonCannonWH
```

- 类型的键只能从列出该类型的文件以及该类型之后读取的文件中读取，顺序为 RULESMD、模式 INI、映射。列出 `IonCannonSpecial` 的 mod 的 RULESMD.INI 获取零售密钥。列出它的地图必须给出`Type=IonCannon`、`Action=IonCannon` 以及其余部分；没有它们，该类型就没有`Type=`，并且它的客串什么也不做。
- 玩家点击客串，然后点击一个单元格。爆炸落在该牢房的中心，即其水平高度；斜坡不会升高它。它与触发动作具有相同的爆炸效果：环和光束、`IonCannonDamage=` 和 `IonCannonWarhead=`（首先在桥面上，然后是地面）、闪光以及使附近单位晃动 79 帧的涟漪。
- 使用`Action=IonCannon`。如果没有 Ares，单击会发射第一个与 `Action=` 匹配的超级武器，因此另一个超级武器使用的操作（例如 `Nuke`）会发射该超级武器；Ares游戏发射武装型。如果没有目标操作，浮雕会立即在单元格 0,0 处触发。
- 它在开火时不会播放任何声音，也不会播放 EVA 线，就像《Firestorm》中那样。
- 电脑玩家也会向敌方物体发射它。爆炸可以杀死的物体（其强度不高于`IonCannonDamage=`）值得其同类`[General] AIIonCannon*Value=`条目，至于核武器；对于建筑物来说，任何其他值都为 1 或 3。隐藏的对象会获得一个随机值。与核武器的选择不同，它还瞄准超过地图可见边缘的物体，忽略触发设置的目标单元，计算建造船舶的战争工厂，不提供技术中心值，并且仅在部署到第一个`[AI] BuildConst=`条目时才计算MCV。
- Ares没有这个名字的类型。在 Ares 游戏中，它以同样的方式开火，并且 Ares 的瞄准键（`SW.AITargeting=` 等）不适用于它。

Firestorm 2.0证据：名字表`0x0070FED4`（IonCannon是它的索引3）和`SuperWeaponTypeClass::Read_INI`的`Type=`读为`0x0060D215`；它的`Action=`通过ReadAction`0x0044AB90`读取`0x0060D1F6`（动作表`0x006CCC70`，IonCannon是动作37）； `SuperClass::Discharge` `0x0060B730` 和 `SuperClass::Place` `0x0060BDC0` 案例 3 (`0x0060BE21..0x0060BEC6`)，构建 IonBlast (`0x004EDB90`)； House AI 的超级循环 `0x004C9E20` 案例 3 及其目标选择器 `0x004C9F30`。代码：`sim::superweapon::ion_cannon`、`ai_fire::ion_cannon_target` 和爆炸的所有者`sim::world::ion_blast`。

残差：它以攻击光标为目标，因为尤里的复仇没有离子炮光标。与零售十二种以上的任何超级武器一样，它无法瞄准雷达。 Firestorm 的超级武器语音键（`RechargeVoice=` 等）命名为泰伯利亚之日语音，并且不会被读取，因此没有线路表明它已准备就绪。爆炸是gamemd的；火焰风暴自身的爆炸没有进行比较。电脑是通过gamemd的发射而不是Firestorm的直接放电来触发的，因此当类型设置`AIDefendAgainst=`时，电脑玩家也会收到警报。 Firestorm 发布后的侧边栏刷新未移植。
