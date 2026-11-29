---
layout: default
title: "可选的 Phobos InfantryAutoDeploy"
lang: zh-CN
---

# 可选的 Phobos InfantryAutoDeploy <a id="optional-phobos-infantryautodeploy"></a>

[English](../phobos-infantry-auto-deploy.md) · **简体中文** · [Deutsch](../de/phobos-infantry-auto-deploy.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


使用 `--features phobos` 进行构建，让计算机控制的类似 GI 的步兵在交战时部署，就像他们在《红色警戒 2》中所做的那样。

```ini
[General]
InfantryAutoDeploy=false  ; boolean, default no

[SOMEINFANTRY]            ; InfantryType
InfantryAutoDeploy=       ; boolean, defaults to [General]
```

`InfantryClass::Approach_Target @ 0x00522340` 在当前 Doing 上进行拆分：27..30 在 `0x00522378` 处获取部署的分支，每隔一个值在 `0x0052236E` 处运行脚体并在 `0x00522373` 处返回。那次返回是 RA2 部署检查的位置，这就是尤里的复仇 AI 步兵停止部署的原因。钩子 `InfantryClass_ApproachTarget_InfantryAutoDeploy` 将其替换为跳回`0x00522378`，因此，一旦脚体完成，未部署的人就会在 `0x00522434` 处运行分支。

该分支保持本地人的大门不变：一个计算机房（`0x00522378..0x00522386`），`Deployer=`/`DeployFire=`，`DeployFireWeapon=`插槽中的非`AreaFire=`武器，一个触手可及的CanFireAt，以及调用者的零无移动参数。移动的机车停止（`ILocomotion+0x48`，其自己的`+0x54C`回调首先运行），步兵`+0x6E4`待部署已武装，并且绘制并丢弃一个场景`RandomRanged(0, 2)`（`0x0052249C..0x005224C1`）； a 停止了一个请求，非强制`Do_Action(27)`。对于空目标 (`0x006F77BB`)，CanFireAt 的答案为真，因此脚部身体刚刚清除了目标的人也会通过到达门。

资料来源：`src/Ext/Infantry/Hooks.cpp`、`src/Ext/InfantryType/Body.cpp` 和 `src/Ext/Rules/Body.cpp`（作者：TaranDahl）。

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` — `[General] InfantryAutoDeploy` 和 `RuleSet::infantry_auto_deploy_for`。
- `rules/object_type.rs` — 每个类型的密钥，仅针对 `InfantryTypes` 读取。
- `sim/movement/foot_approach.rs` — `approach_target` 进入 `approach_infantry_deploy_arm`，零售 Doing 27..30 条目也使用 `0x00522378..0x005224C6` 的一个端口，当键解析为 true 时，在 Foot 主体之后。

## 残差 <a id="residuals"></a>

- 部署请求本身属于现有的`Do_Action(27)`所有者；分支只决定何时询问。
- 零售规则测试推动静态计算机 GI 的部署；移动臂（停止、待部署、随机范围）遵循引用的指令，无需测试。
- `0x005224A8` 处的 `Get_MissionControl` 只提供了分支丢弃的指针，因此它没有端口。
