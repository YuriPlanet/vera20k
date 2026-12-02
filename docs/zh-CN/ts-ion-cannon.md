---
layout: default
title: "泰伯利亚之日的离子炮"
lang: zh-CN
---

# 泰伯利亚之日的离子炮

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

泰伯利亚之日的 GDI 离子炮从轨道向某一格打下一道光束。尤里的复仇保留了那次爆炸——“离子炮打击”触发动作至今仍在用——却去掉了这件超级武器，因此 gamemd 把 `Type=IonCannon` 当成未知名称。VERA 把它补了回来，读取方式与 Firestorm 2.0 相同。原版 RULESMD.INI 里仍留着泰伯利亚之日的 `[IonCannonSpecial]` 与 `Type=IonCannon`，但没把它列进 `[SuperWeaponTypes]`，也没有任何原版地图这样做，所以原版玩法与从前一致。

```ini
; mod 的 RULESMD.INI，或地图
[SuperWeaponTypes]
; ……原版的第 1 到 12 项，然后：
13=IonCannonSpecial

[IonCannonSpecial] ; 原版 RULESMD.INI 已有这些键；地图需自行重复
Type=IonCannon
Action=IonCannon   ; 由玩家瞄准某一格
RechargeTime=8.5   ; 分钟
IsPowered=true

[MYUPLINK]         ; 授予它的建筑
SuperWeapon=IonCannonSpecial

; 爆炸读取的是尤里的复仇本来就有的键：
[General]
IonBlast=RING1     ; 环（水面上 SplashList= 的最后一个动画）
IonBeam=IONBEAM
[CombatDamage]
IonCannonDamage=751
IonCannonWarhead=IonCannonWH
```

- 某类型的键只从列出它的那个文件、以及该文件之后读取的文件里取，顺序是 RULESMD、模式 INI、地图。在 RULESMD.INI 里列出 `IonCannonSpecial` 的 mod 会拿到原版的键；在地图里列出的，则必须自己给出 `Type=IonCannon`、`Action=IonCannon` 等全部内容——缺了这些，该类型就没有 `Type=`，它的建造图标点了也没有反应。
- 玩家点建造图标，再点某一格。爆炸落在该格中心，高度取该层的高度；斜坡不会把它抬高。它与触发动作的爆炸完全相同：环与光束、`IonCannonDamage=` 配 `IonCannonWarhead=`（先作用在桥面上，再作用到地面）、闪光，以及让附近单位摇晃 79 帧的涟漪。
- 请使用 `Action=IonCannon`。没有 Ares 时，一次点击会发射第一个 `Action=` 与之匹配的超级武器，所以若某个动作已被别的超级武器占用（例如 `Nuke`），实际发射的会是那一个；Ares 对局里则发射已就绪的那个类型。若没有瞄准动作，图标会立刻朝 0,0 格发射。
- 发射时不播任何声音，也没有 EVA 播报，与 Firestorm 相同。
- 电脑玩家也会用它，目标是敌方对象。爆炸能杀掉的对象（强度不超过 `IonCannonDamage=`）按其类别在 `[General] AIIonCannon*Value=` 中取值，与核弹相同；其他对象记 1，建筑记 3。隐形的对象取随机值。与核弹的取舍不同，它还会瞄准地图可见边缘之外的对象，忽略触发器设定的目标格，把能造舰船的战争工厂计入，不计算科技中心的价值，并且只有当 MCV 展开成 `[AI] BuildConst=` 的第一项时才计入。
- Ares 没有这个名称的类型。在 Ares 对局里它照常发射，Ares 的瞄准键（`SW.AITargeting=` 之类）对它不适用。

Firestorm 2.0 的证据：名称表 `0x0070FED4`（IonCannon 是索引 3）与 `SuperWeaponTypeClass::Read_INI` 中 `Type=` 的读取 `0x0060D215`；`Action=` 的读取在 `0x0060D1F6`，经 ReadAction `0x0044AB90`（动作表 `0x006CCC70`，IonCannon 是动作 37）；`SuperClass::Discharge` `0x0060B730` 与 `SuperClass::Place` `0x0060BDC0` 的第 3 号分支（`0x0060BE21..0x0060BEC6`），由它构造 IonBlast（`0x004EDB90`）；阵营 AI 的超级武器循环 `0x004C9E20` 第 3 号分支及其目标挑选器 `0x004C9F30`。代码：`sim::superweapon::ion_cannon`、`ai_fire::ion_cannon_target`，以及爆炸的所有者 `sim::world::ion_blast`。

残留：它用攻击光标瞄准，因为尤里的复仇没有离子炮专用光标。与原版十二项之后的任何超级武器一样，它无法在雷达上瞄准。Firestorm 的超级武器语音键（`RechargeVoice=` 等）指向泰伯利亚之日的语音，本作不读取，所以没有任何语音提示它就绪。爆炸走的是 gamemd 的实现；Firestorm 自己的爆炸未作比对。电脑走的是 gamemd 的发射流程而非 Firestorm 的直接放电，所以当该类型设置了 `AIDefendAgainst=` 时，电脑玩家也会被提醒。Firestorm 在发射后刷新侧边栏的行为未移植。
