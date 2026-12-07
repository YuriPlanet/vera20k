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

10000–10017 是 Phobos 自带的攻击任务。它们的动作参数不是原版
`Greatest_Threat` 的掩码，而是 `EvaluateObjectWithMask` 的目标类型 1–37；
扫描因此不再使用原版的半径、类别位和环形步进，而是像 Phobos 一样遍历
`TechnoClass::Array`，逐个对象判断目标类型、区域和队伍条件。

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
- 普通动作的 Target Type 含义如下（源码
  `Ext/Script/Mission.Attack.cpp` 的 `EvaluateObjectWithMask`，除非注明，
  都要求目标不是中立房）：

  1. Anything：任意非中立对象。
  2. Structures：非载具建筑。
  3. Ore Miners：矿车或资源采集单位/建筑。
  4. Infantry：步兵。
  5. Vehicles：载具、飞机和按载具处理的建筑。
  6. Factories：带 `Factory=` 的建筑。
  7. Base Defenses：`IsBaseDefense=yes` 的建筑。
  8. House Threats：当前目标属于队长，或距离在目标自身当前/副武器射程
     四倍或队长 `GuardRange` 两倍内的非中立对象。
  9. Power Plants：`Power=` 为正的建筑。
  10. Occupied：有驻军的建筑（不要求非中立）。
  11. Tech Buildings：`Capturable=yes` 且 `NeedsEngineer=yes` 的建筑
      （不要求非中立）。
  12. Refineries：精炼厂或资源建筑，以及非矿车的资源采集载具。
  13. Mind Controllers：当前或副武器弹头带 `MindControl=yes` 的对象。
  14. Air Units：飞机、`Jumpjet=yes` 对象或正在空中的对象。
  15. Naval：`Naval=yes` 或位于水格的对象。
  16. Disruptors：带抑制、干扰、伪装或裂缝发生器的对象。
  17. Ground Vehicles：非海军的载具/按载具处理的建筑，或已落地的飞机。
  18. Economy：矿车、资源采集单位、精炼厂、资源建筑或矿厂。
  19. Infantry Factory：`Factory=InfantryType` 的建筑。
  20. Vehicle Factory：非海军且 `Factory=UnitType` 的建筑。
  21. Aircraft Factory：`Factory=AircraftType` 或停机坪建筑。
  22. Radar：`Radar=yes` 或 `SpySat=yes` 的建筑。
  23. Tech Labs：在 `[AI] BuildTech=` 列表中的建筑。
  24. Naval Factory：`Naval=yes` 且 `Factory=UnitType` 的建筑。
  25. Super Weapon：带任一超武的建筑。
  26. Construction Yard：建造厂或 `BaseUnit=` 里的载具。
  27. Neutrals：任意中立对象（不要求敌对）。
  28. Generators：带伪装或裂缝发生器的建筑。
  29. Radar Jammers：`RadarJamRadius>0` 的对象。
  30. Inhibitors：设置过 `InhibitorRange=` 的对象。
  31. Naval Units：非建筑的海军单位或位于水格的对象。
  32. Mobile Units：非建筑对象，或按载具处理/资源采集的建筑。
  33. Capturable：`Capturable=yes` 的建筑。
  34. Area Threats：位于队长 `GuardRange` 内的非中立对象。
  35. Vehicle & Naval Factory：`Factory=UnitType` 的建筑。
  36. Non-defensive Structures：`IsBaseDefense=no` 的非载具建筑。
  37. Bridge Repair Huts：`BridgeRepairHut=yes` 的建筑。

- 扫描海军目标时，候选若是 `Naval=yes`、`Underwater=yes` 且处于完全隐身的
  潜艇，队长 `NavalTargeting=0`（`Underwater_Never`）或 `6`（`Naval_None`）
  会跳过它；其他 `NavalTargeting=` 值保留。
- 动作 `12000`（`WaitIfNoTarget`）设置下一个攻击动作的重试次数：正数表示等待
  该次数，非正数表示不限次数。扫描落空时清除保存的随机项；有重试次数时，
  动作启动 30 帧计时并停留在同一行，扫描到目标时清除等待状态。
- 队伍没有队长、任一机场绑定且已落地的飞机弹药低于 `Ammo=`，或全队成员
  都没有武器且不在特工/工程师模式时，动作清除等待和随机项并直接结束，不再
  调用攻击协调。
- 已有目标在每次进入时复核：目标必须存活、可被当前武器选中、不是友军
  （被心控的除外），且不是免疫或不可攻击对象；失败时清空目标并重新选择。
- 攻击成员若为潜艇等 `LandTargeting=Land_Not_OK` 的水下单位且目标在陆地，
  改为 `Area_Guard`；已落地且有弹的飞机设置攻击目的地；间谍进入、C4 步兵
  爆破、工程师占领。
- `OnlyTargetHouseEnemy=` 使用队长所属房当前的 `EnemyHouseIndex`；没有敌人房
  时该过滤不生效。`Repeat…` 动作会持续攻击，直到目标死亡或上述队伍条件
  结束；`Single…` 动作打完一个目标就结束。队友击杀目标会设置
  Phobos 的 `LastKillWasTeamTarget`，非 Repeat 动作随即结束，Repeat 动作
  重新选目标。

```ini
[AITargetTypes]
0=HTNK,MTNK
```

## VERA20K 的归属

- `rules/object_type.rs` — 按类型的读取（`TargetZoneScanType`）。
- `rules/ruleset/loading.rs` — `[AITargetTypes]` 列表。
- `rules/phobos_switch.rs` — Phobos 是否生效（`RuleSet::phobos`）。
- `sim/combat/greatest_threat.rs` — 目标类型 1–37（`phobos_target_matches`）、
  独立对象遍历（`phobos_greatest_threat`）、区域判断（`zone_admits`）与保留顺序。
- `sim/team_script_vm/actions/phobos_attack.rs` — 动作表、列表选择、队伍前置
  条件、已有目标复核、目标分配、成员分支与重复处理。

## 安全差异

- 使用 `inrange` 时，若选中的武器槽为空（该类型没有这件武器），Phobos 会
  解引用缺失的 `WeaponType` 去读 `Range`，并在这里出错。VERA 把缺失武器当作
  零射程：非重合的目标一律拒绝，扫描继续；`SelectWeapon` 返回负索引时则和
  Phobos 一样在解引用前直接拒绝。
- Phobos 的 `CDTimerClass::Completed` 在未启动时返回 false；VERA 的
  `CdTimer::expired` 把未启动视为到期。攻击动作只在
  `phobos_wait_no_target_attempts != 0` 时启动 30 帧计时，所以没有 12000 时
  首次落空仍立即结束，有 12000 时按 30 帧等待。

## 残留

- 目标类型 33/37 仍只检查 `Capturable=` / `BridgeRepairHut=`，没有读取
  `MapClass::IsLinkedBridgeDestroyed` 的桥端点状态；因此桥未断时也可能把
  桥修屋当作可用目标。
- `ForceGlobalOnlyTargetHouseEnemy`（动作 14004）尚未接入 VERA 的房屋状态；
  队伍级 `OnlyTargetHouseEnemy=` 已按上面的规则处理。
