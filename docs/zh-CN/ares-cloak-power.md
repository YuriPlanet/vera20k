---
layout: default
title: "可选的 Ares 隐形、电力来源、雷达干扰与传感器阵列"
lang: zh-CN
---

# 可选的 Ares 隐形、电力来源、雷达干扰与传感器阵列

当对局按 Ares 运行（[Ares](ares.md)）时，每个构建都会启用下列键；其他对局忽略它们，保留原版的隐形、机器人坦克、雷达与传感器阵列行为。

```ini
[SUBX]                     ; TechnoType
Cloakable.Stages=3         ; 进度阶段，缺省取 [General]CloakingStages
Cloakable.Powered=yes      ; 建筑：仅在线时自我隐形
Cloakable.Deployed=yes     ; 步兵：仅部署时自我隐形
CloakSound=SubDive         ; 否则 [AudioVisual]CloakSound；none 表示静音
DecloakSound=SubSurface    ; 否则 [AudioVisual]DecloakSound，再否则 CloakSound
PoweredBy=GAPOWR,NAPOWR    ; 仅当其中之一在线时才工作
RadarJamRadius=8           ; 格；干扰敌方雷达/间谍卫星建筑
SensorArray.Warn=no        ; 该类型被感知时不发雷达事件

[General]
CloakHeight=120            ; 发生器隐形的上限高度，缺省取 HoverHeight
[AudioVisual]
DeactivateDimPowered=0.5   ; 停用时单位的体素变暗系数
DeactivateDimEMP=0.8       ; ……处于 EMP 时
DeactivateDimOperator=0.65 ; ……缺少 Operator 时
```

## VERA20K 的归属

- `rules/ares_cloak_power.rs`：TypeExt 与 RulesExt 的读取（`1003DFB0`、`1002AB60`、`1002A800`），由注册表逐趟保留；这些音效连同其他固定目录音效一起绑定。`ValidateThings` `100677B0` 会清除带 `PoweredBy` 类型上的 `PoweredUnit=`，以及指名它的 `PowersUnit=`。
- `sim/world/techno_ai_cloak.rs`：同一个隐形产生者内的 `CloakDisallowed` `10043A40` 与 `CloakAllowed` `10043990`（钩子 `6FB757`、`6FBDC0`、`6FBC90`）；钩子 `7036EB`、`703A79`、`70380A`、`70375B` 的阶段与音效经由 `ObjectType::cloaking_stages` 与 `emit_configured_cloak_sound`。寄生单位隐身时宿主保留其寄生体（`10048280`、`100482D0`）。
- `sim/powered_by.rs`：`PoweredUnitClass` `1006A6F0`，连同 `EnableEMPEffect2` `10062980` 与 `DisableEMPEffect2` `10062650`；`IsPowered` `100454F0` 是 `Activate`、操作员更新与单位火花判定共同的否决点。
- `sim/powered_unit.rs`：`Activate` `1004CCB0` 与 `Deactivate` `1004CDC0` 在 `IKnowWhatImDoing` 下跳过类型音效，并在状态切换时刷新建筑的工厂队列（`10013250`）。
- `sim/radar_jammer.rs`：`JammerClass` `10068500` 及其 Unjam/UnjamAll；雷达与 SpySat 扫描会跳过被干扰或受 EMP 影响的提供者（`10024550`、`10024620`）。
- `sim/sensor_lifecycle.rs`：传感器阵列的激活计数（`10016D60`、`10016DB0`、`10016E30`）及其在占领/摧毁时的迁移。
- `app/presentation/lighting.rs`：单位体素变暗（`1004CEA0`）；`render/radar/tracker.rs`：`SensorArray.Warn`（`10016E60`）；`app/presentation/ui_overlays.rs`：被感知对象位于地表以下时的生命条（`10048350`）。

## 未涵盖

- `EVA_CloakedUnitDetected`/`EVA_SubterraneanUnitDetected` 台词与 `[AudioVisual]StealthSpeakDelay`/`SubterraneanSpeakDelay`：雷达跟踪器没有 EVA 通道。键会读取，但不播任何台词。
- 声呐脉冲为 `CloakDisallowed` 贡献的 TechnoExt `SonarTimer` 项。
- 停用状态下的光标与点击动作（`10044AD0`、What_Action 系列钩子，以及 Building ClickedAction `10016F60` 的停用分支）见 [ares-techno-hooks.md](ares-techno-hooks.md)。
- 占领时保留棱镜转发的干扰器。（`PoweredBy` 的队伍解放、静默重选，以及 `EnableEMPEffect2` `10062980`、`DisableEMPEffect2` `10062650` 与 `updateSpawnManager` `10063070` 的生成/从属管理更新，都在 `sim/powered_by.rs`。）
