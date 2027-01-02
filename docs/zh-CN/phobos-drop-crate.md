# 死亡时掉落箱子（`DropCrate`）

一个 `Nullable<Powerup>`：使死亡对象在死亡格留下一只固定 `[Powerups]` 类型的
箱子。

## 键

| 键 | 类型 | 默认值 |
|---|---|---|
| `DropCrate=` | `Nullable<Powerup>` | 未设置 |

读取位置：`TechnoTypeExt::LoadFromINI`（`Ext/TechnoType/Body.cpp:1446`），声明
`Ext/TechnoType/Body.h:431`，构造函数 `Body.h:851`。VERA 在
`src/rules/phobos_techno_extras.rs` 读取它，归属
`ObjectType::phobos_techno_extras.drop_crate`。

`detail::read<Powerup>`（`Utilities/TemplateDef.h:648-676`）对固定的
`[Powerups]` 名称表（`Powerups::Effects`）做精确、大小写不敏感的扫描，因此未知
名称属于解析失败，会保持该 nullable 未设置。VERA 用
`crate::rules::powerups::POWERUP_NAMES` 解析名称——相同的十九个名称、相同的槽位
顺序——并保存槽位索引。

## 行为

`TechnoExt::GetDropCrateIndex`（`Ext/Techno/Body.Internal.cpp:275-299`）在实例
没有逐实例覆盖时返回类型的槽位，否则返回 `-1`。两个调用点都在科技对象的销毁登记
之后：

```cpp
// 0x702E4E, TechnoClass::RegisterDestruction
const int nSelectedPowerup = TechnoExt::GetDropCrateIndex(pVictim);
if (nSelectedPowerup >= 0)
    TechnoExt::TryToCreateCrate(pVictim->Location, static_cast<Powerup>(nSelectedPowerup));

// 0x70337D, HouseClass::RegisterDestruction (the Chronoshift teleport path)
```

`TryToCreateCrate`（`Ext/Techno/Body.cpp:579-656`）把位置换算成格子，然后按
`currentRange = 0..10` 的环向外扫描——上边一行 `y - r` 从左到右，下边一行
`y + r`，再是左右两列——在每个格子调用
`MapClass::PlacePowerupCrate @ 0x0056BEC0`，直到某格接受。VERA 已将该被调者实现为
`sim::crates::place_crate`（`src/sim/crates.rs`）：它吸附格子、取第一个空箱子
槽、放置覆盖物、设置 `CrateRegen`，并写入拾取时作为已选结果读取的 powerup 字节。

VERA 将销毁钩子移植为 `Simulation::drop_crate_on_destruction`
（`src/sim/phobos_drop_crate.rs`），从 `Simulation::record_the_kill` 在击杀记账
之前调用——即 `0x702E4E` 位置。它通过 `Simulation::place_crate_at`（同一个
`place_crate` 所有者）重现环形扫描。该钩子仅在 `RuleSet::phobos()` 为真时运行；
`[General] Phobos=no` 时加载分支会清空 `ObjectType::phobos_techno_extras`，且摘要
部分 `phobos-drop-crate-v1` 声明 `DropCrate`，在 Phobos 生效时折叠每个类型的槽位。

## 残余

**逐实例覆盖尚未移植。** `TechnoExt::DropCrate` / `DropCrateType`
（`Ext/Techno/Body.Internal.cpp:285-295`）仅由 Phobos 触发动作
`SetDropCrate=600`（`Ext/TAction/Body.cpp:690-720`）写入，而 VERA 尚未实现该动作。
触发：地图对带标签的科技对象触发该动作。效果：由类型的 `DropCrate=` 决定，忽略
动作参数，设为 `0`（禁用）的动作被忽略。频率：模组作者制作的地图。风险：掉落的
箱子类型不是地图想要替换或禁止的类型。

`HouseClass::RegisterDestruction`（`0x70337D`）的超时空传送调用点没有单独的 VERA
入口；摧毁目标的超时空传送会到达同一个 `record_the_kill` 事务。

## 测试

- `src/rules/phobos_techno_extras_tests.rs` —
  `drop_crate_resolves_a_powerup_slot_and_rejects_unknown_names`、
  `drop_crate_alone_turns_phobos_on_and_names_the_digest_values` 与
  `the_phobos_master_switch_off_clears_drop_crate`。
- `src/sim/phobos_drop_crate_tests.rs` — 通过生产销毁事务：
  `drop_crate_places_its_powerup_near_the_death_cell`、
  `an_unset_drop_crate_places_nothing` 与
  `phobos_master_switch_off_places_no_drop_crate`。
