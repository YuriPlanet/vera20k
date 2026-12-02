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

搜寻目标的单位，或按脚本攻击某类目标的队员（脚本动作 0 与 57），会遍历地图上的每个对象，跳过不在自身移动区域内的那些——移动区域即 `MovementZone` 允许它从当前位置抵达的范围。

- `same`（默认）：跳过，与原版一致。
- `any`：可以选中这些目标。
- `inrange`：当它准备使用的武器能从距目标最近的可通行格子打到目标时，可以选中；该格子按同 `SpeedType`、同 `MovementZone` 的单位来寻路。

飞行器与建筑没有移动区域，从不受此限制；警戒单位的环形扫描也不受影响。一旦 Phobos 生效，`same` 查建筑目标所在区域时改看其左上角格子而非中心，与 Phobos 一致。

来源：`TechnoTypeExt` 读取该键（`src/Ext/TechnoType/Body.cpp`），`TechnoExt::AllowedTargetByZone`（`src/Ext/Techno/Body.cpp`）借助 `src/Ext/Techno/Hooks.TargetEvaluation.cpp` 中的钩子 `TechnoClass_GreatestThreat_MapZoneSetContext`（0x6F9C67）与 `TechnoClass_EvaluateObject_MapZone`（0x6F7E47）做判断，替换掉原版 `TechnoClass::Evaluate_Candidate` 在 0x6F7E47..0x6F7EA1 处的测试。

## VERA20K 的归属

- `rules/object_type.rs` — 按类型的读取（`TargetZoneScanType`）。
- `rules/phobos_switch.rs` — Phobos 是否生效（`RuleSet::phobos`）。
- `sim/combat/greatest_threat.rs` — 遍历全部对象时的区域判断（`zone_admits`）。

## 残留

- Phobos 自己那几条做同样判断的攻击脚本动作尚未移植。
- 使用 `inrange` 时，若某个武器槽是空的（该类型没有这件武器），单位会跳过目标；Phobos 会去读那件缺失的武器。
