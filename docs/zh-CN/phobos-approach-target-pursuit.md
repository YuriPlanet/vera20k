---
layout: default
title: "接近目标时直接追击"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 接近目标时直接追击

每个 VERA20K 构建都包含此项 Phobos 功能。游戏规则、模式或地图出现下列任一键，或设置 `[General] Phobos=yes` 时，本局的 Phobos 开关打开；使用原版数据时开关关闭，Approach 保持原有的环形目的地。

原版 Approach 把单位送往目标周围一圈、半径等于自身武器射程的单元格。两个可选键可让某类单位直接把目标本身作为目的地，并在目标进入射程时结束接近。

```ini
[General]                                  ; rulesmd.ini
ApproachTarget.StopWhenInRange=no         ; 布尔，默认 no
[VehicleTypes]
0=TANK
[TANK]
ApproachTarget.PursuitTarget=no           ; 布尔，默认 no
ApproachTarget.StopWhenInRange=no         ; 可空布尔，默认未设置
```

- `[TechnoType] ApproachTarget.PursuitTarget=`（布尔，默认 no）：把目标对象本身作为 Approach 目的地，类似基洛夫空艇的追击方式，而不是选一个环形单元格。旧写法 `AttackMove.PursuitTarget=` 先作为别名读取；两个键都出现时正式键优先。
- `[TechnoType] ApproachTarget.StopWhenInRange=`（可空布尔，默认未设置）：真时目标一旦进入射程就停下，并保留目标。未设置时继承 `[General] ApproachTarget.StopWhenInRange=`。
- `[General] ApproachTarget.StopWhenInRange=`（布尔，默认 no）：全局回退值。旧写法 `AttackMove.StopWhenTargetAcquired=` 先作为别名读取。
- 类型上的 `no` 会覆盖全局的 `yes`，因此继承来的设定可以按类型关闭。
- `PursuitTarget=` 与 `StopWhenInRange=` 对步兵和载具都生效，适用于所有 Foot 类移动单位。
- 两个键都是 Phobos 输入：`[General] Phobos=no` 时它们被忽略，也不会打开开关。

`PursuitTarget=` 打开且停止键没有结束本次调用时，Approach 把目标对象设为目的地并返回。`StopWhenInRange=` 打开且目标已在射程内时，Approach 结束接近，不再搜索环形单元格。并未真正移动的单位会保留待执行的旧目的地。原生 `StopMoving` 清掉 locomotor 的目的地，但不会清除已经提交的 head；`AbortMotion` 只清 NavCom，因此单位仍可能走完该 head。开顶运输船载有乘客时跳过停止，除非 `OpenTopped.IgnoreRangefinding=yes`；VERA20K 尚未移植该键，因此按默认 `no` 处理，即跳过停止。

## 原生位置

- 追击：Phobos `Hooks.Firing.cpp` 的 `DEFINE_HOOK(0x4D57EA, FootClass_ApproachTarget_PursuitTarget, 0x9)`，位于丢弃/允许分支（`0x4D57E4`）之后。钩子调用 `FootClass::SetDestination(Target, 1)`，清 `EDI` 和栈上 `0x10` 的目的地，并跳到公共返回 `0x4D5A34`。键关闭时继续执行 `0x4D57EA` 的原指令。
- 停止：Phobos `DEFINE_HOOK(0x4D5A34, FootClass_ApproachTarget_StopWhenInRange, 0x6)`，挂在 `0x4D5A2C` 到达的射程内返回点。`closeEnough` 成立时，钩子先对 `InLimbo`、并未真正移动的 locomotor，以及开顶运输船载有乘客且未开 `OpenTopped.IgnoreRangefinding` 的情况直接返回；否则类型值（回退全局）为真时调用 `StopMoving()` 和 `AbortMotion()`。无论走哪条，`0x4D5A34` 的原返回都会执行。
- `FootClass::StopMoving`（Unit 虚表 `+0x500`，`0x004D55C0`）调用活动 locomotor 的 `+0x48` `Stop_Moving`；Drive `0x004AFE00` 清目的地，但保留已提交的 head。`FootClass::AbortMotion @ 0x004DF0D0` 只清 NavComAux 和 NavCom。VERA20K 按此顺序执行，并在清 NavCom 前应用 locomotor 自己的后续。
- 来源：`src/Ext/Techno/Hooks.Firing.cpp`、`src/Ext/Rules/Body.cpp`、`src/Ext/Rules/Body.h` 和 `src/Ext/TechnoType/Body.cpp`。

## VERA20K 的归属

- `rules/ruleset/general.rs`：`[General] ApproachTarget.StopWhenInRange`、其别名和 false 构造值。
- `rules/object_type.rs` 与 `rules/object_type/reader.rs`：两个 TechnoType 键、它们的别名，以及按类型的可空停止值。
- `sim/movement/foot_approach.rs`：`approach_stop_when_in_range` 先取类型值再取全局值；`stop_approach_motion` 仅在 `Is_Really_Moving_Now` 成立时先停活动 locomotor、再清 NavCom；Approach 主体在 NavCom 重算前设置对象目的地。带任一键的单位走串行 Approach，避免并行目的地规划器把它的目的地换成环形单元格。
- `rules/ruleset/config_hash.rs`：`phobos-approach-target-v1`，只在 Phobos 开启且存在显式值时参与摘要。
