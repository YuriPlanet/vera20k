# 所属方变化转换（`Convert.HumanToComputer`、`Convert.ComputerToHuman`）

Phobos 允许步兵（Foot）在所属方于人类控制方与电脑控制方之间变化时转换为另一
类型。该调用位于 `TechnoClass_Captured_UpdateTracking @ 0x7015C9` 的 Foot
分支（`Ext/House/Hooks.cpp:203-300`），并使用共用的原地类型转换所有者。

```ini
[SOMETECHNO]
Convert.HumanToComputer=      ; Valueable<TechnoTypeClass*>，none/<none> 清空，未知/<default> 保留前值
Convert.ComputerToHuman=      ; Valueable<TechnoTypeClass*>，none/<none> 清空，未知/<default> 保留前值
```

## 行为

- **外层门控。** Foot 分支先计算 `humanAndComputer`：仅当旧类型设置了
  `AutoDeath.Behavior=`（可空值）、带有类型设置了 `DiscardOn=OwnerChange` 的
  活动 AttachEffect，或任一 `Convert.HumanToComputer` /
  `Convert.ComputerToHuman` 解析到实际类型（未知目标名不算已解析指针）时才为真。
  三项都不满足时，转换与任务修正都不会运行。
- **所属方变化。** 在门控为真的前提下，只有新旧所属方的人类/电脑控制属性不同
  才触发转换；即使配置了键，人类到人类、电脑到电脑的变更仍保持原类型。人类到
  电脑读取旧类型的 `Convert.HumanToComputer`；电脑到人类读取旧类型的
  `Convert.ComputerToHuman`。
- **转换。** 目标已配置且可解析到兼容类型时，通过共用的原地类型转换所有者
  装入目标类型：身份、所属方、乘客、老兵等级和状态保留，同时装载目标类型
  数据。目标缺失或未知时类型保持不变。
- **任务修正。** 通过门控的电脑到人类变更随后运行
  `TechnoExt::ChangeOwnerMissionFix`（`Ext/Techno/Body.Internal.cpp:234-260`），
  无论该方向自己的有效转换目标是否装入（例如只有相反的 `Convert.*` 键解析成功，
  或门控由 `AutoDeath.Behavior=` / 活动的 `DiscardOn=OwnerChange` 效果打开）。
  它读取旧类型的 `ResourceGatherer` 与
  `DefaultToGuardArea`，并在任何提前返回之前清除 `ShouldScanForTarget` 字节
  （`Foot+0x68A`）以及建筑进入寻找锁存 `+0x68F`、`+0x690` 与
  `ShouldGarrisonStructure`（`+0x691`）。当该 Foot 仍有活动无线电连接、旧类型设置了 `ResourceGatherer=yes`，
  或当前任务为 Harvest、Sleep、Harmless、Repair 时跳过任务覆盖。否则将任务
  覆盖为 Guard，标记下次扫描丢失目标，并在旧类型设置 `DefaultToGuardArea=yes`
  时排队 `AreaGuard`，否则排队 `Guard`，均带立即标志。
- 所属方变化钩子仅在 Phobos 启用时运行（`rules.phobos()`）。

## VERA20K 中的归属

- `rules::phobos_convert::PhobosConvert` 对外暴露两个目标指针；
  `PhobosConvertTargets` 按每个执行的规则层当时已注册的类型逐层解析
  （`Valueable` 语义：`none`/`<none>` 清空，未知名称与 `<default>` 保留前值）。
  `ObjectType::phobos_convert` 对外暴露它们。
- `sim::game_entity::type_conversion` 中的
  `Simulation::phobos_convert_on_owner_change` 与
  `Simulation::phobos_change_owner_mission_fix` 实现该钩子。它们由
  `sim::world::sim_house_ownership` 的 `change_owner_impl_inner` 在自动死亡
  所属方检查之后、所属方跟踪更新之前调用，因此读取旧类型键和标志时旧所属方
  仍然有效。
- `sim::building_entry_state` 中的
  `BuildingEntryLatches::clear_mission_fix_seeks` 清除 `+0x68F`、`+0x690` 与
  `+0x691`；`sim::components` 中的 `FootPathRuntime::clear_scold_latch` 清除
  Phobos 称为 `ShouldScanForTarget` 的 `+0x68A` 字节。
- 规则摘要部分 `phobos-convert-auto-v1` 覆盖两个键，并在 Phobos 生效时折叠
  偏离默认值的类型目标。
- 规则与运行时回归测试位于 `rules::phobos_convert_tests` 与
  `sim::game_entity::type_conversion::owner_tests`。
