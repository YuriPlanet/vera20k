---
layout: default
title: "可选的Ares动画和粒子扩展"
lang: zh-CN
---

# 可选的Ares动画和粒子扩展 <a id="optional-ares-anim-and-particle-extensions"></a>

[English](../ares-anim-particles.md) · **简体中文** · [Deutsch](../de/ares-anim-particles.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


本页涵盖了 Ares 3.0 的 AnimTypeExt (`Ext/AnimType`)、ParticleTypeExt (`Ext/ParticleType`) 和 ParticleSystemExt (`Ext/ParticleSystem`)，每个版本在游戏玩 Ares ([Ares](ares.md)) 时都会运行。 AnimType 键由 `AnimTypeExt::LoadFromINIFile`（`1000A4B0`、`1000A760` 处 `0x4287DC`/`0x4287E9`）在原始主体之后从动画的 ART 部分读取；来自其规则部分的 ParticleType 键（`100291A0`，在 `0x645405` 处挂钩 `10029230`）。没有Ares的游戏不会使用它们。

重点测试：`sim::ares_anim_type_tests`、`sim::particles::ares_gas_tests`、`sim::particles::ares_system::tests`。

在规则 `[WeaponTypes]` 列表中声明仅限动画的武器。 Ares 在类型主体（`0x679A15`、`1002B2FF..1002B34D`）之前注册该列表，因此动画的 `Weapon=` 查找可以在该规则传递上解析它们。未注册的名称保留以前的引用，`none` 会清除它。这包括其武器具有零伤害弹头的治疗光环。请参阅[Ares animation documentation](https://ares-developers.github.io/Ares-docs/new/animations.html)。

|钥匙或挂钩| Ares.dll |读者/行为 |状态 |
| --- | --- | --- | --- |
| `MakeInfantryOwner` | `1000A4B0` | 有价值<OwnerHouseKind>，祈求者 | 较早移植（`art_data`、`destruction_effects`） |
| `Damage.Delay` | `1000A4B0`; hook `0x424538` `1000AFE0` | Valueable<int>, 0. Above zero with `Damage=` at least 1, the +0x188 count (seeded 1.0 by the constructor) rises by one a frame and the whole truncated Damage (times 5 on a terrain owner) lands when it reaches the delay, then restarts at 0. Otherwise the original fraction accumulates. The DLL's conversion (`100772B0`) truncates and gives `i32::MIN` out of range; a result below 1 or a no-effects anim delivers nothing | ported: `Simulation::anim_frame_damage` |
| `Weapon` | `1000A4B0` (Find, `1000A370`); hook `0x424538` | 有价值<WeaponTypeClass*>，仅查找，空。所传递的伤害会在动画的 GetCoords 处引爆武器的子弹（其弹头和明亮，无​​所有者，以动画的细胞为目标），而不是区域伤害：裸露的 `DetonateAtCoord` | ported: `AnimTypeReferences::weapon`, `ares_anim_weapon_detonation` |
| `SpawnsParticle.RangeMinimum`, `SpawnsParticle.RangeMaximum` | `1000A4B0` (`1000A5D0`); hook `0x425002` `1000AE40` | 有价值<Leptons>，每个0。要么非零：每个 NumParticles 粒子将来自 GetCoords 的 `abs(RandomRanged(min, max))` 轻子降落在其所占圆的 `RandomRanged(1, 0x7FFFFFFF)/0x7FFFFFFF` 处，保持动画在地板上方的高度 (`0x00578080`)；每个粒子绘制两个场景 | ported: `Simulation::ares_spawn_particles_around` (x87 arithmetic as the DLL; residual: CRT `cos`/`sin` are libm's, a last-ulp difference can move a particle by one lepton) |
| `CustomPalette` | `1000A4B0` (`10076160`); hooks `0x4232CE` `1000ACE0`, `0x468379` `1001A7B0` | 调色板文件，它的第一个 `~~~` 剧院扩展，按写入方式打开。不是单元格绘制的动画，没有自己的方案，并且既不设置 `IsVeins=` 也不设置`AltPalette=` 通过它绘制（`0x4231FB`、`0x4232AB`、`0x42312A`、`0x4232D8`）；一颗子弹，其图像命名为 AnimType，通过它来代替 PALETTE.PAL、AN​​IM.PAL 或发射者的方案（GetConvert `10019360`；不是 AnimType 的图像保留它们）。一个普通的皈依者：没有房子的颜色 | 移植：`AresCustomPalettes` in `prepare_sprite_atlas` |
| `0x4250C9`, `0x42511B`, `0x42513F` | `1000AD10` | 过期的 Flamer/Scorch 火焰：Flamer 动画会产生一到三个 SmallFire/LargeFire 动画（两次 RandomRanged(0,99) 掷骰）；离水/海滩/冰/岩石高度低于 10 的烧焦动画会使小火附着在其所有者身上 | residual: retail sets no `SmallFire=`/`LargeFire=` and no `Flamer=yes`, so the arms make nothing (the Flamer rolls still draw); needs `MapClass::GetRandomCoordsNear` |
| `0x4242CA` | `1000B210` | 低于 1 的 `TrailerSeperation=` 不会产生预告片（原始预告片除以它，因此在带符号的倍数上会产生负预告片） | 移植：`trailer_cadence_matches` 下 `rules.ares()` |
| ParticleType `DamageRange` | `100291A0`; hook `0x62C23D` `100297C0` | Valueable<double>, 0. Above zero a Gas particle collects the objects of every cell within `ceil(range)` in CellSpreadEnumerator order whose Location is within `range * 256` leptons (at most 0x100), then damages each still alive with the original distance, no attacker and the system's owner House | ported: `particles::gas::damage_in_range` |
| 粒子类型 `Palette` | 钩`0x62D015` `10029790` | 粒子通过其类型的调色板绘制 | 演示：未移植（下面的Ares烟雾记录也是通过 ANIM.PAL 绘制的） |

## 粒子系统扩展 <a id="particlesystemext"></a>

当 `HoldsWhat` 粒子类型没有 `UseLineTrail` 且没有 AlphaImage 艺术且行为类似于系统时，Ares 3.0 会模拟烟雾、火花或轨道炮系统本身（Ares 将低于 2 的粒子 `BehavesLike` 映射到 `value == 0`，因此持有没有 `BehavesLike` 类型的烟雾系统也算在内）。每个零售 Smoke、Spark 和 Railgun 系统均符合资格。这样的系统保留两个记录向量而不是 ParticleClass 子项，并按照 Ares 自己的顺序从同步的 Scenario 流中提取，因此记录是模拟状态：它们与系统 (`ParticleSystem::ares`) 一起保存并折叠到世界哈希中。所有者：`sim::particles::ares_system`。只要游戏的 Ares 开关 (`RuleSet::ares`) 打开，构造函数就会分配扩展，因此零售数据会保留库存粒子。

| 钩 | Ares.dll |行为 |状态 |
| --- | --- | --- | --- |
| `0x62DF05`（构造函数结束`0x0062DC50`） | `10028D10` -> `100267E0` | 从类型所持有的粒子中选取模式 | ported: `AresParticleSystemExt::for_system`, `Simulation::spawn_particle_system` |
| `0x62FD60`（AI入口，至其`ret``0x62FE43`） | `100290D0` -> `10026C70` | `UpdateSpark`、`UpdateRailgun` 或 `UpdateSmoke`，然后是库存生命周期计数，只有在其记录也消失后才退役已完成的系统 | ported: `system_ai::tick_particle_system`, `ares_system::update`; the stock tail `finish_system_visit` counts the records |
| `0x62E380`（SpawnParticle 条目，至`0x62E428`） | `100290B0` | 这样的系统不构造 ParticleClass | ported: `spawn::spawn_particle` |
| `0x62E2AD` in DrawIt `0x0062E280` | `10029050` | 一帧灯统计Spark/Railgun记录； `ParticleCap=0` 没有给出 | ported: `combat_lights::particle_system_light` |
| `0x6D9427` 空气层之后 | `10029100` -> `10026760` -> `10026430` | Draws every system's records in array order when Detail is above 0 and `RulesExt::DetailsCurrentlyEnabled`: points for sparks and railgun records (A and Z tests as the stock point), skipped on shroud under FogOfWar; the type's SHP frame `State` for smoke records | ported (client): `instances::particles::build_ares_particle_draws`, after every Air member |
| `0x62E26B`, `0x62FF20`, `0x630088`, `0x630090`, `0x6300F3` | `10028D30`, `10028E80`, `10028D70`, `10028EC0` | 释放、保存和加载扩展 | 移植：该领域下降并与其系统系列化 |
| `0x72590E` in `DispatchPointerExpiredCleanup` `0x007258D0` | `10028FD0` | 过期的粒子将从其自己的系统向量中删除，并跳过广播的其余部分 | 等效：只有其系统在 VERA 的侦听器索引中命名一个粒子，而跳过的侦听器（逻辑、战术、选择、炸弹、神风特攻队、盘式激光器）永远不会持有一个 |

更新（全部在场景流中，`RandomRanged(1, 0x7FFFFFFF)` 按 2^-31 缩放）：
- `UpdateSpark` `10028370`：当`SparkSpawnFrames`持续时，一抽在17..41内将光半径（`+0xF4`）走3；在其最后一帧上，或在`SpawnSparkPercentage`（再一次绘制）下，`RandomRanged(0, cap/2) + cap/2` 火花在系统中以`X/YVelocity`、`MinZVelocity + 0..ZVelocityRange`（三次绘制）、`MaxEC + 0..MaxEC` 生命周期（一次绘制）和起始颜色（仅在设置了两个 StartColors 时才绘制）开始。 `UpdateSparkMovement` `10028900` 从 Z 步中减去 `Gravity` 两次，并消除其新单元地板下方、桥面上方或建筑物（不是 IsStrange）或 `Wall=` 覆盖层上 150 个轻子内的火花。接下来为每条记录绘制一种颜色 (`10026D30`)。
- `UpdateRailgun` `10026E70`：在第一帧上，`(int)(ParticlesPerCoord * distance)` 记录从目标到系统的螺旋，每个都有七次绘制和 `MaxEC + 0..9` 寿命（以及彩色绘制），加上库存激光器；每条记录每帧一次速度绘制和一次颜色绘制。
- `UpdateSmoke` `10027950`：位于构造函数偏移处的任何所有者对象之后；在奇数帧上，每条记录都需要四分之一的漂移抽签（命中时还会有两次抽签）；带有 `NextParticle` 的死亡记录变为两条（终身、淡出和两次分散抽奖）；每个 `(int)SpawnFrames` 帧都会生成一条记录（两次偏移绘制和一次生命周期绘制）； `SpawnFrames` 增长`Slowdown` 直至`SpawnCutoff`。

残差：
- `UseLineTrail=`（ARTMD.INI，粒子图像的部分）不会读取粒子类型并计为 false。触发器：将其设置在粒子图像上的mod；效果：该系统运行 Ares 的模拟而不是 ParticleClass；没有任何零售形象可以做到这一点。
- VERA 没有保留 `LaserFenceFrame` (`+0x618`)，因此 Spark 将 `LaserFence=yes` 大楼算作在线部分； VERA 尚未建造任何围栏部分。
- 本机分裂陷阱（零 `SpawnFrames` 周期、零 StateAI 周期）在 VERA 中不会产生或推进任何内容；单元 VERA 无法评估的火花或烟雾记录（斜率类型高于 20）消失。
- 演示：烟雾记录是通过ANIM.PAL绘制的，不是类型的Ares`Palette=`；跳过颜色索引没有下一个列表条目的点（Ares 读取列表后面的内容）； Detail 查询在整个 Display 遍历之后运行，而不是在 Air 层和 Top 层之间运行。
- 一个库存的 ParticleClass 火花（一个 Ares 留下）仍然用库存列表来回答墙壁，而不是 Ares 的 `Wall=` 钩 `0x480534` (`particles::spark`)。
