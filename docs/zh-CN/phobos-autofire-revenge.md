---
layout: default
title: "向自身位置自动开火与复仇武器"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 向自身位置自动开火与复仇武器

Phobos 为科技类型提供两个战斗钩子：单位无需搜索目标即可向自身位置自动开火；单位被击杀时可以向直接击杀来源发射复仇武器。两者都只在 Phobos 开启时生效。

## 向自身位置自动开火

```ini
[TechnoType]                       ; rulesmd.ini 或地图的类型数据
AutoTargetOwnPosition=yes          ; 布尔值，默认 no（旧名 AutoFire=）
AutoTargetOwnPosition.Self=yes     ; 布尔值，默认 no（旧名 AutoFire.TargetSelf=）
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `AutoTargetOwnPosition` | `false` | `Retaliate_And_Scan` 将目标设为自身所在格（强制攻击武器选择），不再扫描 |
| `AutoTargetOwnPosition.Self` | `false` | 与 `AutoTargetOwnPosition` 同用时把对象自身（而非所在格）传给 `Assign_Target`；原版会把自身目标折叠为所在格 |
| `AutoFire` | 未设置 | 旧别名，先于 `AutoTargetOwnPosition` 读取；新键会覆盖它 |
| `AutoFire.TargetSelf` | 未设置 | 旧别名，先于 `AutoTargetOwnPosition.Self` 读取；新键会覆盖它 |

该单位仍须允许主动寻敌：`CanPassiveAquire=no` 时不会进入这条扫描路径。

Phobos 钩子位于 `0x7098B9`，即 `TechnoClass::Retaliate_And_Scan @ 0x709820` 中扫描计时器重置之后。类型启用 `AutoTargetOwnPosition` 时，钩子直接设置目标并返回 `0x7099B8`，跳过已持有被动目标的检查与 `Greatest_Threat` 扫描。`Self=no` 设置目标为自身所在格，走普通强制攻击/武器选择流程；`Self=yes` 把对象自身传给 `Assign_Target`。原版 `TechnoClass::Assign_Target @ 0x006FCDB0` 会在 `0x006FCEB8` 将自身目标折叠为所在格，因此普通单位上两个键最终存储的都是所在格目标（折叠前的目标设置副作用仍会执行）；VERA20K 完整执行原版 `Assign_Target`，不跳过该折叠。

当类型从 `AutoTargetOwnPosition=yes` 转换成不带该键的类型时会清空目标，对应 Phobos 的 `FootExt::UpdateTypeData`（`Ext/Foot/Body.cpp:888-890`）。并行被动扫描规划器会跳过这类单位，交给实时扫描处理。

## 复仇武器

```ini
[TechnoType]
RevengeWeapon=REVWEAPON            ; 武器条目，默认空
RevengeWeapon.AffectsHouse=all     ; none|owner/self|allies/ally|team|enemies/enemy|all

[Warhead]
SuppressRevengeWeapons=no          ; 布尔值，默认 no
SuppressRevengeWeapons.Types=      ; 武器条目列表，默认空
```

| 键 | 默认值 | 效果 |
| --- | --- | --- |
| `[TechnoType] RevengeWeapon` | 空 | 单位死亡时向直接击杀来源发射的武器 |
| `[TechnoType] RevengeWeapon.AffectsHouse` | `all` | 受害者与击杀者之间允许开火的所属关系枚举 |
| `[TechnoType] RevengeWeapon.AffectsHouses` | 未设置 | 旧别名，先于 `RevengeWeapon.AffectsHouse` 读取；新键会覆盖它 |
| `[Warhead] SuppressRevengeWeapons` | `false` | 该弹头击杀目标时是否不触发复仇武器 |
| `[Warhead] SuppressRevengeWeapons.Types` | 空 | 开启抑制时只抑制列出的复仇武器；为空则抑制所有复仇武器 |

Phobos 钩子位于 `0x702672`，在 `TechnoClass::ReceiveDamage` 的死亡武器（`0x70266D`）之后、炸弹引爆（`0x70267F`）之前执行。被直接、有来源的攻击击杀的受害者会向该攻击者发射 `RevengeWeapon`，调用者为受害者自身，发射方所属为受害者所属。若找不到攻击者（例如无来源的范围伤害或超武击杀），不会发射复仇武器。`AffectsHouse` 按受害者与攻击者的所属关系判断，因此 `enemies` 会向敌对击杀者开火，而 `allies` 或 `owner` 不会。类型自身的 `RevengeWeapon` 会先于任何 AttachEffect 的 `RevengeWeapon` 发射。

击杀弹头设置 `SuppressRevengeWeapons=yes` 时，若 `.Types` 为空则跳过所有复仇武器；若列表非空则只跳过列出的武器（不区分大小写）。`SuppressRevengeWeapons=no` 时 `.Types` 不生效。该抑制同样作用于 AttachEffect 复仇武器。

## VERA20K 的实现位置

- `rules/native_processing/processed_type.rs`、`rules/object_type.rs`、`rules/object_type/reader.rs`、`rules/object_type/queries.rs`：科技类型的键、Phobos 规则遍历中的旧别名读取以及字段投影。
- `rules/warhead_type.rs`：`SuppressRevengeWeapons` 与 `.Types` 过滤。
- `sim/world/techno_ai/target_scan.rs`、`scan_batch.rs`：`retaliate_and_scan` 的自动目标分支（`Self` 传入对象自身后由既有 `Assign_Target` 执行原版折叠），以及 `plan_passive_scan` 和独立扫描器的实时扫描排除。
- `sim/combat/receiver_death.rs`、`sim/attach_effect/combat.rs`：死亡后的复仇武器分发、弹头抑制与 AttachEffect 整合。
- `sim/game_entity/type_conversion.rs`：类型转换去掉 `AutoTargetOwnPosition=` 时清空目标。
- `rules/ruleset/config_hash/later_parts.rs`、`sim/snapshot/migration/history.rs`：新类型引用的联机规则摘要与存档布局迁移。