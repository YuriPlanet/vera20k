---
layout: default
title: "索敌延迟与首帧分散"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 索敌延迟与首帧分散

原版用两个全局值按任务决定每个单位重新开始被动索敌的间隔。Phobos 允许按阵营（玩家或 AI）和按科技类型分别指定该间隔，并能把大量单位同时出生时的首次索敌分散到 15 帧内，避免同一帧一起索敌造成卡顿。

```ini
[General]
NormalTargetingDelay=27              ; 原版键，回退值
GuardAreaTargetingDelay=36           ; 原版键，区域守卫时的回退值
AINormalTargetingDelay=              ; 可空整数，默认继承 NormalTargetingDelay
PlayerNormalTargetingDelay=          ; 可空整数，默认继承 NormalTargetingDelay
AIGuardAreaTargetingDelay=           ; 可空整数，默认继承 GuardAreaTargetingDelay
PlayerGuardAreaTargetingDelay=       ; 可空整数，默认继承 GuardAreaTargetingDelay
AIAttackMoveTargetingDelay=          ; 可空整数，默认继承 NormalTargetingDelay
PlayerAttackMoveTargetingDelay=      ; 可空整数，默认继承 NormalTargetingDelay
DistributeTargetingFrame=no          ; 布尔，默认 no
DistributeTargetingFrame.AIOnly=yes  ; 布尔，默认 yes

[TechnoType]
AINormalTargetingDelay=              ; 可空整数，覆盖 [General]
PlayerNormalTargetingDelay=          ; 可空整数，覆盖 [General]
AIGuardAreaTargetingDelay=           ; 可空整数，覆盖 [General]
PlayerGuardAreaTargetingDelay=       ; 可空整数，覆盖 [General]
AIAttackMoveTargetingDelay=          ; 可空整数，覆盖 [General]
PlayerAttackMoveTargetingDelay=      ; 可空整数，覆盖 [General]
DistributeTargetingFrame=            ; 可空布尔，覆盖 [General]
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[General] AINormalTargetingDelay` | `NormalTargetingDelay` | 电脑控制的单位在其它任务下的索敌间隔 |
| `[General] PlayerNormalTargetingDelay` | `NormalTargetingDelay` | 玩家控制的单位在其它任务下的索敌间隔 |
| `[General] AIGuardAreaTargetingDelay` | `GuardAreaTargetingDelay` | 电脑控制的单位在区域守卫下的索敌间隔 |
| `[General] PlayerGuardAreaTargetingDelay` | `GuardAreaTargetingDelay` | 玩家控制的单位在区域守卫下的索敌间隔 |
| `[General] AIAttackMoveTargetingDelay` | `NormalTargetingDelay` | 电脑控制的单位在侵略移动下的索敌间隔 |
| `[General] PlayerAttackMoveTargetingDelay` | `NormalTargetingDelay` | 玩家控制的单位在侵略移动下的索敌间隔 |
| `[General] DistributeTargetingFrame` | `no` | 新单位的首次索敌分散到 `45 + 0..=15` 帧 |
| `[General] DistributeTargetingFrame.AIOnly` | `yes` | 只对电脑控制的单位分散 |
| `[TechnoType] ...TargetingDelay` | 未设置 | 该类型自己的值，未设置则继承 `[General]` |
| `[TechnoType] DistributeTargetingFrame` | 未设置 | 该类型自己的开关，未设置则继承 `[General]` |

未设置并不等于 `0`：原版的 `RandomRanged(0, 2)` 抖动仍会加上，所以设成 `0` 表示只有抖动、没有额外间隔。判定顺序是先侵略移动，再区域守卫，最后其它任务；阵营取自所属方的 `HouseClass::IsControlledByHuman @ 0x0050B730`。

## 被替换的路径

`TechnoClass::Retaliate_And_Scan @ 0x00709820` 抽取 `RandomRanged(0, 2)`，并在 `0x0070982E..0x007098B6` 加上 `Rules+0xE08`（`NormalTargetingDelay`）或 `Rules+0xE04`（`GuardAreaTargetingDelay`），再武装索敌计时器。Phobos 的 `TechnoClass_TargetAndEstimateDamage_TargetingDelay` 钩子在 `0x70982C` 处接管，在 `0x70989C` 继续执行，把加入的值换成「类型键 → `[General]` 键 → 原版值」中第一个有值的（`src/Ext/Techno/Hooks.Targeting.cpp:12`）。抖动抽取和 `+0x4FC` 的写入仍走原版。

Techno 构造器把新单位的计时器设为 45 帧（`0x006F2C33`/`0x006F2C39`）；Phobos 的 `TechnoClass_Init` 钩子（`0x006F42F7`）会重设计时器。`TechnoExt::InitializeState` 抽取 `RandomRanged(0, 15)`，当全局或类型开关生效、且 `.AIOnly` 下所属方不是玩家时，把计时器改为 `45 + RandomFactor`（`src/Ext/Techno/Hooks.cpp:261`、`282-328`）。该随机数对它初始化的每个单位都会抽取，无论最终是否使用。

## VERA20K 中的归属

- `rules/targeting_delay.rs`：六个延迟键、带两个开关的 `[General]` 块和类型覆盖，全部按 Phobos 的可空值语义读取。
- `rules/ruleset/general.rs`：解析结果与选择逻辑（`GeneralRules::targeting_delay`），回退值是原版值。
- `rules/object_type/reader.rs`：科技类型的六个键与 `DistributeTargetingFrame` 覆盖。
- `sim/world/techno_ai/target_scan.rs`：`resolved_targeting_delay` 是唯一解析点，实时索敌（`WorldScan::targeting_delay`）与规划提交（`commit_empty_passive_scan`）共用。
- `sim/world/world_spawn/construction.rs`：`install_techno_components` 通过 `distribute_targeting_frame_extra` 武装首次计时器，运行时出生与地图自带单位走同一条路径。
- `rules/ruleset/config_hash.rs`：`phobos-targeting-delay-v1` 摘要分块，仅在实际设置了键时加入，未设置的 Phobos 游戏保持原有摘要。

## 残余差异

- VERA 只对真正被分散的单位抽取 `RandomRanged(0, 15)`（`DistributeTargetingFrame.AIOnly` 开启时即只对 AI 单位抽取），Phobos 则对每个初始化的单位都抽取，与 `DistributeTargetingFrame` 是否开启、是否覆盖该单位无关。因此只要 Phobos 开启，后续其它不相关的随机抽取就可能与 Phobos 错位；Phobos 关闭时双方都保持原版随机流。
- 分散对构造路径安装的所有科技类别生效，包括建筑，与 `TechnoClass_Init` 一致。
- `DistributeTargetingFrame` 在出生时按所属方是否为玩家判定；被俘获的单位保留创建时的计时器，与原版一致。
