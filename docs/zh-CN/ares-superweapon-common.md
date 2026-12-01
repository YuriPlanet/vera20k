---
layout: default
title: "可选的Ares超级武器常用钥匙、电池、保护和声纳脉冲"
lang: zh-CN
---

# 可选的Ares超级武器常用钥匙、电池、保护和声纳脉冲

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

搭载 `ares.mix` 的游戏会在每个版本中读取并播放这些键 ([Ares](ares.md))；其他游戏保留原来的超级武器。

```ini
[SuperWeaponTypes]
0=PowerCell
1=TeamShield

[PowerCell]
Type=Battery
RechargeTime=2
Battery.Power=150
Battery.KeepOnline=GAPOWR
SW.ChargeToDrainRatio=0.5
Money.DrainAmount=-25
Money.DrainDelay=60
SW.Unstoppable=yes
SW.AlwaysGranted=yes

[TeamShield]
Type=Protect
RechargeTime=3
Protect.Duration=450
Protect.PowerOutage=300
SW.Range=5,5
SW.AffectsHouse=team
Message.Launch=MSG:ShieldUp
Text.Ready=TXT_RELEASE
```

这些端口遵循 Rust 旁边引用的已安装的 Ares 3.0 主体（`SWTypeExt` 阅读器 `0x10033370` 及其挂钩）；没有加载 Ares DLL。

## 常用 SWTypeExt 键

- `SW.ChargeToDrainRatio` 取代了充电漏极 ClickFire (`0x10035130`) 和图标 AnimStage (`0x10035420`) 中的类型 `[General] ChargeToDrainRatio=`。 Ares 游戏还将舞台限制在 54 (`0x100354C0`)，并让电脑阵营屋像人类一样切换排水管。
- `Money.DrainAmount` / `Money.DrainDelay` 在排水运行时进行交易，其计时器上剩余的每个 `DrainDelay` 帧；无法承受的金额结束了流失（`0x100358A0`）。人类 House 在每个客户上听到 `EVA.InsufficientFunds` 并看到 `Message.InsufficientFunds`。
- `SW.Unstoppable` 拒绝侧边栏点击排水类型 (`0x10034DA0`)。
- `SW.AlwaysGranted` 授予可用类型，无需提供者构建 (`0x10038F10`)；可用性门仍然适用。低权力下的拨款仅保留 `IsPowered=yes` 类型。
- 众议院超级遍历是Ares的（钩`0x50AF10`，`0x10039450`）：供应商仅在线为其超级提供动力，而不是在EMP和操作下，并且仅在未变形且未建造或出售时对其收费（`0x10038F10`）。 `IsPowered=yes` 类型在没有供电或低功率的情况下持有，任何其他类型在没有充电的情况下持有，原版遍历永远不会持有。
- `SW.CreateRadarEvent` 将 13 型雷达事件添加到新型发射中 (`0x10032ED0`)。
- `SW.Group` 选择 Ares 的脚本操作 55 触发的类型 (`0x10039EF0`)：其组等于参数的第一个 `SW.AITargeting=IronCurtain` 类型。
- `EVA.Impatient` 在无法发射的图标压机上播放； `EVA.SelectTarget` 取代了原版目标线。
- `Message.Detected`、`.Ready`、`.Launch`、`.Activate` 在检测、准备、发射和 UnitDelivery 到达挂钩处打印，按照 Ares 颜色规则。
- `Text.Preparing`、`.Hold`、`.Ready`、`.Charging`、`.Active` 替换每种类型的图标状态标签 (`0x100356A0`)；空标签不显示任何内容。
- `SidebarPalette` 命名类型的 SHP 图标绘制所用的调色板；未加载的文件保留 CAMEO.PAL（挂钩 `6A9948`/`6A9A2A`）。 `~~~` 剧院替换不适用。

## 电池、保护和 SonarPulse

`Type=Battery` 是没有目标的充能消耗电源（`Action=None` 和`UseChargeDrain` 是强制的）。在排水时，其房屋将`Battery.Power`视为辅助电源，其`Battery.KeepOnline`建筑类型在没有电源的情况下工作，其`Battery.Overpower`类型被压倒；任何有源电池都可以使雷达建筑物以低功耗运行。点击关闭、排水管耗尽、暂停或丢失都会使其失效。

`Type=Protect` 是一个铁幕，有自己的持续时间、`SW.Range` 矩形或半径（默认 3x3）、`SW.AffectsHouse`/`SW.AffectsTarget` 滤镜、类型的 `StartSound=`、`SpecialSound=` 淡入淡出 (`Protect.PlayFadeSoundTime`) 以及可选的 `Protect.PowerOutage` 其所有者的遮光。

`Type=SonarPulse` 以剩余时间和 `SonarPulse.Delay`（默认 60）中较长者重新启动受影响的 Technos 声纳计时器，并开始揭开所有被隐形的物体；当计时器运行时，他们无法隐身。它到达`SW.Range`区域（默认半径10），或每个具有负范围的Techno，也不需要目标。默认情况下，它仅影响水上的敌人。

## 不包括在内

`Type=DropPod`（需要 DropPod Locomotor）、`NoCursor`/`Cursor`（Ares `[MouseCursors]` 光标类型）、`Light.*`、`Message.Abort` 和原版类型重定向（`IronCurtain`/`ForceShield` 通过 Protect 和其他原版处理程序）保留在此端口之外，AI 的 Stealth 和 IronCurtain 目标也是如此选择器（电脑阵营不会自行启动 SonarPulse 或 Protect）。激活和停用时引发的触发事件位于[ares-triggers.md](ares-triggers.md) 中。
