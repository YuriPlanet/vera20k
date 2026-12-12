---
layout: default
title: "简单部署载具部署与收起时的弹药变化"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 简单部署载具部署与收起时的弹药变化

每个 VERA20K 构建都包含此项 Phobos 功能。游戏规则、模式或地图出现本键，或设置 `[General] Phobos=yes` 时，本局的 Phobos 开关打开；使用原版数据时开关关闭，简单部署载具的弹药不会变化。

原版 `IsSimpleDeployer=yes` 单位在部署和收起时保留弹药。载具类型可以设置一个带符号的变化量，部署或收起完成时都会应用；结果保持在 0 与该类型最大弹药量之间。若部署同时通过 Ares `Convert.Deploy` 变形，则上限取变形后类型的 `Ammo=`。

```ini
[VehicleTypes]
0=MCV
[MCV]
IsSimpleDeployer=yes
Ammo=5                     ; 最大弹药量
Ammo.AddOnDeploy=2         ; 整数，默认 0
```

- `[VehicleType] Ammo.AddOnDeploy=`（整数，默认 0）：部署或收起完成时增加的带符号弹量。两条路径加同一个值：Phobos 的收起钩子调用同一个 helper，不会把符号反过来。值为 0 时不改变弹药。
- 结果夹在 `0..=Ammo=` 内，使用带符号运算；读取器按 `int` 读取。因此正值在收起时也可能补满弹药。
- 只有载具类型读取此键。Phobos 把它放在 `UnitTypeExt` 中；步兵、飞机或建筑类型写了同名键也不会读取，且这个被忽略的键不会打开 Phobos 开关。
- `[General] Phobos=no` 或选项开关 **Off** 时，键仍保留在类型数据中，但不生效。设为 `yes`，或载具类型写了该键，都会打开开关。
- 完成部署或收起且弹药数确实变化时，启动原生 `StartReloading` 计时（`0x006FB080`）；被夹到原值、实际没变时不启动。弹药 pip 读取实时数量，因此不需要单独的重绘标记。
- Ares `Convert.Deploy` 只在部署时提供上限，且只在 Ares 能执行变形时提供。只有变形后类型的 `Ammo=` 非负时才采用该上限；负值回退到当前类型作为本次夹取上限，对应 Phobos 的 `maxAmmoOverride >= 0` 检查。变化在变形之前应用，所以随后变形失败也会保留该变化，与 Phobos 一致。随后变形仍执行自己的容量转移，因此变形后类型为 `Ammo=-1` 时最终会落到原版的无限弹药计数。VERA20K 不单独建模 Phobos 的 `Mark(MarkType::Change)`，因为绘制直接读取弹药归属。
- `Ammo=-1` 的**当前类型**是原版的无限弹药表示。Phobos 的 `std::clamp(0, -1)` 区间未定义；VERA20K 将其定为上限 0，弹药落到 0 而不是回绕。这是记录在案的残留，不是原版数据路径。

## 原生位置

- 键与默认值：Phobos `src/Ext/UnitType/Body.cpp` 把 `Ammo.AddOnDeploy` 读入 `UnitTypeExt::Ammo_AddOnDeploy`；`src/Ext/UnitType/Body.h` 给出默认值 0。
- 变化：Phobos `UnitExt::HandleOnDeployAmmoChange`（`src/Ext/Unit/Body.cpp`）在值为 0 时直接返回；否则取可选的变形后类型 `Ammo=` 或当前类型 `Ammo=`，计算 `original + add`，夹到 `0..=maxAmmo`，仅在数量变化时调用 `StartReloading()` 和 `Mark(MarkType::Change)`。
- 部署：`src/Ext/Unit/Hooks.SimpleDeployer.cpp` 的 `DEFINE_HOOK(0x739AC0, UnitClass_SimpleDeployer_Deploy, 0x6)`（返回 `0x739CC3`）。`UnitClass::Deployed` 变为 true 后，解析 Ares `Convert.Deploy` 目标类型的 `Ammo=`，调用变化 helper，再播放 `DeploySound`。
- 收起：`DEFINE_HOOK(0x739CD0, UnitClass_SimpleDeployer_Undeploy, 0x6)`（返回 `0x739EBD`）。`Deployed` 变为 false 后，以当前类型 `Ammo=` 为上限调用同一个 helper，再播放 `UndeploySound`。
- VERA20K 在完成状态的 `Deployed` 写入之后、部署/收起音效之前应用变化，因此随后的变形能看到变化后的弹药。
- 来源：`src/Ext/UnitType/Body.cpp`、`src/Ext/UnitType/Body.h`、`src/Ext/Unit/Body.cpp` 和 `src/Ext/Unit/Hooks.SimpleDeployer.cpp`。

## VERA20K 的归属

- `rules/object_type.rs`：`ObjectType::ammo_add_on_deploy`，构造默认 0。
- `rules/object_type/reader.rs`：仅载具类型的 `phobos_read` 读取 `Ammo.AddOnDeploy`。
- `rules/ruleset/country_side.rs`：`ammo_add_on_deploy_for` 同时要求 `phobos()` 与载具类型。
- `sim/ammo.rs`：`TechnoAmmo::change_for_deploy` 饱和相加并夹到 `0..=maximum`，把 `max` 留给之后的 Ares `change_type_capacity`。
- `sim/unit_simple_deploy.rs`：`update_unit_simple_deploy` 记录完成的转换；`apply_deploy_ammo_change` 解析上限、应用变化，并在真实变化时启动 `StartReloading`。
- `rules/ruleset/config_hash.rs`：`phobos-ammo-add-on-deploy-v1`，只在 Phobos 开启且至少一个载具类型写了非零值时参与摘要。
