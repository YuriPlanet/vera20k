# 出售 EVA 语音（`EVA.Sold`）与逐类型 `SellSound`

Phobos 允许用被出售类型的 `EVA.Sold` 替换原版出售语音，并用其 `SellSound`
替换原版出售音效。步兵分支钩住 `FootClass_Sell @ 0x4D9F7B`
（`Ext/Building/Hooks.Selling.cpp:18-21`），在 `IsControlledByCurrentPlayer`
下作用于单位或飞机；建筑分支钩住
`BuildingClass_Mi_Selling_EVASold_UndeploysInto @ 0x449CC1`（`:63-79`），
在 `IsOwnedByCurrentPlayer` 且 `(!ArchiveTarget || !UndeploysInto)` 时替换
原版 `EVA_StructureSold`（因此直接卖掉而不是重新展开的基地车工厂也会播报）。
建筑阶段一音效钩子 `BuildingClass_Mi_Selling_PlaySellSound @ 0x44A7CF`
（`:81-94`）用类型 `SellSound` 替换原版出售音效。升级件退款分支的
`BuildingClass_Mi_Selling_EVASold_Plug @ 0x44AB22`（`:104-120`）会把每次弹出
升级件访问的原版 `VoxClass::PlayEVA(EVA_StructureSold)` 无条件跳过（其替换
语音处于未编译分支）；只有最终主建筑在 `0x449CC1` 的出售会播报一次。

```ini
[SOMETECHNO]
EVA.Sold=      ; NullableIdx<VoxClass>，[DialogList] 中的事件名
SellSound=     ; NullableIdx<VocClass>，[SoundList] 中的音效名
```

## 行为

- **缺省键。** `EVA.Sold` 播放原版语音：被出售步兵为 `EVA_UnitSold`，被出售
  建筑为 `EVA_StructureSold`。`SellSound` 回退到 `[AudioVisual] SellSound=`。
- **命名音效/语音。** `EVA.Sold` 针对固定 EVA 目录、`SellSound` 针对固定音效
  目录做不区分大小写的解析，并保存目录中的拼写；解析结果替换原版提示。
  `SellSound` 通过 `VocClass::PlayAt` 在被出售对象的位置播放；Phobos 关闭时
  步兵出售保留原版全局音效。
- **未知名称。** 目录中不存在的名称属于原生解析失败，按每个 rules pass 保留
  字段之前的状态：此前没有层设置时保持未设置（原版语音/全局回退），后续
  map/模式层写入未知名称时保留前面层已解析的有效值。
- **显式静音。** `none` 与 `<none>` 符合原生 `INIClass::IsBlank`，存入 `-1`
  并静音该提示；保留投影中的“存在但为空”同样存入 `-1`。若 `[DialogList]`/
  `[SoundList]` 确实注册了名为 `none` 的条目，因为 `FindIndex` 先于
  `IsBlank`，会解析为该条目。gamemd 的文本解析器会丢弃 `Key=`，所以文件中
  手写的空行通常等同于缺省键并保留原版提示。
- **本地所属方。** 步兵语音与步兵出售音效只为所属方的人类玩家发出（出售
  调用点的 `HouseClass::IsHumanPlayer @ 0x0050B6F0`）；应用层对建筑语音和
  类型自定义步兵语音施加相同的本地所属方测试。其他所属方出售时保持静音。
- **升级件退款访问。** Phobos 生效时，弹出建筑升级件并退款的访问既不发原版
  也不发自定义出售 EVA 语音；最终主建筑出售仍播报一次。
- **Phobos 开关。** 任一键本身即可启用 Phobos。`[General] Phobos=no`（或
  玩家 Phobos 设置关闭）会清空两个字段，恢复原版提示。

## VERA20K 中的归属

- `rules::object_type` 的 `ObjectType::phobos_eva_sold` 保存未设置、显式静音
  或作者填写的名称；`rules::ini_value` 的 `IniSection::read_string_presence`
  读取仅构建规则时的原始拼写。
- `rules::sound_ini` 的 `EvaRegistry::read_phobos_nullable_reference` 按原生
  `NullableIdx<VoxClass>::Read` 语义逐个投影 rules pass 折叠：先查目录，再由
  `IsBlank`（`none`/`<none>`）存入 `-1`，未知名称保留前一层状态。
  `rules::ruleset::loading` 的 `RuleSet::bind_type_eva_references` 在类型读取
  完成且 Phobos 生效时绑定每个类型的值。
- `rules::phobos_techno_extras` 的 `PhobosTechnoExtras::sell_sound` 保存原始
  `SellSound` 拼写；`RuleSet::bind_type_sound_references` 用同样的可空与分层
  语义针对 `SoundRegistry` 解析它，`ObjectType::phobos_sell_sound` 暴露给
  出售路径。
- `sim::production::production_sell::foot_on_sold` 对命名的步兵语音发出
  `SimSoundEvent::HouseEvaNamed { owner, event }`，对显式静音不发出事件，
  未设置时保留 `SimSoundEvent::HouseEva` 与 `EVA_UnitSold`。Phobos 生效时在
  步兵位置以类型 `SellSound` 或全局回退发出 `SimSoundEvent::VocAt`（显式
  `none` 静音）；Phobos 关闭时保留 `SimSoundEvent::WallSold`。
- `sim::production::production_sell::sale_sounds` 在建筑位置选择类型
  `SellSound`（或全局回退，显式 `none` 静音）。`sell_stage_zero` 在 Phobos
  生效时抑制升级件退款的 `SimSoundEvent::StructureSold`，`sell_complete`
  在 `!undeploys || (rules.phobos() && entity.archive_target().is_none())`
  时发出 `StructureSold`。
- `app::match_runtime::sound_dispatch` 对 `SimSoundEvent::StructureSold` 解析
  被出售建筑的 `EVA.Sold`：有替换语音时转发替换语音，显式静音时同时跳过
  HUD 文本与语音，否则使用 `EVA_StructureSold`；其 `HouseEvaNamed` 分支在
  EVA 音频门控下为本地所属方转发类型自定义步兵语音。
- 规则摘要部分 `phobos-eva-sold-v1` 覆盖 `EVA.Sold`，
  `phobos-sell-sound-v1`（追加在 `LATER_PARTS` 末尾）覆盖 `SellSound`；两者
  都在 Phobos 生效时折叠偏离未设置默认值的类型值。
- 回归测试位于 `rules::phobos_eva_sold_tests`、
  `rules::phobos_techno_extras_tests`、
  `sim::production::production_sell::unit_sale_tests`、
  `sim::production::production_sell::considered_vehicle_sale_sound_tests`、
  `sim::production::building_upgrade_sale_tests` 与
  `app::match_runtime::sound_dispatch::tests`。

## 独立 RuleSet 构建器

- **直接调用 `RuleSet::from_ini`。** 测试或工具若直接从 INI 构建 `RuleSet`
  而未调用 `bind_type_audio_references` 步骤，会保留作者填写的 `EVA.Sold`
  与 `SellSound` 拼写，而不做目录规范化、未知名称剔除或 `none`/目录优先级
  处理。正式加载始终运行绑定，检查这些情况的测试会显式调用绑定；这是独立
  构建器的 API 边界，不是游戏内路径。
