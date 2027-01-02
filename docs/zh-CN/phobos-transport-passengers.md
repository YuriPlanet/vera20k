---
layout: default
title: "运输乘客、开顶射击与共享弹药"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 运输乘客、开顶射击与共享弹药

每个 VERA20K 构建都包含这组 Phobos 运输/乘客功能。游戏规则、模式或地图写了其中任意一个键（且未显式写 `[General] Phobos=no`），或设置 `[General] Phobos=yes` 时，本局的 Phobos 开关打开；显式写 `[General] Phobos=no` 时，即使存在这些键，运输、乘客所属和弹药也保持原版行为；使用原版数据时开关关闭。

这些键属于 Phobos 的 `TechnoTypeExt` 与 `RulesExt`（`Ext/TechnoType/Body.cpp`、`Ext/Rules/Body.cpp`）。VERA 在 `src/rules/object_type.rs` 中为所有技术类型读取类型键，在 `src/rules/phobos_globals.rs` 中读取全局键；它们是否进入多人规则摘要由 `src/rules/ruleset/config_hash.rs` 的 `phobos-transport-passengers-v1` 块控制。

## 乘客自动删除

`PassengerDeletion.*` 已由数字显示/AutoDeath 链完整实现：`Rate`、`Rate.SizeMultiply`、`UseCostAsRate`、`CostMultiplier`、`CostRateCap`、`AllowedHouses`、`DontScore`、`Soylent`、`SoylentMultiplier`、`SoylentAllowedHouses`、`DisplaySoylent`、`DisplaySoylentToHouses`、`DisplaySoylentOffset`、`ReportSound`、`Anim` 与 `UnderEMP`，并随 Phobos 开关生效。键表、倒计时和删除顺序见[数字显示](phobos-digital-display.md)。

## 开顶运输与乘客射击

开顶运输载具（`OpenTopped=yes`）把乘客的武器用于对外射击。以下全局键放在 `[General]`，类型键放在乘客或运输载具的 `[TechnoType]` 节；类型键未设置时使用全局值。

```ini
[General]
OpenTopped.IgnoreRangefinding=no
OpenTopped.AllowFiringIfDeactivated=yes
OpenTopped.AllowFiringIfAttackedByLocomotor=yes
OpenTopped.ShareTransportTarget=yes
OpenTopped.DecloakToFire=no
OpenTopped.FireWhileMoving=yes
OpenTopped.FireWhileMoving.BasedOnDestination=no
OpenTransport.FireWhileMoving=yes

[TransportType]
OpenTopped.RangeBonus=                 ; 整数；未设置用 [CombatDamage] OpenToppedRangeBonus
OpenTopped.DamageMultiplier=           ; 浮点；未设置用 [CombatDamage] OpenToppedDamageMultiplier
OpenTopped.WarpDistance=               ; 整数；未设置用 [CombatDamage] OpenToppedWarpDistance
OpenTopped.IgnoreRangefinding=         ; 布尔；未设置用 [General]
OpenTopped.AllowFiringIfDeactivated=   ; 布尔；未设置用 [General]
OpenTopped.AllowFiringIfAttackedByLocomotor= ; 布尔；未设置用 [General]
OpenTopped.ShareTransportTarget=       ; 布尔；未设置用 [General]
OpenTopped.DecloakToFire=              ; 布尔；未设置用 [General]
OpenTopped.FireWhileMoving=            ; 布尔；未设置用 [General]
OpenTopped.FireWhileMoving.BasedOnDestination= ; 布尔；未设置用 [General]

[PassengerType]
OpenTransport.RangeBonus=              ; 整数；未设置用 [CombatDamage] OpenTransport.RangeBonus
OpenTransport.DamageMultiplier=        ; 浮点；未设置用 [CombatDamage] OpenTransport.DamageMultiplier
OpenTransport.FireWhileMoving=         ; 布尔；未设置用 [General]

[CombatDamage]
OpenTransport.RangeBonus=0
OpenTransport.DamageMultiplier=1.0
```

- 客武器射程同时加上运输载具的 `OpenTopped.RangeBonus` 与乘客的 `OpenTransport.RangeBonus`，各字段先回退到自己的全局值，再按 leptons 加进射程。伤害倍率由 `GetCurrentFirepowerMultiplier` 与实际 `FireAt` 伤害阶段分别用运输载具和乘客的类型键（各回退到全局默认值）计算；`GetCurrentFirepowerMultiplier` 只有乘客仍持有存活 `Transporter` 时才乘这两个倍率，`FireAt` 伤害阶段只看 `InOpenToppedTransport` 并乘两者的 f32 乘积。这些类型覆盖只在 Phobos 开启时生效，`[General] Phobos=no` 时保持原版全局倍率。
- `OpenTopped.IgnoreRangefinding=yes` 让运输载具与 AI 用载具自身武器的范围索敌，而不是取乘客武器的范围；全局同名键提供默认值。Phobos 开启时 `GetWeaponRange`（`0x7012C0`，钩子 `0x7012C2`）会按运输载具的目标为每名乘客选武器（`OpenTransportWeapon` 或 `SelectWeapon`），只让 `FireInTransport=yes` 的乘客武器压低载具射程；Phobos 关闭时保持原版当前武器范围。
- 超时空武器乘客的最大作用范围在 Phobos 开启时取运输载具的 `OpenTopped.WarpDistance`，未设置时回退到 `[CombatDamage] OpenToppedWarpDistance`；Phobos 关闭时始终用全局值。
- 运输载具处于离线/停用状态（`is_offline()`，例如 Robot Tank 断电 `Deactivation`，不是 EMP 或 `Paralyzed`）时，乘客默认仍可对外开火；`OpenTopped.AllowFiringIfDeactivated=no` 使这类射击返回 `Illegal`。运输载具被 `IsLocomotor` 弹头作用时，由 `OpenTopped.AllowFiringIfAttackedByLocomotor` 控制（VERA 的近似见兼容说明）。
- `OpenTopped.ShareTransportTarget=no` 阻止运输载具把非空攻击目标同步给乘客；清除目标（`NULL`）的调用不受影响。
- `OpenTopped.DecloakToFire=yes` 时，开顶乘客的射击检查跳过载具的隐形阻挡，并在射击准入的 `GetFireError` 返回 `Ok` 后立即静默触发运输载具解除隐形（等价 `Uncloak(true)`，不播 `CloakSound`）；该副作用早于 web 目标丢弃和模块否决，即使本次射击随后被取消也已解除隐形。为 `no` 时保留原版/Phobos 的隐形检查。`[General]` 的默认值取 Phobos 构造函数的 `false`（见下方兼容说明）。以上所有新键只在 Phobos 开关打开时生效。
- `OpenTopped.FireWhileMoving`、`OpenTopped.FireWhileMoving.BasedOnDestination` 与 `OpenTransport.FireWhileMoving` 的默认值分别为 `yes`、`no`、`yes`。只有运输载具与乘客的 `FireWhileMoving` 都解析为 `yes` 且所选武器自身 `FireWhileMoving=yes` 时，乘客才能在运输载具移动中开火。否则 `CanFire` 会在以下情况返回 `Illegal`：`BasedOnDestination=no` 且运输载具确实在移动；`BasedOnDestination=yes` 且 `BalloonHover` 运输载具正在移动；或 `BasedOnDestination=yes` 且非 `BalloonHover` 运输载具存在目的地。移动中的开顶车辆获得新目的地时，每名无法在移动中射击其机动/时间目标的乘客会松开目标；即使运输载具和乘客允许移动射击，所选 `IsLocomotor` 或 `Temporal` 弹头对应的武器若 `FireWhileMoving=no`，也会松开该机动/时间目标。

## 共享弹药

只有 `OpenTopped=yes`、`Ammo>0` 且写了 `Ammo.Shared=yes` 的运输载具才会与乘客共享弹药；乘客自己也要写 `Ammo.Shared=yes`。

```ini
[TransportType]
OpenTopped=yes
Ammo=5
Ammo.Shared=yes
Ammo.Shared.Group=-1              ; 整数，默认 -1；-1 对所有可共享乘客生效

[PassengerType]
Ammo=5
Ammo.Shared=yes
Ammo.Shared.Group=1
```

每次运输载具调用 `TechnoClass::StartReloading`（`0x6FB080`，钩子 `0x6FB086`）时，按货舱顺序遍历乘客：运输载具有弹、乘客的 `Ammo.Shared=yes`、组别匹配（载具 `-1` 或双方组别相等）且乘客弹药低于自身 `Ammo=`，就从载具转移 1 发到该乘客。缺少弹药组件的异常乘客直接跳过，不扣除载具弹药。每名乘客每次最多收到 1 发，乘客弹药已满时不转移。运输载具必须拥有弹药，并由载具自己的装填/恢复流程触发，才会开始共享。

## 乘客所属同步

`Passengers.SyncOwner` 让运输载具改变所属时，货舱乘客一起换主；`Passengers.SyncOwner.RevertOnExit` 决定乘客离开时是否恢复登车前的所属。两项都有 `[General]` 默认值，类型键优先。

```ini
[General]
Passengers.SyncOwner=no
Passengers.SyncOwner.RevertOnExit=yes

[TransportType]
Passengers.SyncOwner=yes
Passengers.SyncOwner.RevertOnExit=yes
```

- 登车时，若 `SyncOwner` 与 `RevertOnExit` 都为 `yes`，乘客记录登车前的所属到存档字段 `original_passenger_owner`；`SyncOwner=yes` 且 `RevertOnExit=no` 时不记录，离开后保持同步后的所属。
- 运输载具每次实际换主（`TechnoClass::ChangeOwner` 尾部钩子 `0x701881`）时，每个存活乘客都走同一换主入口跟随新主；同一调用中的每个单位追随者也会各自触发同步。
- 运输载具在 `UnitClass::ReceiveDamage` 的濒死乘客段（钩子 `0x737F80`）会先把 `SyncOwner` 与 `RevertOnExit` 都为 `yes` 的乘客恢复到原所属，再处理开顶清空与乘客逃生/幸存。
- 乘客离开脚载具（Unit/Infantry/Aircraft）的货舱路径时，在 `FootClass::LeaveTransport`（`0x4DE722`）位置先移除其运输装填登记，再在 `RevertOnExit` 为 `yes` 且记录了原所属时恢复原所属；恢复期间持有 `RevertOnExitLatch`，供 `AutoDeath.OnOwnerChange` 与 `AttachEffect.DiscardOn.OwnerChange` 识别。原所属记录在离开后保留，符合 Phobos 的行为。建筑货舱路径（Hospital、Absorber 等 Building 载具）不执行这个 `FootClass` 钩子，保持乘客当前所属和登记不变。

## 在运输载具内装填

`ReloadInTransport` 让拥有弹药且写了该键的步兵/载具乘客在运输载具内使用自己的 `Reload`/`EmptyReload` 恢复弹药。

```ini
[General]
ReloadInTransport=no

[PassengerType]
Ammo>0
ReloadInTransport=yes
```

- 登车时，非 Aircraft/Building、类型 `Ammo>0` 且解析后的 `ReloadInTransport=yes` 的乘客会登记到场景的 `TransportReloaders` 列表；同一乘客不再适用时（离舱、类型转换或 UnInit）按 Phobos 的 `std::remove` 语义移除登记。
- 每帧主更新在 `UpdateAutoDeathObjectsInLimbo` 之后（钩子 `0x55B4E1`）遍历登记：乘客存活、Health > 0，且其运输载具仍在逻辑向量中时，调用乘客的 `Reload()`：Unit 走 `UnitClass::Reload`（`0x736CA0`，`MobileFire=no` 时检查 `ILocomotion+10` 并在移动中重锚计时器），其他 Foot 类走 `TechnoClass::Reload`（`0x6FB010`）。列表不因对象死亡或失效自动裁剪，保持与 Phobos 相同；Phobos 关闭时不执行。
- 运输中的步兵开火后（钩子 `0x51DF82`）也会走同一条装填路径；装填遵循乘客自己的弹药计时器与 Ares 的 `ReloadAmount`。若同时启用 Ares 的步兵开火装填（`0x51DF8C`）且两个条件都成立，按原生钩子顺序在 Phobos `0x51DF82` 后再执行 Ares 钩子，各自调用一次带共享弹药的 `StartReloading`。
- 仅运输载具自己触发弹药恢复时，`Ammo.Shared` 乘客才会共享装填；若只想在载具内恢复，请使用本键。

## 存档与摘要

- 新增存档字段：`GameEntity.seldom.original_passenger_owner` 与 `Simulation.transport_reloaders`；其写入器布局为 `0x9EB881AB`（冻结存档 `tools/save_compatibility/fixtures/9EB881AB.sav`），合并后的当前布局为 `0xB73C7FE7`（`tools/save_compatibility/fixtures/B73C7FE7.sav`）。
- `phobos-original-passenger-owner-v1` 仅在记录存在时进入世界哈希；`phobos-transport-reloaders-v1` 仅在列表非空时进入世界哈希。
- 新规则块 `phobos-transport-passengers-v1` 只在上述全局键或类型键取非默认值、且游戏打开 Phobos 时改变规则摘要。

## 原生位置

- `TechnoClass::AddPassenger` 入口 `0x71067B`：登车时记录原所属、登记 `ReloadInTransport`。
- `FootClass::RemoveFirstPassenger` `0x4DE722`：离舱时移除登记、持有回退锁存并恢复原所属。
- `TechnoClass::ChangeOwner` 尾部 `0x701881`：同步货舱乘客所属。
- `UnitClass::ReceiveDamage` 濒死乘客段 `0x737F80`：死亡前恢复原所属。
- `TechnoClass::StartReloading` 入口 `0x6FB086`：共享弹药转移。
- `ScenarioExt::UpdateTransportReloaders`（`Ext/Scenario/Body.cpp:112-121`），由 `LogicClass_Update_BeforeAll` `0x55B4E1` 在 AutoDeath 扫描之后调用。
- `InfantryClass::FireAt` 后的 `0x51DF82`：运输内步兵开火后开始装填。
- `TechnoClass::CanFire` 尾部 `0x6FC5C7`：停用、被 Locomotor 抬起、运输武器禁用与开火检查。
- `TechnoClass::GetWeaponRange` `0x7012C0`（Phobos 钩子 `0x7012C2`）：开顶乘客武器射程筛选；`TechnoClass::IsCloseEnoughToTarget` `0x6F72D2`：开顶/运输射程加成；`TemporalClass` `0x71A82C`：超时空射程；`TechnoClass::SetOpenTransportCargoTarget` `0x710552`：是否同步目标。
- `TechnoClass::GetWeaponState` `0x6FCA26` 与开火时的 `0x6FCD1D`：开顶射击解除隐形。
- 主要所有者：`src/sim/transport_reloaders.rs`、`src/sim/passenger.rs`、`src/sim/passenger/departure.rs`、`src/sim/world/sim_house_ownership.rs`、`src/sim/crew_survival.rs`、`src/sim/combat/fire_error.rs`、`src/sim/combat/world_fire.rs`、`src/sim/temporal.rs`。

## 兼容说明

- `OpenTopped.DecloakToFire` 的 `[General]` 默认值：Phobos 文档写默认 `yes`，但 Phobos `RulesExt` 构造函数（`Ext/Rules/Body.h:897`）实际初始化为 `false`；VERA 按运行中的构造函数值 `false`，只有显式写 `yes` 才解除隐形。
- 解除隐形时机：`0x6FCD1D` 的静默解除隐形副作用在射击准入的 `GetFireError` 返回 `Ok` 后立即执行（早于 web 目标丢弃与模块否决）；纯射程/可射击查询接口保持只读，不会解除隐形。若模组只查询而不进入射击准入，原生可能在探测时解除隐形而 VERA 不会。
- `UpdateTransportReloaders` 不主动裁剪死亡/失效条目，与 Phobos 的向量行为一致；只有离舱、类型转换与 UnInit 写入移除。
- `GetWeaponRange` 钩子 `0x7012C2` 为乘客调用 `SelectWeapon` 时使用 VERA 的无世界选择器（`NoTerrainObjects`、无地形/联盟上下文、`binary_frame=0`）；当模组依靠目标地形、联盟或帧状态选择乘客武器时，索引可能与原生略有差异；`OpenTransportWeapon`、`DrainWeapon` 与 `FireInTransport` 已覆盖。
- `OpenTopped.AllowFiringIfAttackedByLocomotor` 的“被 Locomotor 作用”在 VERA 中以运输载具 `lift()` 的 `swap_active()` 近似，尚不是原生逐弹头标志；只有模组同时使用 Magnetron/IsLocomotor 与该选项设为 `no` 时才可能出现差异。
- Phobos 文档称 `Passengers.SyncOwner` 不适用于 `Abductor=yes` 载具，但 Phobos 上游 `TechnoClass::AddPassenger` 钩子 `0x71067B` 没有 Abductor 分支；VERA 沿用统一登车钩子，因此 Abductor 也会同步乘客所属；仅在模组同时设置 `Abductor=yes` 与 `Passengers.SyncOwner` 时可见。
- `Passengers.SyncOwner` 的乘客换主会经过 VERA 的统一 `change_owner_with_rules` 入口（包含事件/钩子），与原生 `SetOwningHouse(..., false)` 的逐项副作用可能有极小的顺序差异；正常换主与死亡回退路径已验证。