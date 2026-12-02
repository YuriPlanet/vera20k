---
layout: default
title: "可选的Ares隐形、电源、雷达干扰器和传感器阵列"
lang: zh-CN
---

# 可选的Ares隐形、电源、雷达干扰器和传感器阵列

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当游戏玩 Ares ([Ares](ares.md)) 时，每个版本都会按下下面的键。其他游戏会忽略它们并保留原版隐身、机器人坦克、雷达和传感器阵列行为。

```ini
[SUBX]                     ; TechnoType
Cloakable.Stages=3         ; 进度阶段，否则 [General]CloakingStages
Cloakable.Powered=yes      ; 建筑：仅在线时自我隐形
Cloakable.Deployed=yes     ; 步兵：仅部署时自我隐形
CloakSound=SubDive         ; 否则 [AudioVisual]CloakSound；none 静默
DecloakSound=SubSurface    ; 否则 [AudioVisual]DecloakSound，再否则 CloakSound
PoweredBy=GAPOWR,NAPOWR    ; 仅当其中之一在线时工作
RadarJamRadius=8           ; 格；干扰敌方雷达/间谍卫星建筑
SensorArray.Warn=no        ; 此类型被感知时不发雷达事件

[General]
CloakHeight=120            ; 发生器隐形上限，否则 HoverHeight
[AudioVisual]
DeactivateDimPowered=0.5   ; 停用时单位的体素变暗
DeactivateDimEMP=0.8       ; ... while under EMP
DeactivateDimOperator=0.65 ; ……缺少 Operator 时
```

## VERA20K 拥有它的地方

- `rules/ares_cloak_power.rs`：TypeExt 和 RulesExt 读取器（`1003DFB0`、`1002AB60`、`1002A800`），每次由注册表保留；这些声音与其他固定目录声音绑定。 ValidateThings `100677B0` 清除 PoweredBy 类型上的 `PoweredUnit=` 和 `PowersUnit=` 命名类型。
- `sim/world/techno_ai_cloak.rs`：在一个隐身生产者中使用 CloakDisallowed `10043A40` 和 CloakAllowed `10043990`（钩子 `6FB757`、`6FBDC0`、`6FBC90`）；钩子`7036EB`、`703A79`、`70380A`和`70375B`的阶段与音效经过`ObjectType::cloaking_stages`和`emit_configured_cloak_sound`。隐形寄生虫宿主保留其寄生虫（`10048280`，`100482D0`）。
- `sim/powered_by.rs`：PoweredUnitClass `1006A6F0` 与 EnableEMPEffect2 `10062980` 和 DisableEMPEffect2 `10062650`； IsPowered `100454F0` 是Activate、操作员更新和Unit Spark 块的共同否决权。
- `sim/powered_unit.rs`：激活`1004CCB0`并停用`1004CDC0`跳过IKnowWhatImDoing下的类型声音，并在过渡时刷新建筑物的工厂队列（`10013250`）。
- `sim/radar_jammer.rs`：JammerClass `10068500` 及其 Unjam/UnjamAll；雷达和 SpySat 扫描会跳过受干扰或 EMP 处理的提供商（`10024550`、`10024620`）。
- `sim/sensor_lifecycle.rs`：传感器阵列激活计数器（`10016D60`、`10016DB0`、`10016E30`）及其捕获/破坏移动。
- `app/presentation/lighting.rs`：单位体素暗淡（`1004CEA0`）； `render/radar/tracker.rs`：`SensorArray.Warn` (`10016E60`)； `app/presentation/ui_overlays.rs`：地表以下感应物体的健康条（`10048350`）。

## 未涵盖

- `EVA_CloakedUnitDetected`/`EVA_SubterraneanUnitDetected` 线和 `[AudioVisual]StealthSpeakDelay`/`SubterraneanSpeakDelay` 线：雷达跟踪器没有 EVA 通道。读取按键；没有台词播放。
- 声纳脉冲的 TechnoExt SonarTimer 术语 CloakDisallowed。
- 停用的光标和单击操作（`10044AD0`、What_Action 钩子和 Building ClickedAction `10016F60` 的停用分支）位于 [ares-techno-hooks.md](ares-techno-hooks.md) 中。
- 捕获时保留棱镜转发的干扰器。 （PoweredBy 的团队解放、静默重选以及 EnableEMPEffect2 `10062980`、DisableEMPEffect2 `10062650` 和 updateSpawnManager `10063070` 的生成/从属管理器更新位于 `sim/powered_by.rs` 中。）
