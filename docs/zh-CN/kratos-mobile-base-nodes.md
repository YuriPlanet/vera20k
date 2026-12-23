---
layout: default
title: "移动建造节点"
lang: zh-CN
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# 移动建造节点

Kratos 把原版 `[BuildingType]` 的 `BaseNormal=` 和 `EligibileForAllyBuilding=` 扩展到非建筑
TechnoType，让存活单位用自身格子提供建造范围：

```ini
[CombatDamage]
AllowUnitAsBaseNormal=no
AllowJumpjetAsBaseNormal=no
AllowStandAsBaseNormal=no

[TANK]
BaseNormal=yes
EligibileForAllyBuilding=no
```

- `[CombatDamage] AllowUnitAsBaseNormal=`（默认 no）允许普通非建筑单位（`UnitType` 与
  `InfantryType`）作节点；`AllowJumpjetAsBaseNormal=`（默认 no）允许 JJ（移动中也可）作节点；
  `AllowStandAsBaseNormal=`（默认 no）为 Kratos 替身单位保留。三个键在 Auto 下都会启用 Kratos。
- 非建筑 `[TechnoType]` 的 `EligibileForAllyBuilding=` 默认 no，`BaseNormal=` 默认取生效后的
  `EligibileForAllyBuilding=`（`EligibileForAllyBuilding=yes` 时该类型默认也作为己方节点）；显式写
  `BaseNormal=no` 仍会完全关闭该类型（Kratos `Enable = BaseNormal`）。这两个键都是 Kratos 读取，
  在 Auto 下会启用 Kratos；原版 `[BuildingType]` 默认值保持 `BaseNormal=yes`、
  `EligibileForAllyBuilding=no`。
- 移动建造节点不包含 `AircraftType`。静止的 JJ 在 `AllowUnitAsBaseNormal=yes` 下按普通单位处理；
  移动中的 JJ 需要 `AllowJumpjetAsBaseNormal=yes`。`EligibileForAllyBuilding=yes` 按 Kratos
  `CanBeBase` 直接允许友军使用，不受原版 `BuildOffAlly=` 选项门控。
- Kratos 把符合条件的对象登记进 `BaseUnitArray`，并在
  `DisplayClass::Passes_Proximity_Check` 的 `0x4A904E` 钩子
  （`src/Hooks/MapExtHook.cpp`）中，当原版近邻检查失败时用它们的 `GetCoords()` 所在格测试待放
  建筑的范围。VERA 在
  `sim::production::production_placement` 的共享提供者判定中统一定义它们，放置校验、建造范围
  轮廓、AI 基地提供者和科技建筑选点都读取同一组移动格子。这些 Kratos 基地节点输入在启用时进入
  规则摘要；没有这些键的游戏保持原有摘要，旧存档也能继续读取。

残差：VERA 尚未实现 Kratos 替身单位，因此 `AllowStandAsBaseNormal=` 只被读取（Auto 下可启用
Kratos），当前没有对象使用它。Kratos 上游钩子把整段移动扫描都门控在 `AllowUnitAsBaseNormal=`
下，并读取了 `AllowJumpjetAsBaseNormal=` 但未使用；VERA 按说明让 `AllowJumpjetAsBaseNormal=`
独立生效，并保留静止／移动 JJ 的区分。
