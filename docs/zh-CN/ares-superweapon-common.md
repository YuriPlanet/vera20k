---
layout: default
title: "可选的 Ares 超级武器通用键、电池、保护与声呐脉冲"
lang: zh-CN
---

# 可选的 Ares 超级武器通用键、电池、保护与声呐脉冲

随游戏提供 `ares.mix` 时，每个构建都会读取并启用这些键（[Ares](ares.md)）；其他对局保留原版超级武器。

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

这些移植遵循 Rust 代码旁引用的已安装 Ares 3.0 实现（`SWTypeExt` 读取器 `0x10033370` 及其钩子）；不加载任何 Ares DLL。

## 通用 SWTypeExt 键

- `SW.ChargeToDrainRatio` 在该类型的充能—耗电 ClickFire（`0x10035130`）与图标 AnimStage（`0x10035420`）中取代 `[General] ChargeToDrainRatio=`。Ares 对局还会把阶段钳制在 54（`0x100354C0`），并让电脑阵营像人类一样切换耗电。
- `Money.DrainAmount` / `Money.DrainDelay` 在耗电进行期间按计时器每 `DrainDelay` 帧结算一次；付不起的金额会终止耗电（`0x100358A0`）。人类阵营会在每个客户端上听到 `EVA.InsufficientFunds` 并看到 `Message.InsufficientFunds`。
- `SW.Unstoppable` 会拒绝在正在耗电的类型上点击侧边栏（`0x10034DA0`）。对设置了 `Money.Amount` 的 `Type=Battery`，它也拒绝脚本、触发器或模块提前关闭效果。
- `SW.AlwaysGranted` 让可用的类型无需提供建筑即可授予（`0x10038F10`）；可用性门槛仍然生效。低电力下的授予只保留 `IsPowered=yes` 的类型。
- 阵营的 Super 遍历由 Ares 接管（钩子 `0x50AF10`、`0x10039450`）：提供建筑只有在在线、未处于 EMP 且有操作员时才为其 Super 供电，并且只有在未超时空传送、未在建造或出售时才为它们充能（`0x10038F10`）。`IsPowered=yes` 的类型在没有供电建筑或低电力时被挂起，其他类型在没有充能建筑时被挂起——原版遍历从不会挂起它们。
- `SW.CreateRadarEvent` 为新类型的发射加上 13 号雷达事件（`0x10032ED0`）。
- `SW.Group` 选定 Ares 脚本动作 55 要发射的类型（`0x10039EF0`）：第一个 `SW.AITargeting=IronCurtain` 且组号等于参数的类型。
- `EVA.Impatient` 在点击无法发射的图标时播放；`EVA.SelectTarget` 取代原版的目标提示行。
- `Message.Detected`、`.Ready`、`.Launch`、`.Activate` 分别在侦测、就绪、发射与 UnitDelivery 到达的钩子处打印，遵循 Ares 的颜色规则。
- `Text.Preparing`、`.Hold`、`.Ready`、`.Charging`、`.Active` 替换所有类型的图标状态标签（`0x100356A0`）；标签为空则不显示。
- `SidebarPalette` 指定该类型 SHP 图标绘制所用的调色板；加载失败的文件仍用 CAMEO.PAL（钩子 `6A9948`/`6A9A2A`）。`~~~` 地形替换不适用。

## 电池、保护与声呐脉冲

`Type=Battery` 是没有目标的充能—耗电电源（强制 `Action=None` 与 `UseChargeDrain`）。耗电期间，其阵营把 `Battery.Power` 计为辅助电力，其 `Battery.KeepOnline` 建筑类型无电也能工作，其 `Battery.Overpower` 类型处于超载；任何激活中的电池都能让雷达建筑在低电力下继续工作。点击关闭、耗电耗尽、被挂起或丢失，都会使其失效。

`Type=Protect` 是一个铁幕，拥有自己的持续时间、`SW.Range` 矩形或半径（默认 3x3）、`SW.AffectsHouse`/`SW.AffectsTarget` 过滤、该类型的 `StartSound=`、`SpecialSound=` 淡出（`Protect.PlayFadeSoundTime`），以及可选的 `Protect.PowerOutage` 使所有者断电。

`Type=SonarPulse` 用剩余时间与 `SonarPulse.Delay`（默认 60）中较长者重启受影响科技对象的声呐计时器，并让其中隐形的对象开始解除隐形；计时器运行期间它们无法隐形。它覆盖 `SW.Range` 区域（默认半径 10），范围为负值时则作用于每个科技对象，后者也不需要目标。默认只影响水面上的敌人。

## 未包含

`Type=DropPod`（需要 DropPod 移动器）、`NoCursor`/`Cursor`（Ares 的 `[MouseCursors]` 光标类型）、`Light.*`、`Message.Abort`，以及原版类型重定向（经 Protect 转发的 `IronCurtain`/`ForceShield` 与其他原版处理程序），都不在本次移植范围内；AI 的 Stealth 与 IronCurtain 目标选择器同样不在（电脑阵营不会自行发射 SonarPulse 或 Protect）。激活与停用时引发的触发事件见 [ares-triggers.md](ares-triggers.md)。
