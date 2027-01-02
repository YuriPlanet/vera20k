# 所属方变化转换（`Convert.HumanToComputer`、`Convert.ComputerToHuman`）

Phobos 允许步兵（Foot）在所属方于人类控制方与电脑控制方之间变化时转换为另一
类型。该调用位于 `TechnoClass_Captured_UpdateTracking @ 0x7015C9` 的 Foot
分支（`Ext/House/Hooks.cpp:203-300`），并使用共用的原地类型转换所有者。

```ini
[SOMETECHNO]
Convert.HumanToComputer=      ; Nullable<TechnoTypeClass*>，缺省或 none 关闭
Convert.ComputerToHuman=      ; Nullable<TechnoTypeClass*>，缺省或 none 关闭
```

## 行为

- **所属方变化。** 只有新旧所属方的人类/电脑控制属性不同才触发转换；即使配置了
  键，人类到人类、电脑到电脑的变更仍保持原类型。人类到电脑读取旧类型的
  `Convert.HumanToComputer`；电脑到人类读取旧类型的 `Convert.ComputerToHuman`。
- **转换。** 目标已配置且可解析到兼容类型时，通过共用的原地类型转换所有者
  装入目标类型：身份、所属方、乘客、老兵等级和状态保留，同时装载目标类型
  数据。目标缺失或未知时类型保持不变。
- **任务修正。** 电脑到人类的变更随后运行
  `TechnoExt::ChangeOwnerMissionFix`（`Ext/Techno/Body.Internal.cpp:234-260`），
  无论是否成功装入转换目标。它读取旧类型的 `ResourceGatherer` 与
  `DefaultToGuardArea`，清除建筑进入寻找锁存 `+0x68F` 与 `+0x690`，保留
  `+0x691`。当该 Foot 仍有活动无线电连接、旧类型设置了 `ResourceGatherer=yes`，
  或当前任务为 Harvest、Sleep、Harmless、Repair 时跳过任务覆盖。否则将任务
  覆盖为 Guard，标记下次扫描丢失目标，并在旧类型设置 `DefaultToGuardArea=yes`
  时排队 `AreaGuard`，否则排队 `Guard`，均带立即标志。
- 所属方变化钩子仅在 Phobos 启用时运行（`rules.phobos()`）。

## VERA20K 中的归属

- `rules::phobos_convert::PhobosConvert` 以可空类型名保存两个目标键（`none`
  清空）；`ObjectType::phobos_convert` 对外暴露它们。
- `sim::game_entity::type_conversion` 中的
  `Simulation::phobos_convert_on_owner_change` 与
  `Simulation::phobos_change_owner_mission_fix` 实现该钩子。它们由
  `sim::world::sim_house_ownership` 的 `change_owner_impl_inner` 在自动死亡
  所属方检查之后、所属方跟踪更新之前调用，因此读取旧类型键和标志时旧所属方
  仍然有效。
- `sim::building_entry_state` 中的
  `BuildingEntryLatches::clear_mission_fix_seeks` 清除这两个寻找锁存，并保留
  最近可进入建筑寻找锁存。
- 规则摘要部分 `phobos-convert-auto-v1` 覆盖两个键，并在 Phobos 生效时折叠
  偏离默认值的类型目标。
- 规则与运行时回归测试位于 `rules::phobos_convert_tests` 与
  `sim::game_entity::type_conversion::owner_tests`。

## 残留差异

- **任务修正中尚未移植的字节。** 原生 `ChangeOwnerMissionFix` 还会清除
  `ShouldScanForTarget` 与 `ShouldGarrisonStructure`。VERA 中这两个字节都没有
  所有者，因此只清除 `+0x68F` 与 `+0x690`。触发条件：任何进入任务修正的
  电脑到人类所属方变更。影响：两个标志保留旧值。频率：每次此类所属方变更
  一次。下游风险：在它们拥有所有者之前，目标扫描或进驻建筑可能保留陈旧状态。
