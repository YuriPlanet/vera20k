# 晋升动画与乘员晋升 (`Promote.*`)

Phobos 允许类型按等级指定晋升时播放的动画，覆盖全局 `[AudioVisual]` 列表；
并允许带 `Spawns=` 的母体把槽位中的子单位提升到自身的经验等级。

```ini
[General]
Promote.IncludeSpawns=false             ; Valueable<bool>

[AudioVisual]
Promote.VeteranAnimation=               ; ValueableVector<AnimTypeClass*>
Promote.EliteAnimation=                 ; ValueableVector<AnimTypeClass*>

[SOMETECHNO]
Promote.IncludeSpawns=                  ; Nullable<bool>，未设置时回退到 [General]
Promote.VeteranAnimation=               ; ValueableVector<AnimTypeClass*>
Promote.EliteAnimation=                 ; ValueableVector<AnimTypeClass*>
```

## 原生依据与钩子

| 地址 | 钩子 | 行为 |
| --- | --- | --- |
| `0x6FA07A` | `TechnoClass_AI_PromoteAnim` | 替换晋升块中的 `GetRemainingLevel` 调用并从 `0x6FA07F` 继续，因此每次采样到等级变化都会运行——在原生音效和精英闪光分支之前（`Ext/Techno/Hooks.cpp:158-170`）。 |
| `0x6B7282` | `SpawnManagerClass_AI_PromoteSpawns` | 在更新计时器重置之后、槽位遍历之前：当母体类型的 `Promote.IncludeSpawns.Get([General])` 为真时，每个经验低于母体的槽位子单位执行 `Veterancy.Add(owner - child)`（`Ext/Techno/Hooks.Misc.cpp:216-238`）。 |

`TechnoExt::ShowPromoteAnim`（`Ext/Techno/Body.Visuals.cpp:863-874`）选择对应
等级的列表——类型自身列表非空时用它，否则用该等级的 `[AudioVisual]` 列表——
并在能解析到已声明的动画类型（`[Animations]` 列表）名称的条目中随机播放一个
`AnimExt::CreateRandomAnim`，以该对象为 owner-object、其所属方为 owner。

`GetRemainingLevel` 的编码为 `0` 精英、`1` 老兵、`2` 新兵。钩子只判断
`== Veteran`，所以 `else if` 会在所有其他等级触发**精英**列表，包括降回新兵。
只要采样等级与缓存不同且缓存已有采样值，钩子就会运行——首次采样不触发，
等级未变化也不触发。

`Veterancy.Add(owner - child)` 的差值与加法在 gamemd 的 53 位 x87 舍入模式下
运行，结果按 `[General] VeteranCap` 截断，再窄化为 `f32` 存储。子单位的等级
缓存不变，下一次 `TechnoClass::AI` 访问会通过普通音效/闪光路径宣布晋升。

## VERA20K 中的归属

- `rules::phobos_promote::PhobosPromoteGlobals` 保存 `[General]
  Promote.IncludeSpawns` 和两个 `[AudioVisual]` 列表，由
  `RuleSet::phobos_promote_globals` 持有。`ObjectType` 保存三个类型字段
  `phobos_promote_include_spawns`、`phobos_promote_veteran_animation` 和
  `phobos_promote_elite_animation`。
- `sim::world::techno_ai::common_body::veterancy_promotion_step` 是等级跨越
  的归属点；`show_promote_anim` 解析类型/全局等级列表，使用
  `anim_class::pick_random_anim_type` 抽取已解析名称，并通过
  `Simulation::spawn_owned_anim` 在 `object_get_coords` 处生成动画。
- `sim::spawn_manager_state::ai` 在重置更新计时器后调用
  `SpawnHost::promote_spawned_ranks`；`WorldSpawn` 基于管理器槽位和
  `Veterancy::promote_toward` 实现它。
- 规则摘要部分 `phobos-promote-v1` 覆盖三个键，在 Phobos 生效且取值偏离默认值
  时折叠全局与各类型覆盖。
- 测试位于 `sim::world::techno_ai::promotion_sound_tests` 和
  `sim::spawn_manager_tests`。

## 保留的 Phobos 特性

- 类型动画列表按等级替换全局列表；类型键为空或缺失时保留该等级的全局列表。
- 老兵列表只在 `Rank::Veteran` 播放；精英列表是其余分支，包括降到新兵以及老兵
  列表为空时的老兵跨越。源码中 `Promote.EliteAnimation` 不会回退到
  `Promote.VeteranAnimation`。
- `Promote.IncludeSpawns` 在类型上是 `Nullable`，全局是无未设置状态的
  `Valueable`；类型 `no` 可以覆盖全局 `yes`。
- 乘员提升只在管理器的 AI 节奏上运行（经过计时门之后），并非每帧运行；它作用
  于所有持有单位的槽位，不区分槽位状态。

## 残留差异

- **`GetCenterCoords` 中心高度。** 动画生成在 `GetCoords`
  （`object_get_coords`）而不是原生的中心高度点。触发条件：任何晋升动画；
  影响：少量 Z 偏移；仅视觉。
- **Ares 构建。** 此处记录的 Phobos 钩子是非 Ares 分支；Ares 接管晋升步骤
  （`Simulation::update_ares_veterancy`），所以 Ares 生效的游戏不会执行该动画
  钩子。触发条件：启用 Ares 且设置了这些键；影响：不播放晋升动画；仅视觉。
