# 吞噬泰伯利亚 (`TiberiumEater.*`)

Phobos 允许步兵（Foot）在运行任务时吞噬周围地块的泰伯利亚，将收益记给所属方，
显示漂浮资金文字并生成动画。该行为由 `FootExt::UpdateTiberiumEater`
（`Ext/Foot/Body.cpp:16-124`）实现，从 `FootClass_AI` 尾部调用
（`Ext/Techno/Hooks.cpp:42-47`，钩子 `0x4DA54E`）。该尾部的原生顺序为
`UpdateWarpInDelay`（VERA20K 中位于时间序章）、`UpdateTiberiumEater`、
`AmmoAutoConvertActions`，最后是 `HealthAutoConvertActions`。

## 键

| 键 | 类型 | 默认值 |
|---|---|---|
| `TiberiumEater.TransDelay=` | `Nullable<int>` 选择器 | 未设置（对象不存在） |
| `TiberiumEater.CashMultiplier=` | `Valueable<float>` | `1.0` |
| `TiberiumEater.AmountPerCell=` | `Valueable<int>` | `0` |
| `TiberiumEater.Cell0=`、`Cell1`…… | `Nullable<Vector2D<int>>` 列表 | 一个 `(0,0)` 地块 |
| `TiberiumEater.Display=` | `Valueable<bool>` | `yes` |
| `TiberiumEater.Display.Houses=` | `Valueable<AffectedHouse>` | `all` |
| `TiberiumEater.Display.Offset=` | `Valueable<Point2D>` | `0,0` |
| `TiberiumEater.Anims=` | `ValueableVector<AnimTypeClass*>` | 空 |
| `TiberiumEater.Anims.Tiberium0=`……`Tiberium3=` | `NullableVector<AnimTypeClass*>` | 未设置 |
| `TiberiumEater.AnimMove=` | `Valueable<bool>` | `yes` |
| `TiberiumEater.UnderEMP=` | `Valueable<bool>` | `no` |

`TechnoTypeExt::LoadFromINI`（`Ext/TechnoType/Body.cpp:1378-1392`）先在可选对象
之外读取可空的 `TransDelay`：缺省、空白、`<default>` 与 `none` 保持对象是否
存在不变；显式值 `>= 0` 在对象不存在时创建默认对象；显式值 `< 0` 销毁对象。
对象保留或被创建后，`TiberiumEaterTypeClass::LoadFromINI`
（`src/New/Type/Affiliated/TiberiumEaterTypeClass.cpp:3-47`）按 `Valueable`
语义读取其余键：缺省或无效读取保留当前值（新对象使用上面的默认值）。

- `Cells` 依次读取 `Cell0`、`Cell1`……直到当前向量长度之外的首个未设置索引。
  已设置的元素按 leptons 存为 `x * 256, y * 256`；`<default>`、空白、`none` 与
  `<none>` 读取为未设置并跳过已有槽位（保留原值）；末尾之外的未设置元素结束扫描。构造函数初始包含
  一个 `(0,0)` 元素。
- `Anims` 在键存在时替换列表。每个 `Anims.TiberiumN` 是可空向量：缺省时保留，
  `<default>` 清除（运行时回退到 `Anims`），其他文本存储新列表（可以为空）。
  解析列表时会丢弃未知动画名称。

VERA20K 在 `rules::phobos_tiberium_eater::PhobosTiberiumEaterState::apply_pass`
中读取这些键，并通过 `ObjectType::phobos_tiberium_eater` 暴露可选对象。

## 行为

- **门控与计时器。** 钩子要求 `rules.phobos()` 且类型带有可选对象。当
  `TransDelay != 0` 时，倒计时进行中直接提前返回；`TransDelay = 0` 时从不使用
  计时器。处于 limbo、停用或 EMP 状态下对象不吞噬；若倒计时正在进行且
  `UnderEMP=no`，则将剩余倒计时延后一帧（`StartTime++`）。`UnderEMP=yes` 忽略
  停用与 EMP 冻结，但不忽略 limbo。
- **地块扫描。** 对每个 `Cell%d` 偏移，步兵调用
  `TechnoExt::GetFLHAbsoluteCoords`（VERA 中为 `laser_trail_coordinate`），将
  结果映射到地块，跳过缺失地块或泰伯利亚含量为 0 的地块。`tiberiumAmount` 为
  截断后的 `contained / Value` 商；当 `AmountPerCell > 0` 时
  `amount = min(AmountPerCell, tiberiumAmount)`，否则等于 `tiberiumAmount`。
  随后通过原版泰伯利亚减少所有者扣除该地块的 `amount`。
- **资金。** 记入资金值为
  `round(amount * tiberiumValue * (CashMultiplier * (1 + NumOrePurifiers *
  PurifierBonus)))`，倍率使用单精度运算并采用四舍五入（0.5 远离零）；通过
  `TransactMoney` 发给所属方。即使舍入后的值为 0，成功吞噬仍会设置活动标志。
- **漂浮文字。** 当 `Display=yes` 且文字对本地玩家可见时，
  `FlyingStrings::AddMoneyString` 在地块世界坐标处以 `Z = max(object Z, cell Z)`、
  `TiberiumEater.Display.Houses` 与 `TiberiumEater.Display.Offset` 显示非零数值。模拟端发出携带所属方
  过滤、所有者、偏移与坐标的 `BountyText`；客户端 `FlyingCredits` 通道执行
  黑幕、所属方过滤与 Hidden 视觉角色检查。
- **动画。** 列表优先使用已设置的 `Anims.Tiberium<泰伯利亚索引>`，否则使用
  `Anims`；未解析的名称会被丢弃。空列表不生成动画。长度为 1 的列表选取
  元素 0，长度为 8 时按 `[facing]` 选取且不消耗 RNG，其中原生朝向为
  `raw = PrimaryFacing.Current().GetFacing<8>(); facing = raw >= 7 ? 0 : raw + 1`。
  其他长度只抽取一次 `ScenarioClass::Random.RandomRanged(0, count - 1)`。
  动画生成在 FLH 坐标，归属于吞噬者所有者；`AnimMove=yes` 时调用
  `SetOwnerObject`。
- **重启。** 扫描结束后，若 `active && TransDelay != 0`，则以 `TransDelay` 帧
  启动倒计时。

## VERA20K 中的归属

- `rules::phobos_tiberium_eater` 保存 `PhobosTiberiumEaterType` 与跨层
  `PhobosTiberiumEaterState`；`ObjectType::phobos_tiberium_eater` 暴露可选对象，
  Phobos 关闭时规则加载会清空它。
- `sim::phobos_tiberium_eater` 中的 `Simulation::phobos_update_tiberium_eater`
  在 `Simulation::object_ai_visit_one_with_effects` 中于 `techno_ai_shell`
  之后运行（要求 Phobos 开启且类别不是 Structure），位于弹药与血量自动转换
  分支之前。
- `Seldom::tiberium_eater_timer` 在实体存档中保存倒计时，仅在非默认时折叠进
  世界哈希。存档布局 `0xB5A1_0EB6` 追加 `ProcessedType::phobos_tiberium_eater`、
  `Seldom::phobos_last_weapon_type`、`Seldom::phobos_drop_crate`、
  `Seldom::phobos_drop_crate_type`（两者填充 `-1`）与
  `Seldom::tiberium_eater_timer`（填充未启动计时器）；旧存档迁移后可选对象未设置、
  无上一武器、掉箱覆盖未设置且计时器未启动。合并布局 `0xEA5A_0CDF` 同时位于
  此 Writer 与 Phobos 弹头 Writer 之后；当前合并布局 `0xBF13_C35D` 再将它与
  上游桥梁及甲板指令布局合并。
- 规则摘要部分 `phobos-tiberium-eater-v1` 追加在当前布局 `0xBF13_C35D` 的
  `LATER_PARTS` 末尾，覆盖 `TiberiumEater.*` 键，并在 Phobos 生效时折叠每个
  携带可选对象的类型。
- 回归测试：`rules::phobos_tiberium_eater_tests`（字段读取、创建/销毁状态、
  多层传递、地块增长与动画列表）与 `sim::phobos_tiberium_eater::tests`
  （资金、文字、动画选取与 RNG、计时器与冻结、矿精炼器加成、门控与 AI 访问
  钩子）。
