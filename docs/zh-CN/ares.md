---
layout: default
title: "Ares兼容性"
lang: zh-CN
---

# Ares兼容性 <a id="ares-compatibility"></a>

[English](../ares.md) · **简体中文** · [Deutsch](../de/ares.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


VERA20K 对某些 Ares 扩展提供部分 Rust 原生支持。它不加载 Ares DLL。加载 mod 的数据并不支持其所有 Ares 功能。

每个版本都拥有 VERA20K 所具有的所有 Ares 支持；不需要构建选项。启动可以从 mod 的声明、其安装的 `ares.mix` 或玩家的 [Ares setting](#the-ares-setting) 中选择 Ares 读取。规则或映射中的 Ares 键还启用支持的运行时行为 (`src/rules/ares_switch.rs`)。

在选择**无模组**的情况下，安装中的`ares.mix`将被忽略（除非[Ares setting](#the-ares-setting)处于打开状态），因此Ares安装可以在不移动文件的情况下玩原始游戏。选定的模组可以使用自己的`ares.mix` 或安装的副本。需要 Ares 从启动时读取的 mod 可以在 [`mod.ini`](modding.md#modini) 中声明：

```ini
[Extensions]
Ares=yes
```

使用“自动”时，即使没有 `ares.mix`，也会选择在加载存档或 INI 之前读取 Ares。 On 选择相同的读数； Off 拒绝具有此要求的模组。该声明不会更改玩家保存的设置或提供缺失的资源。

选择这种方式的游戏使用 Ares 语法（`+=` 键、`[Child]:[Base]` 部分、后来的关键获胜）和 `[#include]` 读取其 INI，其规则随每个 Ares 键 VERA20K 读取而读取，添加可用的 Ares 声音包和字符串表，以及整个模拟、国家/地区加载屏幕、侧边栏、超级武器瞄准、HUD 标记、飞行积分、`IvanBomb.Image`、消息和声音、遭遇战外壳的随机国家和旗帜、随机地图生成器和生成文件的国家和地区限制均采用Ares形式。如果没有启动 Ares 读取，带有 Ares 键的游戏将按常规方式读取，并且仅使用原始侧边栏艺术播放世界、单位和战斗部分以及侧边栏的 Ares 行为（无客串限制、Ares 的客串顺序、Shift 键单击排队五个、`EnemyUIName`），因此它可以与原始侧边栏艺术不同地进行游戏。需要完整启动阅读的 mod 应声明 `Ares=yes` 并包含其支持的功能所需的任何资产。

## Ares设定 <a id="the-ares-setting"></a>

**选项→游戏选项→Ares**（VERA.INI 中的`[VERA] Ares=`）选择开始如何对待Ares。与 mod 一样，它在开始时读取并保留到下一个：

|设置|它有什么作用 |
| --- | --- |
| **自动**（默认） | 选定的 mod 声明 `[Extensions] Ares=yes` 或安装 `ares.mix`，从启动时获取 Ares 读取。否则，规则、模式或映射中的 Ares 键将启用其支持的运行时行为。 |
| **开启** | 每个游戏都是 Ares 游戏，就好像它的 mod 附带了 `ares.mix`：它的 INI 加载了 Ares 的语法和 `[#include]`，它的规则以 Ares 方式读取，并且 Ares 也玩原始游戏。安装的 `ares.mix` 即使没有 **No mod** 也能安装，因此仅一张地图就可以使用所有这些。 |
| **关闭** | `ares.mix` 保持未安装状态，Ares 钥匙不会打开 Ares。声明需要 Ares 的 mod 会被拒绝，并显示一条消息，告诉玩家选择“自动”或“开启”并重新启动。 |

使用 On 时，无论 Ares 本身做什么，原始游戏的玩法都与 gamemd 不同，例如[gameplay bugfixes](ares-bugfixes.md)。 `-SPAWN` 启动文件的 `[Settings] Ares=Auto|On|Off` 会替换该启动的设置，`vera20k --probe --ares <setting>` 会报告此类启动所检查的摘要。有效的启动策略是决定游戏的网络协议的一部分 ([Networking](Networking.md#room-rules))：设置为“关闭”的玩家与设置为“自动”的玩家一起玩原始游戏，只有在使用 Ares 键为他们打开 Ares 时才会被拒绝。保存会保留开始时的答案。

一次保存记录没有Ares能力；无法加载具有已停用 `ares` 功能的旧版本的保存。

Ares 与 `phobos` 和 `npatch` 构建功能相结合，每个实现的功能在编译时都必须保持工作状态。两个扩展接触一个本机站点的规则和模式位于 [NPatch placeholder](npatch.md#cross-extension-compatibility) 中。

对于普通的选定地图离线加载，Ares Country 加载字段是从保留的 Country 标识中读取的。 `File.LoadScreenPAL`和加载文本颜色在Full_Init之前绑定；后台文件名和 `LoadScreenText` 标签在读取第二个主要国家/地区之后和类型重置之前绑定。加载尝试会保留已解析的调色板直至其退出，而不是重新打开稍后的国家/地区调色板。 CnCNet 的离线路线允许通过同一读取器接收国家/地区，而无需回放缓存的 shell 设置或消耗 PortPool RNG 抽签。活动、观察者和生成地图呈现保留其现有路径；国家/地区行标志和状态使用国家/地区表示链，并且此支持不保证整个框架奇偶性。

对于离线 CnCNet 活动启动，每个游戏都会独立于活动记录 0 传递客户端的显式 `Scenario`，就像上游生成器的 `StartScenario(ScenarioName, 1, 0)` 调用所做的那样。即使其创作的场景不同，保留的第一张唱片也提供了其真实的 CD、最终电影和续集身份。 `CampaignID` 和 `Side` 不选择零售数组条目；空目录在读取种子之前失败。以 Ares 方式读取的游戏也接受字节范围的活动 `Side` 元数据，而任何其他游戏则保留 Side 0/1 准入。这不会更改 VERA 菜单中的指定营销活动。 [native prefix controls](../tools/input_oracle/campaign_start_prefix.md) 演示文件名/索引/CD 独立性；他们不验证已安装的旧版模组生成器、完整的任务加载或所有下游战役扩展。

支持的扩展：

- [Ground, airborne and building EMP](ares-emp.md)（每个步行者，包括隧道，人类或人工智能，矿工，坠落和精神控制的受害者，每个容易发生电磁脉冲的建筑物及其工厂，间隙，超级武器，PowersUnit，克隆，棱镜和取消部署效果，坦克掩体豁免，以及玩家的矿工和基地警告；[warhead residuals](ares-warhead-residuals.md)中的团队成员和产卵者）
- [Water and land type conversion](../src/sim/game_entity/type_conversion.rs)：`Convert.Water`适用于水面或海滩； `Convert.Land` 适用于陆地和桥梁。它使用与脚本操作 68 相同的就地转换所有者，保留对象标识并忽略等于当前类型的目标。
- [Custom armor](ares-custom-armor.md)
- [Supplemental string tables](../tools/rules_oracle/ares_csf.md)，由游戏加载和默认`asset csf-get` / `csf-grep` 查询共享（Ares 游戏为`--ares On`）。
- [Per-type SHP building palettes](ares-building-palettes.md)
- [SHP vehicle art](../src/app/presentation/instances/shp.rs)：8个上方的`Facings=`（车体桶和炮塔块），`WaterImage=`类型的框架和炮塔，以及在炮塔车体之前绘制的阴影（`Ext/Techno/Hooks.Art.cpp`）。武器的 `Anim=` 列表（8 个或更多）通过面向相同方向选择其枪口动画 ([fire_coord.rs](../src/sim/combat/fire_coord.rs))
- [Moving Alpha Lights](../src/sim/world/alpha_shape.rs)：`AlphaImage=` 的光芒跟随他们的技术、地形、子弹和动画，在物体隐藏、停用、未供电或在地下时移动，并绘制技术的正面框架 (`Ext/Techno/Hooks.Alpha.cpp`)。就像在《Ares》中一样，玩家看到的隐藏的 Techno 不会发光，因此模组的 `InvisibleInGame=yes` 灯和 `AlphaImage=` 会一直保持黑暗，除非玩家拥有它（没有零售灯兼具两者；零售 `TSTLAMP` 仍然会发光）
- [PCX sidebar icons](ares-pcx-cameos.md)（`CameoPCX`、`AltCameoPCX`、`SidebarPCX`）
- [EVA voice tags and Side selection](ares-eva.md)
- [Per-type promotion sounds](ares-promotion-sounds.md)（`Promote.VeteranSound`，`Promote.EliteSound`）
- [Subterranean dig effects](ares-subterranean.md)（`DigIn`、`DigOut`、`DigInSound`、`DigOutSound`）在库存隧道机上，每个为选择它的模组构建端口
- [Finite infantry ammo](../src/sim/ammo.rs)：Ares的步兵重装调度在分散/射击后缀之前通过共享的技术重装所有者运行，并且每种武器`Ammo`在入场、借记和重装中共享一个计数（`Update_Reload 0x10047980`，`Fire_Ammo 0x10047910`，`CanFire_Ammo 0x100479B0`，借记`0x100441F0`）。
- 弹头室过滤：`AffectsOwner`（可为空）和`AffectsEnemies`将共享接收器的盟友门扩展到仅动画伤害和普通命中（[reader](../src/rules/ares_warhead.rs)，安装了Ares`TechnoClass_ReceiveDamage_Abilities 0x1004A950`，`CanTargetHouse 0x10051B70`）。
- [Fourth and later Side defaults](ares-side-defaults.md)：机组人员、工程师、技术员、伪装、幸存者除数、AI基地防御和计数、伞降列表/飞机、降落伞动画、工具提示和消息颜色以及注册端AI触发令牌。得分屏幕、对话背景和猎人探索者启动保持独立。
- [Country presentation](ares-country-presentation.md)：`File.Flag`、`MenuText.Status`、`File.Taunt`、`ListIndex`、随机/AI 选择权重、ParentCountry 继承以及 shell/Co-Op 标志和状态消费者。观察者艺术被保留，但还没有渲染器。
- [Paradrop overrides](ares-country-paradrop.md)：超级武器自己的`ParaDrop.*` 飞机（也包括车辆），然后是国家的`ParaDrop.Types`、`.Num`、`.Aircraft` 和`Parachute.Anim` 在SideExt 值前面。
- [Country AI power plants](ares-country-powerplants.md)：`AI.PowerPlants=`以及人工智能在拼接一株植物时可以构建的植物之间的绘制。
- [Generic production prerequisites](ares-prerequisites.md)、`Prerequisite.Lists`、`Prerequisite.Negative`、`Prerequisite.RequiredTheaters` 和 `Prerequisite.StolenTechs`。
- [Factory-source restrictions](../src/sim/production/can_build.rs)（`BuiltAt`、`Factory.ExplicitOnly`）和[Country plan qualification](../tools/rules_oracle/ares_factory_owners.md)（`FactoryOwners`、禁止国家和永久计划）。
- [Vehicle drivers](../src/sim/vehicle_theft.rs)：`CanDrive`，国家`CanBeDriven`，车辆盗窃和驾驶员更换，乘客和幸存者交接。 [KillDriver](../src/sim/vehicle_theft/driver_kill.rs) 尊重类型/等级保护、健康和机会门；无人驾驶船体停止工作，直到有新驾驶员进入。脚`Operator`要求停用空船体，并在合格乘客进入时通过共享电源/EMP进入恢复它。特定于建筑物的操作员更新仍然在此路径之外。每个类型`Survivor.*`、`Crew.TechnicianChance`、`Crew.EngineerChance` 和可空飞机`Crashable` 共享现有机组人员和安置所有者。这些路径在游戏玩 Ares 时运行。
- [Extended IFV modes](../src/rules/gunner_turrets.rs)：炮手车辆的读数`WeaponCount`超出了原来的十八个槽位，包括普通/精英武器、ART射击偏移和`WeaponTurretIndexN`映射。 `WeaponUINameN` 提供当前模式的完整工具提示名称。其他游戏保留原始绑定和仅 FV 映射。枪管几何形状和`TurretLocked` 保留[firing-offset owner](../src/rules/weapon_offsets.rs) 中记录的单独支撑限制。
- [Type selection groups](https://ares-developers.github.io/Ares-docs/new/typeselect.html)：保留的`GroupAs` 键在 T tap、hold-T click/band 和附加删除中共享类型 ID 的不区分大小写的命名空间。 `General/TypeSelectUseDeploy` 控制自动部署形式的种子。在没有 Ares 的游戏中，两个标签都会被忽略，零售选择仍然有效。
- [NoManualFire](../src/app/input/context_order.rs) 阻止普通的手动攻击； C4 和渗透仍然不完全。
- [AttachEffect](ares-attach-effect.md)：地面弹头效果和类型拥有的自身效果、生命周期、动画、速度/火力/装甲/ROF乘数、临时隐身性和强制脱隐。时间和空中受害者收集仍处于该链之外；手动游戏接受仍有待确定。
- [GenericWarhead](ares-generic-warhead.md)
- [Kill bounties](../src/sim/bounty.rs)：`Bounty`、特定等级的`Bounty.Value`覆盖、`GivesBounty`、地图上`BountyEnablers`、签名钱包更改和可选的浮动信用标签。当游戏玩Ares时，他们会跑；其他游戏则保持零售杀戮路径。
- [HunterSeeker launch and initial target acquisition](ares-hunter-seeker.md)
- [House survival](ares-house-survival.md)
- [Superweapon building gates](ares-superweapon-building-gates.md)
- [Superweapon money](ares-superweapon-money.md)
- [UnitDelivery](ares-unit-delivery.md)
- [Weapon beam, bolt and wave visuals](ares-weapon-visuals.md)：`Beam.*`、`Bolt.Color1..3`、`Bolt.ParticleSystem`、`Wave.Color`、`Wave.Intensity`、`Wave.IsHouseColor`、`Wave.ReverseAgainst*` 和 `IsDetachedRailgun`。波浪拥有自己的武器，用于射程和细胞伤害。 TS 激光波（`Wave.IsLaser`、`Wave.IsBigLaser`）保留在该链之外。
- 弹头伤害修正和效果（[reader](../src/rules/ares_warhead.rs)）：`RelativeDamage.*`、`Culling.*`、`AllowZeroDamage`、`Damage.Deployed`、`DamageAirThreshold`、`CellSpread.MaxAffect`、`PreventScatter`、`Malicious`、`BridgeAbsoluteDestroyer`、`DeathWeapon.Suppress*`、`UnitLost.Suppress`、 `DieSound.Override`、`VoiceDie.Override`、`Flash.Duration`、`IronCurtain.Flash`、`Temporal.HealthFactor`、`Temporal.WarpAway`、`IronCurtain.Duration`/`.Cap` 以及每个类型 `IronCurtain.Modifier` 和 `ForceShield.Modifier`、`MindControl.Permanent`、`DisableWeapons.Duration`、 `Sonar.Duration`、`InfDeathAnim` 和 `IonCannon.*`/`Ripple.Radius` 爆炸。这些影响的空中受害者和`EVA.Lost`大楼的公告仍然在这个链条之外。
- [Building infiltration and sabotage](ares-infiltration.md)：`SpyEffect.*`、`Saboteur`、`ImmuneToSaboteurs` 和间谍老手。显示所有者的雷达瞄准器和自定义间谍光标仍然位于该链之外。
- [Cloak, PoweredBy, radar jammers and sensor arrays](ares-cloak-power.md)
- [Superweapon common keys, Battery, Protect and SonarPulse](ares-superweapon-common.md)：电荷消耗、`SW.AlwaysGranted`、`SW.Unstoppable`、EVA、消息和侧边栏文本键以及`SidebarPalette`。 DropPod 和零售类型选项（Chronosphere、Dominator、Lightning 等）保持独立。
- [Veterancy, academies, build time and cloning](ares-veterancy.md)：`Promote.*`、`Experience.*`、`Academy.*`、`BuildTime.*`、`FactoryPlant.Multiplier`、`Cloneable`、`ClonedAt`、`ClonedAs` 和 `CloningFacility`。
- [Ivan bombs, abductors and weapon extras](ares-ivan-bomb-abductor.md)：`IvanBomb.*`来自种植武器，`Abductor.*`与`ImmuneToAbduction`，`ApplyDamage`，`ProjectileRange`和玩家的引爆（`IvanBomb.CanDetonate*`）。 `Cursor.Attack*` 仍处于该链之外。
- [Building types](ares-building-types.md)：高级瓦砾（`Rubble.*`），`EngineerRepairable`，城市战斗和可突袭驻军（`UC.*`，`Bunker.Raidable`，`CanBeOccupiedBy`），`IsPassable`，`EngineerDamage`，`EngineerAlwaysCaptureTech`，以及第二部分的出售，归还，降级，电源切换和停靠键。 `SolidHeight`/`SolidLevel` 火线阻挡仍然在此链之外。
- [Techno types](ares-techno-types.md)：定制导弹（`Missile.*`），重装和空弹药键，`Gattling.Cycle`，挤压伤害，狂暴ROF，被动捕获，`CivilianEnemy`，伤害烟雾和火花，`CrashSpin`，`PassengerTurret`，自愈率和战斗延迟，坠落率，`AirRate`， `NoManualUnload`/`NoManualEnter`、荒凉者、牛和炸弹角色、排水钥匙和建筑重新加载。
- [Superweapon retail types](ares-superweapon-types.md)：时空传送圈和时空扭曲（`Chronosphere.*`、`Chronoshift.*`）、核弹（`Nuke.*`、`NukeFlash.Duration`、`PreImpactAnim`）、心灵支配者（`Dominator.*`）和基因变异者（`Mutate.*`）的Ares操控者，以及`Light.*`。第 2 部分到第 4 部分介绍了构建 chronoshift、SpyPlane 和 Lightning Storm（`Lightning.*`、`LightningRod.Modifier`）以及 EMPulse 和 EMP 炮任务，第 5 部分是 DropPod 及其 AI 目标的发射。
- [Prism forwarding](ares-prism-forwarding.md)：`PrismForwarding.*`网络，具有支持武器、链条和网络限制、伤害加成、冲锋延迟、盟友馈送和支持破坏。辐射束和电动螺栓支持视觉效果仍处于该链之外。
- [Trigger events and actions](ares-triggers.md)：事件 62..88 与 TechTypeExists 和 Player@X 查找，他们的伤害、杀戮、聚光灯、绑架和超级武器提升站点，以及行动 98 和 146..149。逆向工程事件位于[reverse engineering](ares-reverse-engineering.md)。
- [Tiberium, ore and harvesters](ares-tiberium.md)：TiberiumExt治疗，爆炸和碎片键，泰矿伤害和治疗切换，`TiberiumProof`/`Remains`/`Spill`，爆炸收割机，收割机和奴隶矿工扫描，`RandomCrateMoney`和`RepairStopOnInsufficientFunds`。炼油厂储存（`Refinery.UseStorage`）、连锁反应覆盖层和内脏生成物随之而来；内脏合并首先需要一个库存端口。
- [Line of fire and bullet types](ares-line-of-fire.md)：使用`SolidHeight`、`SolidLevel` 和`AlliedSolidTransparency`、BulletTypeExt `SubjectToBuildings`、`SolidLevel`、`SubjectToTrenches` 和`BallisticScatter.*`、inviso 冲击和弹片武器进行Ares障碍行走。空爆分裂位于[combat and simulation hooks](ares-combat-sim-hooks.md)；降落伞的子弹留在这条链条之外。
- [Firestorm walls](ares-firestorm.md)：防火墙超级武器（`Type=Firestorm`），`Firestorm.Wall`部分及其动画，燃烧，通过性，子弹拦截和销售门，`Firestorm*`全局和触发动作92/93。切换后区域重建，沟槽线位于[building hooks](ares-building-hooks.md)；没有 Ares 函数引发 FirewallToggle 事件。
- [Mouse cursors](ares-cursors.md)：带有九个Ares光标的`[MouseCursors]`列表，技术、武器、建筑和超级武器类型的每个`Cursor.*`键，以及战术地图和雷达上的行动覆盖。
- [Keyboard commands](ares-commands.md)：TogglePower 命令及其装备的电源模式、FPSCounter 命令和战场左下角的发行说明，以及 VERA 没有对应项的调试命令。
- [Gameplay bugfixes](ares-bugfixes.md)：Misc/Bugfixes 挂钩，每个挂钩都列为已移植、演示、等效或不适用，包括仅查找类型列表阅读器（不包含注册表的列表名称将被删除）。
- [Anim and particle extensions](ares-anim-particles.md)：`Damage.Delay`，动画`Weapon`，`SpawnsParticle.Range*`，气体`DamageRange`和ParticleSystemExt，Ares自己的烟雾，火花和轨道炮模拟及其后空气绘制。
- [Remaining Techno hooks](ares-techno-hooks.md)和[Building, House, Infantry and SWType hooks](ares-building-house-hooks.md)：每个钩子的配置，包括治疗师、间隙和聚光灯钩子、等级免疫、AI基本计划和单位选择器修复、电源切换和EMP电源以及步兵死亡动物所有者。
- `report/ini_coverage.tsv` 的最后一个 ExtData 键。 [RulesExt general keys](ares-techno-hooks.md#rulesext-general-keys) 和[presentation keys](ares-techno-types.md#presentation-keys) 列出了有线消费者（空袭声音、`EnemyUIName`、门和关门声音、子弹`AnimLength`、`InfantryElectrocuted`、`EnemyWrench`、`DiskLaserAnimEnabled`、`AIFriendlyDistance`、`StartInMultiplayerUnitCost`、`CameoPalette`）以及其机制仍然缺失的按键（请参阅[remaining work](ares-remaining.md)）。
- [Combat and simulation hooks](ares-combat-sim-hooks.md)：Ares细胞扩散行走、EMP构造过滤器、`LaserThickness`和TS激光波（`Wave.IsLaser`、`Wave.IsBigLaser`）、时移验证、建筑物的自由单位、工厂交接、Droppod团队飞机、子弹`Splits`和空爆、`StartInMultiplayer.Types`和`.WithConst`、飞机`Dock=` 点击，HunterSeeker 飞行和地形火力。
- [Building hooks](ares-building-hooks.md)：`Wall=`任意墙查询、墙上的门、沟渠线和沟渠穿越（事件0x60）、自定义基础管、Ares隧道（`[TunnelTypes]`、`Tunnel=`）、`Passengers.Allowed`和`Passengers.Disallowed`以及风暴区重建。
- [Reverse engineering, unit selling and the Secret Lab](ares-reverse-engineering.md)：研磨机逆向工程及其触发事件和`SpyEffect.UndoReverseEngineer`、`UnitSell`/`Unsellable` 在仓库的销售、ProduceCash 返工`ProduceCashDisplay` 和`SecretLab.*`。
- [Transports and payloads](ares-transports.md)：`InitialPayload.*`、`Convert.Deploy`、医院/军械库出售和捕获驱逐、Carryall 手提包（`Carryall.Allowed`、`Carryall.SizeLimit` 和 3.0 吊钩）、飞机运输上的 `Passengers.Allowed`/`.Disallowed` 以及库存攻击上的 `Assaulter.Level` ([dormant-stock-rules.md](dormant-stock-rules.md#assaulters))。
- [Warhead, AI and techno residuals](ares-warhead-residuals.md)：幕布的空中受害者、EMP 和 AttachEffect、PoweredBy 团队、产卵和奴隶更新、`TeamRetaliate`、`AIInnerBase`、`EVA.Lost`、EMP on Fly 和 Jumpjet 受害者以及 `CanMakeStuffUp` 抽奖。
- [Sidebar and interface hooks](ares-sidebar-ui-hooks.md)：无客串限制，Ares客串插入和顶行，Shift单击批量生产，额外的字符串表和`NOSTR:`标签。
- [Radiation types](ares-radiation.md)：Ares 3.0从不加载`[RadiationTypes]`；它的雪剧场挂钩是唯一的现场辐射挂钩。
- [Random-map generator](ares-rmg.md)：对话框中的群岛和沙漠，城市区域框和让我惊讶，`GenerateUrbanAreas`和`[Urban]`列表，城市区域的道路，建筑物，脚部和广场，以及桥梁，路端和`Medians`修复。
- [Hooks skipped on purpose](ares-skipped-hooks.md) 和[remaining work](ares-remaining.md)。
- [INI Include and inheritance](ini-directives.md)。只读 `asset ini-expand` 探针适用于每个版本。
- [INI syntax](ares-ini-syntax.md)：`+=` 键、`[Child]:[Base]` 部分以及后来在每个 INI 加载中赢得的重复键，并将包含的文件加载到列出它们的 INI 中。
- [Extended authored House ally lists](../tools/input_oracle/ares_allies_reader.md)。

## VERA20K 移植积分 <a id="vera20k-porting-credits"></a>

Rust 移植是个人 VERA20K 的贡献； GitHub 用户名命名承载每个链的合并拉取请求：

- **zzzzzzzh123** - 选择加入构建功能本身、EMP（及其动力防御臂）、水/陆类型转换和脚本 68、自定义装甲、补充字符串表、每种类型的建筑调色板、EVA 语音标签、国家/地区加载艺术和文本、通用生产先决条件、`FactoryOwners`、车辆驾驶员和 KillDriver、扩展 IFV 模式、类型选择组、NoManualFire、Ares AttachEffect 链（地面弹头效果、附加装甲/火力/速度/重装、自附加斗篷效果、强制隐形、动画弹头和资产、弹头房屋过滤）、猎手、房屋生存、零费用和初始/虚拟超级武器充电、扩展房屋盟友列表、步兵重装和每种武器弹药成本、每种类型的促销声音和击杀赏金。
- **baixiong443** — GenericWarhead、超级武器建造门、单级和两级超级武器费用和奖励、UnitDelivery 和 INI 包含和继承（带有 ra2-mono 的 `IniFile` 改编）。
- **1372704087** — 第四方通过 SideExt、国家/地区演示、国家/地区空降覆盖和国家/地区 AI 发电厂以及继承的 INI 扩展预算进行默认设置。
- **hrusten** — Ares超级武器面具/AI 模式本机读者通行证、赏金标签的本机插槽以及在加载游戏后仍能保存的辐射衰变时钟修复。
- **EncoreAlpha** — 保留的 `EMPulseWarhead` 规则状态。
- **libi** - 武器光束、螺栓和波视觉效果、弹头伤害修改器和效果（窗帘持续时间、永久控制、武器锁定、离子炮）、建筑物渗透和破坏、斗篷、PoweredBy、雷达干扰器和传感器阵列、带有电池、保护和声纳脉冲的常见超级武器键、老练、学院、构建时间和克隆、伊万炸弹和绑架者、建筑和技术类型键，以及超时空传送仪、核武器、统治者、遗传变异者、间谍飞机和闪电风暴超级武器类型，具有建筑时移、棱镜转发、触发事件和动作、泰矿和收割机、火线、EMPulse、火风暴墙、鼠标光标、Misc/Bugfixes钩子、动画和粒子扩展、剩余的Techno、建筑、房屋和步兵钩子、最后的ExtData键以及战斗、建筑、隧道、DropPod、逆向工程、运输、炼油厂储存、秘密实验室、先决条件列表和侧栏链。

## 原始项目和作者 <a id="original-project-and-authors"></a>

VERA20K 是一个独立的 Rust 重新实现。它不会加载 `Ares.dll` 或重新分发 Ares 二进制文件。支持的行为遵循 [Ares 3.0 documentation](https://ares-developers.github.io/Ares-docs/)、已安装的 DLL 和 Ares 的源代码。 VERA20K 的 Ares 支持的部分内容是从该源翻译的，包括从 Ares 3.0 DLL 恢复的源，并保留 Ares 的版权声明和[license](https://github.com/YuriPlanet/vera20k/blob/main/LICENSES/Ares.txt)。

本产品包含由 Ares 贡献者开发的软件。

Ares由**pd**于2007年创建，由[The Ares Contributors](https://ares-developers.github.io/Ares-docs/credits.html)开发：

- 当前开发人员：**AlexB**。
- 过去的开发人员：**pd**（创建者）、**DCoder**、**Renegade**、**Electro**、**Marshall** 和 **Graion Dilach**。
- 贡献者：**Gluk-v48**（高级碎石扩展）、**Marshall**（棱镜转发、Launch Base 和 YR 非官方 1.002 迷你补丁）和 **A Mystery Guest**（新动力单元逻辑）。
- 合作者：**Nighthawk**（项目经理）、**Steel Mirage**（文档）、**Graion Dilach**（用户支持和大使）、**Speeder**（宣传材料）、**Starkku**（最终警报支持）、**Project z Zomboid**（中文翻译）和 **Kik0u**（法文翻译）。

Ares 不会公布此处移植的功能的每个密钥的作者身份，因此此页面归功于该项目及其开发人员，而不是发明个人所有者。官方[Ares credits](https://ares-developers.github.io/Ares-docs/credits.html)列出了剩余的测试人员和社区成员。

简体中文：[扩展支持与原作者](zh-CN/credits.md)。
