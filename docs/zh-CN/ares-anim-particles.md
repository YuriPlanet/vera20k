---
layout: default
title: "可选的 Ares 动画与粒子扩展"
lang: zh-CN
---

# 可选的 Ares 动画与粒子扩展

本页涵盖 Ares 3.0 的 `AnimTypeExt`（`Ext/AnimType`）、`ParticleTypeExt`（`Ext/ParticleType`）与 `ParticleSystemExt`（`Ext/ParticleSystem`）；对局按 Ares 运行时（[Ares](ares.md)），每个构建都会运行这些。AnimType 的键由 `AnimTypeExt::LoadFromINIFile`（`1000A4B0`，钩子 `1000A760`，位于 `0x4287DC`/`0x4287E9`）在原版主体之后从动画的 ART 段读取；ParticleType 的键从它的规则段读取（`100291A0`，钩子 `10029230`，位于 `0x645405`）。不运行 Ares 的对局一个都不会用到。

相关测试：`sim::ares_anim_type_tests`、`sim::particles::ares_gas_tests`、`sim::particles::ares_system::tests`。

仅用于动画的武器要在规则 `[WeaponTypes]` 列表里声明。Ares 在类型主体之前注册该列表（`0x679A15`，`1002B2FF..1002B34D`），因此动画的 `Weapon=` 查找在同一趟规则里就能解析到它们。未注册的名字保留原有引用，`none` 清除它。零伤害弹头的治疗光环也属于这种情况。参见 [Ares 动画文档](https://ares-developers.github.io/Ares-docs/new/animations.html)。

| 键或钩子 | Ares.dll | 读取器 / 行为 | 处置 |
| --- | --- | --- | --- |
| `MakeInfantryOwner` | `1000A4B0` | `Valueable<OwnerHouseKind>`，Invoker | 早前已移植（`art_data`、`destruction_effects`） |
| `Damage.Delay` | `1000A4B0`；钩子 `0x424538` `1000AFE0` | `Valueable<int>`，默认 0。大于零且 `Damage=` 至少为 1 时，+0x188 计数（构造函数里播种为 1.0）每帧加一，到达延迟时整份截断后的 Damage（地形所有者再乘 5）落地，然后从 0 重新开始；否则按原版的比例逐帧累积。DLL 的转换（`100772B0`）会截断，越界给出 `i32::MIN`；结果低于 1 或动画无效果时不造成伤害 | 已移植：`Simulation::anim_frame_damage` |
| `Weapon` | `1000A4B0`（Find，`1000A370`）；钩子 `0x424538` | `Valueable<WeaponTypeClass*>`，仅 Find，空。造成的伤害会在动画的 GetCoords 处引爆该武器的一发子弹（用其弹头与 Bright，无所有者，目标为动画所在格子），而不是范围伤害：即裸的 `DetonateAtCoord` | 已移植：`AnimTypeReferences::weapon`、`ares_anim_weapon_detonation` |
| `SpawnsParticle.RangeMinimum`、`SpawnsParticle.RangeMaximum` | `1000A4B0`（`1000A5D0`）；钩子 `0x425002` `1000AE40` | 各为 `Valueable<Leptons>`，默认 0。任一非零时，`NumParticles` 个粒子各自落在距 GetCoords `abs(RandomRanged(min, max))` lepton 处，方位取它在圆周份额上的 `RandomRanged(1, 0x7FFFFFFF)/0x7FFFFFFF`，并保持动画离地的高度（`0x00578080`）；每个粒子两次 Scenario 抽取 | 已移植：`Simulation::ares_spawn_particles_around`（x87 算术与 DLL 一致；残留：CRT 的 `cos`/`sin` 用 libm，末位差异可能让粒子偏移 1 lepton） |
| `CustomPalette` | `1000A4B0`（`10076160`）；钩子 `0x4232CE` `1000ACE0`、`0x468379` `1001A7B0` | 调色板文件，其中第一个 `~~~` 替换为地形扩展名，按写出的名字打开。不是逐格绘制、没有自身方案、也没有设置 `IsVeins=` 或 `AltPalette=` 的动画会用它绘制（`0x4231FB`、`0x4232AB`、`0x42312A`、`0x4232D8`）；子弹的 Image 指向该 AnimType 时，用它代替 PALETTE.PAL、ANIM.PAL 或发射者的方案（`GetConvert` `10019360`；Image 不是 AnimType 时仍用原来的）。纯转换：不带阵营颜色 | 已移植：`prepare_sprite_atlas` 中的 `CustomPalettes`（Ares 分支） |
| `0x4250C9`、`0x42511B`、`0x42513F` | `1000AD10` | 到期时的 Flamer/Scorch 火焰：Flamer 动画会生成一到三个 SmallFire/LargeFire 动画（两次 `RandomRanged(0,99)`）；高度低于 10 且位于水/海滩/冰/岩石上的 Scorch 动画会生成一个附着在其所有者身上的 SmallFire | 残留：原版没有设置 `SmallFire=`/`LargeFire=`，也没有 `Flamer=yes`，因此这些分支什么也不生成（Flamer 的抽取仍会发生）；需要 `MapClass::GetRandomCoordsNear` |
| `0x4242CA` | `1000B210` | `TrailerSeperation=` 低于 1 时不生成尾迹（原版用它做除数，因此负值会在带符号的倍数上生成） | 已移植：`rules.ares()` 下的 `trailer_cadence_matches` |
| ParticleType `DamageRange` | `100291A0`；钩子 `0x62C23D` `100297C0` | `Valueable<double>`，默认 0。大于零时，Gas 粒子按 CellSpreadEnumerator 顺序收集 `ceil(range)` 内所有格子的对象，其 Location 落在 `range * 256` lepton 内（最多 0x100 个），然后用原版距离、无攻击者、系统的所有者阵营逐个伤害仍存活的对象 | 已移植：`particles::gas::damage_in_range` |
| ParticleType `Palette` | 钩子 `0x62D015` `10029790` | 粒子用其类型的调色板绘制 | 表现层：未移植（下面 Ares 的烟雾记录也用 ANIM.PAL 绘制） |

## ParticleSystemExt

当 Ares 3.0 的 Smoke、Spark 或 Railgun 系统，其 `HoldsWhat` 粒子类型既没有 `UseLineTrail`、也没有 AlphaImage 美术，且行为与该系统相符时，Ares 会自己模拟它（Ares 把低于 2 的粒子 `BehavesLike` 映射为 `value == 0`，因此持有无 `BehavesLike` 类型的 Smoke 系统也算）。原版所有 Smoke、Spark 与 Railgun 系统都符合。这样的系统不再持有 ParticleClass 子对象，而是保留两个记录向量，并按 Ares 自己的顺序从同步的 Scenario 流抽取，因此这些记录属于模拟状态：它们随系统一起存档（`ParticleSystem::ares`）并计入世界哈希。所有者：`sim::particles::ares_system`。只要对局的 Ares 开关（`RuleSet::ares`）打开，构造函数就会分配该扩展，因此原版数据仍用原版粒子。

| 钩子 | Ares.dll | 行为 | 处置 |
| --- | --- | --- | --- |
| `0x62DF05`（构造函数 `0x0062DC50` 末尾） | `10028D10` -> `100267E0` | 按类型所持有的粒子选择模式 | 已移植：`AresParticleSystemExt::for_system`、`Simulation::spawn_particle_system` |
| `0x62FD60`（AI 入口，至其 `ret` `0x62FE43`） | `100290D0` -> `10026C70` | `UpdateSpark`、`UpdateRailgun` 或 `UpdateSmoke`，然后走原版生命周期计数，只有记录也消失后才让已完成的系统退役 | 已移植：`system_ai::tick_particle_system`、`ares_system::update`；原版尾部 `finish_system_visit` 负责统计记录 |
| `0x62E380`（SpawnParticle 入口，至 `0x62E428`） | `100290B0` | 这类系统不构造 ParticleClass | 已移植：`spawn::spawn_particle` |
| `0x62E2AD`，在 `DrawIt` `0x0062E280` 内 | `10029050` | 单帧光照统计 Spark/Railgun 记录；`ParticleCap=0` 时不给光 | 已移植：`combat_lights::particle_system_light` |
| `0x6D9427`，Air 层之后 | `10029100` -> `10026760` -> `10026430` | Detail 大于 0 且 `RulesExt::DetailsCurrentlyEnabled` 时，按数组顺序绘制每个系统的记录：火花与轨道炮记录画点（A、Z 测试同原版点），FogOfWar 下被黑幕遮住则跳过；烟雾记录画该类型 SHP 的 `State` 帧 | 已移植（客户端）：`instances::particles::build_ares_particle_draws`，位于所有 Air 成员之后 |
| `0x62E26B`、`0x62FF20`、`0x630088`、`0x630090`、`0x6300F3` | `10028D30`、`10028E80`、`10028D70`、`10028EC0` | 释放、保存与加载该扩展 | 已移植：字段随其系统一起丢弃与序列化 |
| `0x72590E`，在 `DispatchPointerExpiredCleanup` `0x007258D0` 内 | `10028FD0` | 到期粒子会从它自己系统的向量中移除，并跳过广播的其余部分 | 等价：VERA 的监听器索引里只有它自己的系统会命名该粒子，而被跳过的监听器（Logic、Tactical、选择、炸弹、神风、盘状激光）从不持有它 |

各更新（都在 Scenario 流上，`RandomRanged(1, 0x7FFFFFFF)` 乘以 2^-31）：

- `UpdateSpark` `10028370`：`SparkSpawnFrames` 持续期间，每次抽取把光照半径（`+0xF4`）在 17..41 内移动 3；在最后一帧、或命中 `SpawnSparkPercentage`（再多一次抽取）时，以系统为起点生成 `RandomRanged(0, cap/2) + cap/2` 个火花，带 `X/YVelocity`、`MinZVelocity + 0..ZVelocityRange`（三次抽取）、`MaxEC + 0..MaxEC` 寿命（一次抽取）与起始颜色（仅当两个 StartColors 都设置时抽取一次）。`UpdateSparkMovement` `10028900` 从 Z 步长里两次减去 `Gravity`，并让火花在其新格子地面以下、穿过桥面、或在建筑（非 IsStrange）或 `Wall=` 覆盖物 150 lepton 内时消亡。随后每条记录一次颜色抽取（`10026D30`）。
- `UpdateRailgun` `10026E70`：第一帧按 `(int)(ParticlesPerCoord * distance)` 条记录，沿目标到系统的螺旋排布，每条七次抽取与 `MaxEC + 0..9` 的寿命（外加颜色抽取），并生成原版激光；此后每帧每条记录一次速度抽取与一次颜色抽取。
- `UpdateSmoke` `10027950`：以构造时的偏移跟随任意所有者对象；奇数帧时每条记录做一次 1/4 概率的漂移抽取（命中时再多两次）；带 `NextParticle` 的死亡记录会变成两条（寿命、淡出与两次散布抽取）；每 `(int)SpawnFrames` 帧生成一条记录（两次偏移抽取与一次寿命抽取）；`SpawnFrames` 按 `Slowdown` 增长，直到 `SpawnCutoff`。

残留：

- `UseLineTrail=`（ARTMD.INI，粒子图像所在段）不会为粒子类型读取，一律按 false 计。触发条件：模组在粒子图像上设置它；影响：该系统改跑 Ares 的模拟而不是 ParticleClass；没有任何原版图像设置它。
- VERA 不保留 `LaserFenceFrame`（`+0x618`），因此火花会把 `LaserFence=yes` 的建筑当作已通电段；VERA 目前还不会建造围栏段。
- 原生的除法陷阱（`SpawnFrames` 周期为零、StateAI 周期为零）在 VERA 里不生成也不推进任何东西；VERA 无法判定所在格子的火花或烟雾记录（坡度类型高于 20）会消亡。
- 表现层：烟雾记录用 ANIM.PAL 绘制，而不是类型的 Ares `Palette=`；颜色索引没有下一个列表项的点会被跳过（Ares 会读过列表末尾）；Detail 查询在整趟 Display 遍历之后运行，而不是在 Air 与 Top 层之间。
- 原版 ParticleClass 火花（Ares 不会接管的那种）仍用原版列表回应墙壁，而不是 Ares 的 `Wall=` 钩子 `0x480534`（`particles::spark`）。
