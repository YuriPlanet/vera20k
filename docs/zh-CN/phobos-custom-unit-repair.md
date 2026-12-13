---
layout: default
title: "自定义维修厂"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 自定义维修厂

Phobos 允许 BuildingType 调整 `UnitRepair=`、`UnitReload=`、`Hospital=` 和 `Armory=` 建筑的服务节奏，以及每次付费维修恢复的血量与费用。

```ini
[BuildingType]                    ; rulesmd.ini 或地图中的类型数据
Units.RepairRate=0.02             ; 游戏分钟，可缺省
Units.RepairStep=40               ; 每次维修恢复的血量，可缺省
Units.RepairPercent=2.0           ; 费用系数，可缺省
Units.UseRepairCost=yes           ; no 表示免费，可缺省
```

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `Units.RepairRate` | 原版速率 | 服务周期；`UnitReload` 默认 `[General] ReloadRate`，`UnitRepair` 默认 `URepairRate`，`Hospital`/`Armory` 默认 `IRepairRate` |
| `Units.RepairStep` | 原版步长 | 每次付费维修恢复的血量；步兵默认 `IRepairStep`，其他单位默认 `RepairStep` |
| `Units.RepairPercent` | `[General] RepairPercent` | 维修费用的加成系数 |
| `Units.UseRepairCost` | 步兵否，其他是 | 该次维修是否扣款 |

读取代码在 `Ext/BuildingType/Body.cpp`；四个值都是可缺省值，键不存在时保留原版。只有 BuildingType 读取这些键，其他类型视为未设置。`[General] Phobos=no` 时这些值保留但不生效，零售数据仍与原版一致。

## 服务周期

`0x44C836`（`Ext/Building/Hooks.cpp` 的 UnitReload 分支）把原版周期维修换成 `rate = max(Units.RepairRate * 900, 1)`：每 `CurrentFrame % rate == 0` 帧，建筑设置 `SeparateRepair`，遍历无线电链接，向未升空、未满血且对 `NEED_TO_MOVE` 回复 ROGER 的链接发送 `REPAIR_TICK`，然后清除标志。负值跳过该分支；发送端仍会抑制原版逐次 `REPAIR_TICK`，所以建筑不维修，但装弹继续进行。

VERA 在 `sim/docking/airfield_reload.rs::periodic_unit_repairs` 实现该循环，由 `periodic_repairs_for_dock` 从建筑的 Repair AI 每帧调度；这样 `Mission_Repair` 的返回值仍保持原版 `ReloadRate * 900`，装弹/补给周期不变，而更短的自定义维修周期仍能生效。`SeparateRepair` 通过 `RadioPayload::separate_repair()` 随消息传递。

`0x44B8F1`（Hospital）和 `0x44BD38`（UnitRepair）把原版规则字段的加载改成 `Units.RepairRate.Get(原版值)`；VERA 在 `sim/docking/hospital.rs` 与 `sim/docking/building_dock.rs` 使用同一值计算服务阈值。`0x44BAFA`（Armory）原版加载 `[General] IRepairRate`；VERA 按需求说明也对其应用 `Units.RepairRate`（Phobos 本身只挂钩了 Hospital 分支）。Ares 路径下 `Units.RepairRate` 还会替换 `DockReloadTimers` 的逐机位 `ReloadRate`；负值保留逐机位计时器，并由周期分支禁用维修。

## 付费维修

`0x6F4D1A`（`TechnoClass_ReceiveCommand_Repair`）在发送方是设置了 `Units.RepairRate` 的 `UnitReload` 建筑、且 `SeparateRepair` 为假时，直接跳过普通 `REPAIR_TICK` 的效果。否则读取 `Units.RepairStep.Get(原版步长)`、`Units.RepairPercent.Get(RepairPercent)` 和 `Units.UseRepairCost.Get(兵种 != 步兵)`，计算

```
cost = int((Cost / (Strength / (double)step)) * percent)
cost = max(cost, 1)
```

并恢复 `max(step, 1)` 点血量。VERA 的对应实现是 `sim/radio/receive.rs::unit_repair_terms`，`SeparateRepair` 只出现在周期维修的无线电载荷中。

## 残留

- Phobos 的 `0x44C836` 钩子只在 `Mission_Repair` 被调度时运行。VERA 改为由 Repair AI 每帧运行周期分支，使短于原版 `ReloadRate` 的自定义速率生效；原版访问与装弹周期仍保持 `ReloadRate * 900`。
- Armory 的速率是本项目按需求说明增加的 VERA 行为；Phobos 的钩子列表不包含 `0x44BAFA`。
- 周期分支把血量高于 Strength 的链接当作受损目标；原版比较 `Health < Strength`。零售单位的血量会被钳制到 Strength，正常游戏不会遇到。
- 零售规则不写这些键，测试使用合成规则。
