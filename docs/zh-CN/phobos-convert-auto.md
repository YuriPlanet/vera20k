# 血量与弹药自动转换 (`Convert.Health.*`、`Ammo.AutoConvert*`)

Phobos 允许步兵（Foot）在血量比例或当前弹药量进入设定区间时转换为另一个
TechnoType。`FootClass_AI` 尾部（`Ext/Techno/Hooks.cpp:42-47`，钩子
`0x4DA54E`）依次在时间序章运行 `UpdateWarpInDelay`、在壳后运行
`UpdateTiberiumEater`（[吞噬泰伯利亚](phobos-tiberium-eater.md)），再运行
下面两个转换分支；两个分支共用原地类型转换所有者。

```ini
[SOMETECHNO]
Convert.Health=                ; Nullable<TechnoTypeClass*>，<default>/none/<none> 清空，未知保留前值
Convert.Health.AbovePercent=-1.0   ; Valueable<double>，血量比例排他下界
Convert.Health.BelowPercent=-1.0   ; Valueable<double>，血量比例包含上界
Ammo.AutoConvertType=          ; Nullable<TechnoTypeClass*>，<default>/none/<none> 清空，未知保留前值
Ammo.AutoConvertMinimumAmount=-1   ; Valueable<int>，负数表示无下限
Ammo.AutoConvertMaximumAmount=-1   ; Valueable<int>，负数表示无上限
```

## 行为

- **血量分支**（`Ext/Foot/Body.cpp:909-927`、`Ext/Techno/Body.cpp:752-759`）：
  两个边界都为负数时禁用。读取时若 `Above > Below` 不会交换，只输出不转换的
  警告（`Ext/TechnoType/Body.cpp:1197`）。解析到目标类型后，当
  `(hp > 0 ? ratio > Above : ratio >= Above) && ratio <= Below` 成立时转换；
  因此反向区间是空区间，永不转换。生命值和 Strength 都为 0 时视为位于区间内。
- **弹药分支**（`Ext/Foot/Body.cpp:888-909`）：最小值和最大值都为负数时
  禁用；类型自身 `Ammo=` 必须为正；当前弹药量需满足
  `(min < 0 || ammo >= min) && (max < 0 || ammo <= max)`。反向区间是空区间，
  永不转换。
- 弹药分支先于血量分支执行。转换与其他 Phobos/Ares 转换路径使用同一个原地
  类型转换所有者：身份、所属方、乘客、老兵等级和状态保留，同时装入目标类型
  的数据。
- 目标可以是同类别中任意已注册 TechnoType；缺失或未知目标保持原对象不变。

## VERA20K 中的归属

- `rules::phobos_convert::PhobosConvert` 保存全部 6 个类型键，并保留反向血量
  区间的原始值，使其成为空区间；`ObjectType::phobos_convert` 对外暴露它们。
- `sim::game_entity::type_conversion` 中的
  `Simulation::phobos_ammo_auto_convert` 与
  `Simulation::phobos_health_auto_convert` 在
  `Simulation::object_ai_visit_one_with_effects` 中于 `techno_ai_shell`
  之后运行，门控为 `rules.phobos()` 且类别不是 Structure。
- `sim::phobos_tiberium_eater` 中的
  `Simulation::phobos_update_tiberium_eater` 在同一尾部、两个转换调用之前
  运行；`UpdateWarpInDelay` 在 `sim::temporal` 序章中运行。
- `health_in_threshold` 通过 `Health::compare_ratio` 的掩码 x87 序关系实现
  原生阈值比较。
- 规则摘要部分 `phobos-convert-auto-v1` 覆盖全部 8 个键（下面 6 个加上
  [所属方变化目标](phobos-convert-owner.md)），并在 Phobos 生效时折叠偏离
  默认值的类型值。
- 规则与运行时回归测试位于 `rules::phobos_convert_tests` 与
  `sim::game_entity::type_conversion::auto_tests`；所属方变化测试位于
  `sim::game_entity::type_conversion::owner_tests`。
