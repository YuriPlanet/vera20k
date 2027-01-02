# 禁止参与基地中心计算

`[TechnoType] IgnoreForBaseCenter=` 将某种科技类型排除出所属方的基地中心计算。该键为布尔值，构造默认值为 `no`（Phobos `Ext/TechnoType/Body.cpp:810`，声明 `Body.h:77`，构造 `:515`）。

```ini
[BuildingTypes]
[FAKEYARD]
IgnoreForBaseCenter=yes
```

该标志有两个消费者：

- `HouseClass::RecalcCenter`（`0x4FD1CD` / `0x4FD463`，`Ext/House/Hooks.cpp:94-105` 跳过）：带标志的建筑在 `RecalculateBase`（`0x004FD150`）的两遍扫描中都像非法坐标一样被跳过，既不进入加权中心的分子，也不进入其费用分母。
- `DisplayClass::ComputeStartPosition`（`0x4AC534`，`Ext/House/Hooks.cpp:111-120` 跳过）：带标志的初始科技单位不计入开场视图的坐标总和与计数，因此被忽略的初始单位会保留基地/后备坐标。

关闭 Phobos 或类型未设置该键时，默认 `no` 保持原版计算。

## VERA20K 中的归属

- `rules::object_type::ObjectType::phobos_ignore_for_base_center`，从每个科技类型节读取。
- `sim::world::house_base::recalculate_house_base_geometry` 在投影列表处过滤带标志的建筑，使加权中心和半径两遍使用同一份准入列表。
- `sim::world::camera_home::opening_view_on_player_technos` 在求和与计数前跳过带标志的初始科技单位。
- 仅当 Phobos 生效且至少一个类型设置该键时，通过 `phobos-ignore-for-base-center-v1` 部分进入规则摘要。
