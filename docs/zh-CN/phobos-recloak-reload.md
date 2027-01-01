---
layout: default
title: "可选的 Phobos 装填与射程内重新隐形"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 可选的 Phobos 装填与射程内重新隐形

每个 VERA20K 构建都包含此 Phobos 功能。游戏的 Phobos 开关打开时启用；关闭时保留 gamemd 原版行为。

开关打开后，`DecloakToFire=no` 的武器不再在以下两处让开火者保持现形：武器装填期间，以及当前目标处于射程内时。因此潜艇、海豚和巨型乌贼在攻击途中可以重新潜入隐形，雷鸣攻击潜艇使用鱼雷时同样如此。开火者随后隐形时，飞行中的炮弹仍算作它发射的。配置沿用原版武器的 `DecloakToFire` 值（默认 `yes`），Phobos 不新增 INI 键。

## 原生位置

- `TechnoClass::GetROF @ 0x006FCFA0`：Phobos 的 `TechnoClass_RearmDelay_CanCloakDuringRearm`（`0x006FCFE0`）按正在启动装填计时器的武器记录 `TechnoExt::CanCloakDuringRearm = !pWeapon->DecloakToFire`。`TechnoClass_IsReadyToCloak_Wrapper` 在该值设置时临时停止装填计时器，让重新隐形通过装填门槛。
- `TechnoClass::InWeaponRange`（`0x006F7792`）：Phobos 的 `TechnoClass_InWeaponRange_DecloakToFire` 在准备隐形的对象当前选中武器为 `DecloakToFire=no` 时返回 false，使射程门槛不阻止隐形。
- `BulletClass::PointerExpired @ 0x004684E0`：Phobos 的 `BulletClass_PointerExpired_OwnerFix`（`0x00468503`）仅在过期对象正被移除（`UnInit`）时清空炮弹所有者；开火者随后隐形时，飞行中的炮弹仍算作它发射的。

来源：`src/Ext/Techno/Hooks.Cloak.cpp`、`src/Ext/Techno/Hooks.Firing.cpp` 与 `src/Misc/Hooks.BugFixes.cpp`，作者为 Phobos Developers。

## VERA20K 的归属

- `sim/world/techno_ai_cloak.rs`：`stock_cloak_tick_facts` 读取保存的装填标志，并按实时盖特机炮阶段对当前目标选择射程门槛武器。
- `sim/game_entity/gunner.rs`：`rearm_after_fire` 把刚开火武器的 `!DecloakToFire` 写入 `Seldom::can_cloak_during_rearm`；该字段随存档保存，旧存档迁移时取 false。
- `sim/combat/world_fire/shot_phases.rs`：`rearm_firer` 传入 Phobos 开关与刚开火武器的标志。
- `sim/projectile.rs` 与 `sim/world/lifecycle/pointer_expiry.rs`：`ProjectileStore::pointer_expired` 接收 `keep_source`，Phobos 运行时在 `Detach_All` 中保留所有者，在 `UnInit` 中清除。