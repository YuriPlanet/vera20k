---
layout: default
title: "可选的Ares动画和粒子扩展"
lang: zh-CN
---

# 可选的Ares动画和粒子扩展 <a id="optional-ares-anim-and-particle-extensions"></a>

[English](../ares-anim-particles.md) · **简体中文** · [Deutsch](../de/ares-anim-particles.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


本页涵盖了 Ares 3.0 的 AnimTypeExt (`Ext/AnimType`)、ParticleTypeExt (`Ext/ParticleType`) 和 ParticleSystemExt (`Ext/ParticleSystem`)，每个版本在游戏玩 Ares ([Ares](ares.md)) 时都会运行。 AnimType 键由 `AnimTypeExt::LoadFromINIFile`（`1000A4B0`、`0x4287DC`/`0x4287E9` 处的钩子 `1000A760`）在原始主体之后从动画的 ART 部分读取；来自其规则部分的 ParticleType 键（`100291A0`，在 `0x645405` 处挂钩 `10029230`）。没有Ares的游戏不会使用它们。

重点测试：`sim::ares_anim_type_tests`、`sim::particles::ares_gas_tests`、`sim::particles::ares_system::tests`。

在规则`[WeaponTypes]`列表中声明仅限动画的武器。 Ares 在类型主体 (`0x679A15`、`1002B2FF..1002B34D`) 之前注册该列表，因此动画的 `Weapon=` 查找可以在该规则传递时解析它们。未注册的名称保留以前的引用，`none` 会清除它。这包括其武器具有零伤害弹头的治疗光环。请参阅[Ares animation documentation](https://ares-developers.github.io/Ares-docs/new/animations.html)。

|键或挂钩| Ares.dll |读者/行为 |状态 |
| --- | --- | --- | --- |
| `MakeInfantryOwner` | `1000A4B0` |值<OwnerHouseKind>，调用方|较早移植（`art_data`、`destruction_effects`）|
| `Damage.Delay` | `1000A4B0`；钩`0x424538` `1000AFE0` | Valueable<int>, 0。大于零，`Damage=` 至少为 1，+0x188 计数（由构造函数播种 1.0）每帧增加 1，并且整个截断的伤害（在地形所有者上乘以 5）在达到延迟时落地，然后从 0 重新开始。否则原始分数会累积。 DLL 的转换 (`100772B0`) 截断并给出`i32::MIN` 超出范围；结果低于 1 或无效果动画不会产生任何效果 |移植：`Simulation::anim_frame_damage` |
| `Weapon` | `1000A4B0`（查找，`1000A370`）；钩`0x424538` |值<WeaponTypeClass*>，仅查找，空。所传递的伤害会在动画的 GetCoords 处引爆武器的子弹（其弹头和明亮，无​​所有者，以动画的单元格为目标），而不是区域伤害：裸露的 `DetonateAtCoord` |移植：`AnimTypeReferences::weapon`、`ares_anim_weapon_detonation` |
| `SpawnsParticle.RangeMinimum`、`SpawnsParticle.RangeMaximum` | `1000A4B0` (`1000A5D0`);钩`0x425002` `1000AE40` |值<Leptons>，每个0。要么非零：每个 NumParticles 粒子将来自 GetCoords 的 `abs(RandomRanged(min, max))` lepton降落在其所占圆的 `RandomRanged(1, 0x7FFFFFFF)/0x7FFFFFFF` 处，保持动画在地板上方的高度 (`0x00578080`)；每个粒子绘制两个场景 |移植：`Simulation::ares_spawn_particles_around`（x87 算术作为 DLL；残差：CRT `cos`/`sin` 是 libm 的，最后一个 ulp 差异可以将粒子移动一个lepton）|
| `CustomPalette` | `1000A4B0` (`10076160`);钩子 `0x4232CE` `1000ACE0`、`0x468379` `1001A7B0` |调色板文件，它的第一个 `~~~` 剧院扩展，按写入方式打开。不是单元格绘制的动画，没有自己的方案，并且既不设置`IsVeins=`也不通过它绘制`AltPalette=`（`0x4231FB`，`0x4232AB`，`0x42312A`，`0x4232D8`）；其图像命名为 AnimType 的子弹通过它来代替 PALETTE.PAL、AN​​IM.PAL 或发射者的方案（GetConvert `10019360`；不是 AnimType 的图像保留它们）。一个普通的转换：没有房子的颜色|移植：`AresCustomPalettes` in `prepare_sprite_atlas` |
| `0x4250C9`、`0x42511B`、`0x42513F` | `1000AD10` |过期的 Flamer/Scorch 火焰：Flamer 动画会产生一到三个 SmallFire/LargeFire 动画（两次 RandomRanged(0,99) 掷骰）；离水/海滩/冰/岩石高度低于 10 的烧焦动画会使小火附着在其所有者身上 |剩余：零售套装没有`SmallFire=`/`LargeFire=`和`Flamer=yes`，所以分支什么也做不了（火焰卷仍然拉动）；需要`MapClass::GetRandomCoordsNear` |
| `0x4242CA` | `1000B210` |低于 1 的 `TrailerSeperation=` 不会产生拖尾（原始拖尾除以它，因此在带符号的倍数上会产生负拖尾）|移植：`rules.ares()` 下的`trailer_cadence_matches` |
|粒子类型 `DamageRange` | `100291A0`；钩`0x62C23D` `100297C0` | Valueable<double>, 0. 零以上，气体粒子以 CellSpreadEnumerator 顺序收集 `ceil(range)` 内每个单元的物体，其位置在 `range * 256` lepton内（最多 0x100），然后以原始距离损坏每个仍然活着的物体，没有攻击者和系统所有者移植：`particles::gas::damage_in_range` |
|粒子类型 `Palette` |钩`0x62D015` `10029790` |粒子通过其类型的调色板绘制 |演示：未移植（下面的Ares烟雾记录也是通过 ANIM.PAL 绘制的）|

## 粒子系统扩展 <a id="particlesystemext"></a>

Ares 3.0 模拟 Smoke、Spark 或 Railgun 系统本身，当其 `HoldsWhat` 粒子类型没有 `UseLineTrail` 且没有 AlphaImage 艺术且行为类似于系统时（Ares 将低于 2 的粒子 `BehavesLike` 映射到 `value == 0`，因此持有没有 `BehavesLike` 的类型的 Smoke 系统也算在内）。每个零售 Smoke、Spark 和 Railgun 系统均符合资格。这样的系统保留两个记录向量而不是 ParticleClass 子项，并按照 Ares 自己的顺序从同步的 Scenario 流中提取，因此记录是模拟状态：它们与系统一起保存 (`ParticleSystem::ares`) 并折叠到世界哈希中。所有者：`sim::particles::ares_system`。只要游戏的 Ares 开关 (`RuleSet::ares`) 打开，构造函数就会分配扩展，因此零售数据会保留库存粒子。

|钩| Ares.dll |行为 |状态 |
| --- | --- | --- | --- |
| `0x62DF05`（构造函数结束`0x0062DC50`）| `10028D10` -> `100267E0` |从类型所持有的粒子中选取模式 |移植：`AresParticleSystemExt::for_system`、`Simulation::spawn_particle_system` |
| `0x62FD60`（AI条目，至其`ret``0x62FE43`）| `100290D0` -> `10026C70` | `UpdateSpark`、`UpdateRailgun` 或 `UpdateSmoke`，然后是库存生命周期计数，只有在其记录也消失后才退役已完成的系统 |移植：`system_ai::tick_particle_system`、`ares_system::update`；库存尾部`finish_system_visit`` 统计记录 |
| `0x62E380`（SpawnParticle 条目，至`0x62E428`）| `100290B0` |这样的系统不构造 ParticleClass |移植：`spawn::spawn_particle` |
| `0x62E2AD` 在 DrawIt `0x0062E280` | `10029050` |一帧灯统计Spark/Railgun记录； `ParticleCap=0` 没有给出 |移植：`combat_lights::particle_system_light` |
| `0x6D9427` 空气层之后 | `10029100` -> `10026760` -> `10026430` |当Detail大于0和`RulesExt::DetailsCurrentlyEnabled`时，按数组顺序绘制每个系统的记录：火花和轨道炮记录的点（A和Z测试作为库存点），在FogOfWar下的护罩上跳过；该类型的 SHP 框架 `State` 用于烟雾记录 |移植（客户端）：`instances::particles::build_ares_particle_draws`，在每个 Air 成员之后 |
| `0x62E26B`、`0x62FF20`、`0x630088`、`0x630090`、`0x6300F3` | `10028D30`、`10028E80`、`10028D70`、`10028EC0` |释放、保存和加载扩展 |移植：该领域下降并与其系统系列化|
| `0x72590E` `DispatchPointerExpiredCleanup` `0x007258D0` | `0x72590E` `10028FD0` |过期的粒子将从其自己的系统向量中删除，并跳过广播的其余部分 |等效：只有其系统在 VERA 的侦听器索引中命名一个粒子，而跳过的侦听器（逻辑、战术、选择、炸弹、神风特攻队、盘式激光器）永远不会持有一个 |

更新（全部在场景流中，`RandomRanged(1, 0x7FFFFFFF)` 按 2^-31 缩放）：
- `UpdateSpark` `10028370`：当`SparkSpawnFrames`持续时，一抽在17..41内将光半径（`+0xF4`）行走3；在其最后一帧上，或在`SpawnSparkPercentage`（再一次绘制）下，`RandomRanged(0, cap/2) + cap/2` 火花在系统中以`X/YVelocity`、`MinZVelocity + 0..ZVelocityRange`（三次绘制）、`MaxEC + 0..MaxEC` 生命周期（一次绘制）和起始颜色（仅当设置了两个 StartColors 时才绘制）开始。 `UpdateSparkMovement` `10028900` 从 Z 步中减去 `Gravity` 两次，并杀死新单元地板下方、桥面上方、建筑物（不是 IsStrange）或 `Wall=` 覆盖层上 150 个lepton内的火花。每条记录绘制一次颜色 (`10026D30`)。
- `UpdateRailgun` `10026E70`：在第一帧上，`(int)(ParticlesPerCoord * distance)` 记录从目标到系统的螺旋，每个都有七次绘制和 `MaxEC + 0..9` 生命周期（以及彩色绘制），加上库存激光；每条记录每帧一次速度绘制和一次颜色绘制。
- `UpdateSmoke` `10027950`：位于构造函数偏移处的任何所有者对象之后；在奇数帧上，每条记录都需要四分之一的漂移抽签（命中时还会有两次抽签）；带有 `NextParticle` 的死亡记录变为两条（终身、淡出和两次分散抽奖）；每 `(int)SpawnFrames` 帧生成一条记录（两次偏移绘制和一次生命周期绘制）； `SpawnFrames`增长`Slowdown`直到`SpawnCutoff`。

残差：
- `UseLineTrail=`（ARTMD.INI，粒子图像的部分）不会读取粒子类型并计为 false。触发器：将其设置在粒子图像上的mod；效果：该系统运行 Ares 的模拟而不是 ParticleClass；没有任何零售形象可以做到这一点。
- VERA 不保留`LaserFenceFrame` (`+0x618`)，因此 Spark 将`LaserFence=yes` 建筑物算作在线部分； VERA 尚未建造任何围栏部分。
- 本机分裂陷阱（零 `SpawnFrames` 周期、零 StateAI 周期）在 VERA 中不会产生或推进任何内容；单元 VERA 无法评估的火花或烟雾记录（斜率类型高于 20）消失。
- 演示：烟雾记录是通过ANIM.PAL绘制的，不是类型的Ares`Palette=`；跳过颜色索引没有下一个列表条目的点（Ares 读取列表后面的内容）； Detail 查询在整个 Display 遍历之后运行，而不是在 Air 层和 Top 层之间运行。
- 一个库存的 ParticleClass 火花（一个 Ares 独自留下）仍然用库存列表来回答墙壁，而不是 Ares 的 `Wall=` 钩 `0x480534` (`particles::spark`)。
