# 单位创建语音（`VoiceCreated`）

工厂产出的单位可以播放的 `NullableIdx<VoxClass>` 语音，以及用该语音替代原版
EVA“单位就绪”提示的全局开关。

## 键

| 键 | 类型 | 默认值 |
|---|---|---|
| `VoiceCreated=` | `NullableIdx<VoxClass>` | 未设置 |
| `[AudioVisual] IsVoiceCreatedGlobal=` | `Valueable<bool>` | `no` |

读取位置：`TechnoTypeExt::LoadFromINI`（`Ext/TechnoType/Body.cpp:853`），声明
`Ext/TechnoType/Body.h:119`，构造函数 `Body.h:602`。VERA 在
`src/rules/phobos_techno_extras.rs` 读取 `VoiceCreated=`（归属
`ObjectType::phobos_techno_extras.voice_created`），在 `RuleSet::phobos_globals`
读取 `IsVoiceCreatedGlobal=`（`Ext/Rules/Body.cpp:306`，构造函数
`Ext/Rules/Body.h:738`）。

`PhobosTechnoExtras::voice_created` 保存 `Option<Option<String>>`：`None`
未设置，`Some(None)` 为原生 `-1`（存在的空值、`none` 或 `<none>`），
`Some(Some(name))` 为已解析的音效 id。类型读取器运行后，
`RuleSet::bind_type_sound_references` 通过
`SoundRegistry::read_phobos_nullable_reference` 在固定音效目录中解析名称，
重放所有投影规则遍；未知名称保留上一遍的状态。

## 行为

两处钩子位于 `HouseClass::UnitFromFactory`（`Ext/House/Hooks.UnitFromFactory.cpp`）：

```cpp
// 0x4FB63A, replacing VoxClass::Play(EVA_UnitReady)
if (!RulesExt::Global()->IsVoiceCreatedGlobal.Get())
    VoxClass::Play(GameStrings::EVA_UnitReady);

// 0x4FB64B
if (pThisTechno->Owner->IsControlledByCurrentPlayer() && pThisTechnoType->VoiceCreated.isset())
{
    if (RulesExt::Global()->IsVoiceCreatedGlobal.Get())
        pThisTechno->QueueVoice(pThisTechnoType->VoiceCreated);
    else
        VocClass::PlayAt(pThisTechnoType->VoiceCreated, pThisTechno->Location);
}
```

- **无条件抑制 EVA。** `IsVoiceCreatedGlobal=yes` 时，即使产出类型没有填写
  `VoiceCreated=`，也会抑制原版 `EVA_UnitReady`；雷达接受仍先执行。
- **产出对象语音。** 开关开启时，人类所属方的产出对象会在自身上排队
  `VoiceCreated=`（锁定语音）；开关关闭时则在对象位置按所属方播放定位语音。
- **本地当前玩家。** 只有所属方通过生产钩子处的
  `HouseClass::IsControlledByCurrentPlayer @ 0x0050B6F0` 时才播放语音：在遭遇战或
  联机模式中只有本地当前玩家的所属方满足；战役模式接受 `IsHumanPlayer` 或
  `PlayerControl`。电脑所属方和其他人类所属方保持静音。
- **空值或显式静音。** 存在的空 `VoiceCreated=`、`none` 或 `<none>` 保存原生
  `-1`（`Some(None)`）；`isset()` 为真，但 `QueueVoice(-1)` 与 `PlayAt(-1)`
  都不可听。VERA 对 `Some(None)` 不发出声音事件，听感结果相同。

VERA 将钩子拆分到模拟层和应用层：

- `sim::production::production_placement::emit_voice_created` 在与
  `EVA_UnitReady` 请求相同的 `house_is_human_player` 门控（`0x0050B6F0`）下发出
  语音：`QueueVoice` 分支发出 `SimSoundEvent::UnitVoiceRequested`，否则发出
  `SimSoundEvent::VocAt`（定位 `VocClass::PlayAt`）。两个移动产出所有方都会调用
  它：`place_production_with_overlays` 与按工厂交付路径
  （`sim::production::per_factory`）。
- `app::match_runtime::sound_dispatch` 的 `SimSoundEvent::UnitComplete` 分支在
  雷达接受之后检查 `IsVoiceCreatedGlobal`，开启时跳过 `EVA_UnitReady` 请求及其
  无障碍文本行。
- 规则摘要部分 `phobos-voice-created-v1` 覆盖 `IsVoiceCreatedGlobal` 和
  `VoiceCreated`，在 Phobos 生效时折叠开关及偏离默认值的类型字段。

## VERA20K 中的归属

- `src/rules/phobos_techno_extras.rs`：`PhobosTechnoExtras::from_section`
  把 `VoiceCreated=` 读取为原始拼写/存在状态；`src/rules/sound_ini.rs`
  （`read_phobos_nullable_reference`）与 `src/rules/ruleset/loading.rs`
  （`bind_type_sound_references`）在类型读取器运行后按固定音效目录解析它。
- `src/rules/object_type.rs` 与 `src/rules/object_type/reader.rs`：
  `ObjectType::phobos_techno_extras` 保存类型值；加载时 `!phobos` 分支清空它。
- `src/rules/phobos_globals.rs`：`PhobosGlobals::is_voice_created_global` 读取
  `[AudioVisual] IsVoiceCreatedGlobal=`；`!phobos` 分支与
  `rules_digest_default` 会重置它。
- `src/sim/production/production_placement.rs` 与
  `src/sim/production/per_factory.rs`：完成的移动对象发出语音。
- `src/app/match_runtime/sound_dispatch.rs`：`UnitComplete` 抑制与
  `UnitVoiceRequested` 转发。

## 测试

- `src/rules/phobos_techno_extras_tests.rs`——读取、空值/显式 `none` 状态、
  目录绑定、开关、摘要与主开关关闭控制。
- `sim::production::placement_tests`——移动 `Place_Production` 产出语音的两条全局
  分支、未设置键和当前玩家门控。
- `sim::production::per_factory::tests`——按工厂交付路径产出语音。
- `app::match_runtime::sound_dispatch::tests`——`EVA_UnitReady` 抑制与雷达顺序。
