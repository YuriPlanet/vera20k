---
layout: default
title: "可选的 Phobos 目标区域扫描"
lang: zh-CN
---

# 可选的 Phobos 目标区域扫描

这个键决定：单位寻找攻击目标时，能否选中一个它开不过去的目标——隔着水面、翻不上悬崖，或藏在封闭角落里的那种。它在每个构建中都生效：规则、模式或地图里的这个键会为整局打开 Phobos（见 [Phobos 开关](phobos.md#the-phobos-switch)）。

```ini
[SOMETECHNO]             ; TechnoType
TargetZoneScanType=same  ; same、any 或 inrange
```

搜寻目标的单位、按脚本攻击某类目标的队员（脚本动作 0 与 57），或运行 Phobos 自带攻击动作（10000–10017）的队员，会遍历地图上的每个对象，跳过不在自身移动区域内的那些——移动区域即 `MovementZone` 允许它从当前位置抵达的范围。

- `same`（默认）：跳过，与原版一致。
- `any`：可以选中这些目标。
- `inrange`：当它准备使用的武器能从距目标最近的可通行格子打到目标时，可以选中；该格子按同 `SpeedType`、同 `MovementZone` 的单位来寻路。

飞行器与建筑没有移动区域，从不受此限制；警戒单位的环形扫描也不受影响。一旦 Phobos 生效，`same` 查建筑目标所在区域时改看其左上角格子而非中心，与 Phobos 一致。

来源：`TechnoTypeExt` 读取该键（`src/Ext/TechnoType/Body.cpp`），`TechnoExt::AllowedTargetByZone`（`src/Ext/Techno/Body.cpp`）借助 `src/Ext/Techno/Hooks.TargetEvaluation.cpp` 中的钩子 `TechnoClass_GreatestThreat_MapZoneSetContext`（0x6F9C67）与 `TechnoClass_EvaluateObject_MapZone`（0x6F7E47）做判断，替换掉原版 `TechnoClass::Evaluate_Candidate` 在 0x6F7E47..0x6F7EA1 处的测试。

## Phobos 攻击动作

10000–10017 是 Phobos 自带的攻击任务，走同一条扫描，因此也受同一个区域判断：

- `10000`–`10004` 选最近的目标，`10005`–`10009` 选最远的目标。
- `10010`–`10013` 选威胁最近的，`10014`–`10017` 选威胁最远的；它们使用
  Phobos 的威胁值：`ThreatPosed`、正的 `SpecialThreatValue` 乘
  `TargetSpecialThreatCoefficientDefault`、目标所属房的
  `EnemyHouseThreatBonus`、损伤量，以及距离衰减。该值保留 Phobos 的 C++
  `double` 运算，并以 `f64` 比较；原生整数分会精确转换，因此共用扫描不会
  丢掉 Phobos 的小数差异。
- 名字里带 `…Type…` 的动作把参数当作 `[AITargetTypes]` 的键；
  `RandomAttackType…` 再从该列表中随机抽一项，并作为 Phobos 的
  `IdxSelectedObjectFromAIList` 保存在队伍上，后续随机动作会复用它；
  普通的 `…Type…` 动作会清除这个记录。
  Phobos 的 `EvaluateObjectWithMask` 在判断候选时会忽略抽中的索引，
  所以列表中的每一项仍然都可以入选。随机动作的列表里没有存活且可用的敌人时，
  动作直接结束；普通列表动作的列表缺失或为空时，动作停留在本行。
- 动作 `12000`（`WaitIfNoTarget`）设置下一个攻击动作的重试次数：正数表示等待
  该次数，非正数表示不限次数。每次扫描落空都会启动 30 帧计时，并停留在同一行。
  扫描到目标时清除等待状态；扫描落空时清除保存的随机项。

```ini
[AITargetTypes]
0=HTNK,MTNK
```

`Repeat…` 动作会持续攻击，直到队伍没有目标或没有弹药；`Single…` 动作打完一个目标就结束。

## VERA20K 的归属

- `rules/object_type.rs` — 按类型的读取（`TargetZoneScanType`）。
- `rules/ruleset/loading.rs` — `[AITargetTypes]` 列表。
- `rules/phobos_switch.rs` — Phobos 是否生效（`RuleSet::phobos`）。
- `sim/combat/greatest_threat.rs` — 遍历全部对象时的区域判断（`zone_admits`）与保留顺序。
- `sim/team_script_vm/actions/phobos_attack.rs` — 动作表、列表选择、目标分配与重复处理。

## 安全差异

- 使用 `inrange` 时，若选中的武器槽为空（该类型没有这件武器），Phobos 会
  解引用缺失的 `WeaponType` 去读 `Range`，并在这里出错。VERA 把缺失武器当作
  零射程：非重合的目标一律拒绝，扫描继续；`SelectWeapon` 返回负索引时则和
  Phobos 一样在解引用前直接拒绝。

## 残留

本功能没有已知残留。
