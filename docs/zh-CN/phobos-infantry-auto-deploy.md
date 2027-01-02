---
layout: default
title: "可选的 Phobos InfantryAutoDeploy"
lang: zh-CN
---

# 可选的 Phobos InfantryAutoDeploy

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

每个构建都包含这个 Phobos 扩展，并由游戏数据通过 Phobos 开关启用。它让电脑控制的“类 GI”步兵在交火时展开部署，就像它们在《红色警戒 2》里那样。使用原版规则、两个键都未设置时，Foot 主体之后的自动部署重入会像《尤里的复仇》一样保持关闭；部署分支本身仍服务于已部署的 Doing 27..30 入口。

```ini
[General]
InfantryAutoDeploy=false  ; 布尔值，默认 no

[SOMEINFANTRY]            ; InfantryType
InfantryAutoDeploy=       ; 布尔值，默认取 [General]
```

`InfantryClass::Approach_Target @ 0x00522340` 按当前 Doing 分支：27..30 走 `0x00522378` 的部署分支，其余任何值都运行 `0x0052236E` 处的 Foot 主体，并在 `0x00522373` 返回。那个返回点正是红警 2 放部署检查的地方，这也是尤里的复仇里 AI 步兵不再部署的原因。钩子 `InfantryClass_ApproachTarget_InfantryAutoDeploy` 把这个返回换成跳回 `0x00522378`，于是未部署的步兵会在 Foot 主体跑完后执行 `0x00522434` 处的那段分支。

该分支原样保留原生的门控：电脑阵营（`0x00522378..0x00522386`）、`Deployer=`/`DeployFire=`、`DeployFireWeapon=` 槽位上是非 `AreaFire=` 的武器、用该武器在射程内可用 CanFireAt，以及调用者的 no-move 参数为 0。正在移动的移动器会被停住（`ILocomotion+0x48`，其自身的 `+0x54C` 回调先运行），步兵的 `+0x6E4` 待部署标志被置上，并抽取一次场景级 `RandomRanged(0, 2)` 后丢弃（`0x0052249C..0x005224C1`）；已经停住的则请求非强制的 `Do_Action(27)`。CanFireAt 对空目标回答 true（`0x006F77BB`），所以目标刚被 Foot 主体清空的步兵也能通过射程门控。

来源：`src/Ext/Infantry/Hooks.cpp`、`src/Ext/InfantryType/Body.cpp` 与 `src/Ext/Rules/Body.cpp`（作者 TaranDahl）。

## VERA20K 的归属

- `rules/ruleset.rs` — `[General] InfantryAutoDeploy`，经 `phobos_read` 读取，因此该键会打开开关；以及 `RuleSet::infantry_auto_deploy_for`，它还要求 Phobos 开关。
- `rules/object_type.rs` — 逐类型的键，只对 `InfantryTypes` 读取，并且也经 `phobos_read`。
- `sim/movement/foot_approach.rs` — `approach_target` 会进入 `approach_infantry_deploy_arm`，它是 `0x00522378..0x005224C6` 的唯一移植，原版 Doing 27..30 的入口同样走它；当键解析为 true 时，在 Foot 主体之后调用。

## 兼容说明

- 部署请求本身属于既有的 `Do_Action(27)` 所有者；这段分支只决定何时发起请求。
- 原版规则的测试覆盖静止电脑 GI 的部署，以及移动分支（停止、待部署、一次 RandomRanged(0,2) 抽取）。
- `0x005224A8` 处的 `Get_MissionControl` 只提供一个被该分支丢弃的指针，因此没有对应移植。
