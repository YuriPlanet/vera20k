# 出售 EVA 语音（`EVA.Sold`）

Phobos 允许用被出售类型的 `EVA.Sold` 替换原版出售语音。步兵分支钩住
`FootClass_Sell @ 0x4D9F7B`（`Ext/Building/Hooks.Selling.cpp:18-21`），在
`IsControlledByCurrentPlayer` 下作用于单位或飞机；建筑分支钩住
`BuildingClass_Mi_Selling_EVASold_UndeploysInto @ 0x449CC1`（`:73-79`），
在 `IsOwnedByCurrentPlayer` 下作用于不展开的建筑，替换原版
`EVA_StructureSold`。

```ini
[SOMETECHNO]
EVA.Sold=      ; NullableIdx<VoxClass>，[DialogList] 中的事件名
```

## 行为

- **缺省键。** 播放原版语音：被出售步兵为 `EVA_UnitSold`，被出售建筑为
  `EVA_StructureSold`。
- **命名语音。** 名称针对固定 EVA 目录进行不区分大小写的解析，并保存目录中
  的拼写；解析得到的 `[DialogList]` 标识替换原版语音。
- **未知名称。** 目录中不存在的名称保持字段未设置，因此播放原版语音。
- **显式静音。** 保留的“存在但为空”的值存入原生 `-1`，使该语音静音。
  gamemd 的文本解析器会丢弃 `Key=`，所以文件中手写的空行通常等同于缺省键
  并保留原版语音；显式静音分支用于保留空值的投影数据。
- **本地所属方。** 步兵语音只为所属方的人类玩家发出（出售调用点的
  `HouseClass::IsHumanPlayer @ 0x0050B6F0`）；应用层对建筑语音和类型自定义
  步兵语音施加相同的本地所属方测试。其他所属方出售时保持静音。
- **Phobos 开关。** 该键本身即可启用 Phobos。`[General] Phobos=no`（或玩家
  Phobos 设置关闭）会清空该字段，恢复原版语音。

## VERA20K 中的归属

- `rules::object_type` 的 `ObjectType::phobos_eva_sold` 保存未设置、显式静音
  或作者填写的名称；`rules::ini_value` 的 `IniSection::read_string_presence`
  在保留投影保存空值时仍能区分“存在但为空”。
- `rules::sound_ini` 的 `EvaRegistry::read_phobos_nullable_reference` 将存在值
  解析到 `[DialogList]`；`rules::ruleset::loading` 的
  `RuleSet::bind_type_eva_references` 在类型读取完成且 Phobos 生效时绑定每个
  类型的值。
- `sim::production::production_sell::foot_on_sold` 对命名的步兵语音发出
  `SimSoundEvent::HouseEvaNamed { owner, event }`，对显式静音不发出事件，
  未设置时保留 `SimSoundEvent::HouseEva` 与 `EVA_UnitSold`。
- `app::match_runtime::sound_dispatch` 对 `SimSoundEvent::StructureSold` 解析
  被出售建筑的 `EVA.Sold`：有替换语音时转发替换语音，显式静音时同时跳过
  HUD 文本与语音，否则使用 `EVA_StructureSold`；其 `HouseEvaNamed` 分支在
  EVA 音频门控下为本地所属方转发类型自定义步兵语音。
- 规则摘要部分 `phobos-eva-sold-v1` 覆盖 `EVA.Sold`，并在 Phobos 生效时折叠
  偏离未设置默认值的类型值。
- 回归测试位于 `rules::phobos_eva_sold_tests`、
  `sim::production::production_sell::unit_sale_tests` 与
  `app::match_runtime::sound_dispatch::tests`。

## 独立 RuleSet 构建器

- **直接调用 `RuleSet::from_ini`。** 测试或工具若直接从 INI 构建 `RuleSet`
  而未调用 `bind_type_audio_references` 步骤，会保留作者填写的 `EVA.Sold`
  名称，而不做目录规范化或未知名称剔除。正式加载始终运行绑定，检查未知名称
  的测试会显式调用它；这是独立构建器的 API 边界，不是游戏内路径。
