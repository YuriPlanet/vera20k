---
layout: default
title: "Ares 兼容性"
lang: zh-CN
---

# Ares 兼容性

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

VERA20K 对部分 Ares 扩展提供 Rust 原生的部分支持。它不加载 Ares DLL。加载一个 mod 的数据，并不等于支持它的全部 Ares 功能。

每个构建都包含 VERA20K 拥有的全部 Ares 支持，不需要构建选项。启动时可以从 mod 的声明、其挂载的 `ares.mix` 或玩家的 [Ares 设置](#the-ares-setting)选择 Ares 读取。规则或地图中的 Ares 键也会启用受支持的运行时行为（`src/rules/ares_switch.rs`）。

选择 **不使用模组** 时，安装中的 `ares.mix` 会被忽略（除非 [Ares 设置](#the-ares-setting)处于开启），因此 Ares 安装无需移动文件就能玩原版游戏。选中的 mod 可以使用自己的 `ares.mix`，也可以使用安装中的副本。需要在启动时就读取 Ares 的 mod 可以在 [`mod.ini`](modding.md#modini) 中声明：

```ini
[Extensions]
Ares=yes
```

在自动模式下，这会在档案或 INI 加载之前就选择 Ares 读取，即使没有 `ares.mix` 也一样。开启选择同样的读取；关闭会拒绝带此要求的 mod。该声明不会改变玩家已保存的设置，也不会提供缺失的资产。

以这种方式选中的游戏用 Ares 语法（`+=` 键、`[Child]:[Base]` 段、后面的键获胜）和 `[#include]` 读取其 INI，其规则会读取 VERA20K 支持的每个 Ares 键，加入可用的 Ares 音效包和字符串表；整个模拟、国家加载画面、侧边栏、超级武器瞄准、HUD 标记、飘动的金钱数字、`IvanBomb.Image`、消息和音效、遭遇战外壳的随机国家和旗帜、随机地图生成器，以及生成文件中的国家和阵营限制，都采用 Ares 形式。没有启动时的 Ares 读取时，带 Ares 键的游戏按原版方式读取，只使用原版侧边栏美术，播放世界、单位和战斗部分以及侧边栏的 Ares 行为（无图标限制、Ares 的图标顺序、Shift 单击排队五个、`EnemyUIName`），因此它的表现可能既不同于原版，也不同于 Ares。需要完整启动读取的 mod 应声明 `Ares=yes`，并附上其支持功能所需的任何资产。

## Ares 设置 <a id="the-ares-setting"></a>

Ares 在原版中没有自己的总开关：挂载 `ares.mix` 就会启用它。VERA 沿用 NPatch 的三层：游戏数据总开关、下方的启动设置，以及自动键检测。

```ini
[General]
Ares=yes
```

`[General] Ares=` 是数据总开关。`yes` 即使没有 Ares 键也按默认值启用 Ares；`no` 即使有键也保持关闭；缺省时由键决定。该键只是普通读取，因此它本身的存在从不会开启 Ares；当它作出决定时，日志会点名它。即使 `Ares=no`，已挂载的 `ares.mix` 仍会启用 Ares：它的 INI 已按 Ares 方式读取。

**选项 → 游戏选项 → Ares**（`VERA.INI` 中的 `[VERA] Ares=`）选择一次启动如何对待 Ares。与 mod 一样，它在启动时读取，并保持到下一次启动：

| 设置 | 作用 |
| --- | --- |
| **自动**（默认） | 选中的 mod 声明 `[Extensions] Ares=yes`，或挂载 `ares.mix` 时，启动即获得 Ares 读取。否则，规则、模式或地图中的 Ares 键会启用其支持的运行时行为。 |
| **开启** | 每个游戏都是 Ares 游戏，如同其 mod 自带 `ares.mix`：INI 以 Ares 语法和 `[#include]` 加载，规则按 Ares 方式读取，Ares 也会作用于原版游戏。即使选择 **不使用模组**，安装中的 `ares.mix` 也会挂载，因此仅靠一张地图就能使用这一切。 |
| **关闭** | `ares.mix` 保持不挂载，Ares 键不会开启 Ares。声明需要 Ares 的 mod 会被拒绝，并提示玩家选择自动或开启后重启。 |

开启时，凡是 Ares 本身会改变的地方，原版游戏的玩法都会不同于 gamemd，例如[游戏性修复](ares-bugfixes.md)。`-SPAWN` 启动文件的 `[Settings] Ares=Auto|On|Off` 会替换该次启动的设置，`vera20k --probe --ares <setting>` 会报告此类启动对照的摘要。生效的启动策略在决定游戏时属于网络协议的一部分（[Networking](Networking.md#room-rules)）：关闭模式的玩家可与自动模式的玩家同玩原版游戏，仅当某个 Ares 键会为其开启 Ares 时才被拒绝。存档保留它启动时的答案。只有当游戏以相同方式（启用或不启用 Ares）读取 INI 时，存档才能载入；否则错误框会说明应改回哪个设置。

存档不记录 Ares 能力；来自带已退役 `ares` 功能的旧构建的存档无法加载。

Ares 可与每个构建都包含、并由游戏数据开启的 Phobos 和 NPatch 组合；每个已实现功能在它们存在时都必须继续工作。两个扩展触及同一原生位点的规则和模式见 [NPatch](npatch.md#cross-extension-compatibility)。

普通的选中地图离线加载中，Ares 的国家加载字段从保留的国家标识读取。`File.LoadScreenPAL` 和加载文本颜色在 Full_Init 之前绑定；背景文件名和 `LoadScreenText` 标签在其第二次主国家读取之后、Type 重置之前绑定。加载尝试会保留解析出的调色板直到退出，而不是重新打开稍后的国家调色板。`-SPAWN` 的离线路线通过同一读取器接纳国家，而不重放缓存的 shell 设置，也不消耗 PortPool RNG 抽取。战役、观战者和生成地图的呈现保留现有路径；国家行旗帜和状态使用国家呈现链，此支持不保证整帧一致。

离线 `-SPAWN` 战役启动时，每个游戏都独立于战役记录 0，传递客户端的显式 `Scenario`，就像上游生成器的 `StartScenario(ScenarioName, 1, 0)` 调用那样。第一条记录始终保留，即使其创作场景不同，也提供真实 CD、最终影片和续作身份。`CampaignID` 和 `Side` 不选择原版数组条目；空目录在读取种子之前就失败。以 Ares 方式读取的游戏还接受字节宽的战役 `Side` 元数据，其他游戏则保留 Side 0/1 准入。这不会改变 VERA 菜单中的指定战役。[原生前缀控件](../../tools/input_oracle/campaign_start_prefix.md) 演示文件名/索引/CD 的独立性；它们不认证已安装的旧版 mod 生成器、完整任务加载或所有下游战役扩展。

支持的扩展：

- [地面、空中和建筑 EMP](ares-emp.md)（每个 `Foot` 移动者，包括隧道，人类或 AI，矿工，坠落和精神控制的受害者，每种易感 EMP 建筑及其工厂、缺口、超级武器、PowersUnit、克隆、棱镜和取消部署效果，坦克掩体豁免，以及玩家矿车和基地警告；团队成员和生成器见[弹头残留](ares-warhead-residuals.md)）
- [水与陆类型转换](../../src/sim/game_entity/type_conversion.rs)：`Convert.Water` 适用于水面或海滩；`Convert.Land` 适用于陆地和桥梁。它使用与脚本动作 68 相同的就地转换所有者，保留对象标识，并忽略等于当前类型的目标。
- [自定义装甲](ares-custom-armor.md)
- [补充字符串表](../../tools/rules_oracle/ares_csf.md)，由游戏加载与默认的 `asset csf-get` / `csf-grep` 查询共享（Ares 游戏为 `--ares On`）。
- [每种类型的 SHP 建筑调色板](ares-building-palettes.md)
- [SHP 车辆美术](../../src/app/presentation/instances/shp.rs)：`Facings=` 超过 8 个（车体分段和炮塔块）、`WaterImage=` 类型的帧与炮塔，以及炮塔车体前绘制的阴影（`Ext/Techno/Hooks.Art.cpp`）。武器的 `Anim=` 列表有 8 个或更多时，按相同朝向选择其枪口动画（[fire_coord.rs](../../src/sim/combat/fire_coord.rs)）
- [移动 Alpha 灯](../../src/sim/world/alpha_shape.rs)：`AlphaImage=` 的光芒跟随其 Techno、地形、子弹和动画，并在物体隐身、停用、未供电或在地下时消失，同时绘制 Techno 当前朝向的帧（`Ext/Techno/Hooks.Alpha.cpp`）。与 Ares 一样，玩家看起来隐藏的 Techno 不绘制光芒，因此带 `AlphaImage=` 的 `InvisibleInGame=yes` 灯会一直不亮，除非玩家拥有它（没有原版灯同时具备两者；原版 `TSTLAMP` 仍会发光）
- [PCX 侧边栏图标](ares-pcx-cameos.md)（`CameoPCX`、`AltCameoPCX`、`SidebarPCX`）
- [EVA 语音标签和阵营选择](ares-eva.md)
- [每种类型的晋升音效](ares-promotion-sounds.md)（`Promote.VeteranSound`、`Promote.EliteSound`）
- [地下挖掘效果](ares-subterranean.md)（`DigIn`、`DigOut`、`DigInSound`、`DigOutSound`）在原版隧道移动器上，每个构建都为选择它的 mod 移植
- [有限步兵弹药](../../src/sim/ammo.rs)：Ares 步兵重装调度在散射/开火后缀之前通过共享 Techno 重装所有者运行，每种武器 `Ammo` 在准入、扣除和重装之间共享一个计数（`Update_Reload 0x10047980`、`Fire_Ammo 0x10047910`、`CanFire_Ammo 0x100479B0`、扣除 `0x100441F0`）。
- 弹头阵营过滤：`AffectsOwner`（可空）和 `AffectsEnemies` 把共享接收器的盟友门扩展到仅动画伤害和普通命中（[读取器](../../src/rules/ares_warhead.rs)，安装的 Ares `TechnoClass_ReceiveDamage_Abilities 0x1004A950`、`CanTargetHouse 0x10051B70`）。
- [第四及以后阵营的默认值](ares-side-defaults.md)：机组人员、工程师、技术员、伪装、幸存者除数、AI 基地防御和计数、伞降列表/飞机、降落伞动画、工具提示和消息颜色，以及已注册阵营的 AI 触发令牌。得分画面、对话背景和 Hunter Seeker 发射保持独立。
- [国家呈现](ares-country-presentation.md)：`File.Flag`、`MenuText.Status`、`File.Taunt`、`ListIndex`、随机/AI 选择权重、ParentCountry 继承，以及 shell/合作模式的旗帜和状态消费者。观战者美术已保留，但还没有渲染器。
- [伞降覆盖](ares-country-paradrop.md)：超级武器自己的 `ParaDrop.*` 飞机（也包括车辆），然后是国家的 `ParaDrop.Types`、`.Num`、`.Aircraft` 和 `Parachute.Anim`，排在 SideExt 值之前。
- [国家 AI 发电厂](ares-country-powerplants.md)：`AI.PowerPlants=`，以及 AI 拼接一座发电厂时可在其能建造的发电厂之间抽取。
- [通用生产先决条件](ares-prerequisites.md)，含 `Prerequisite.Lists`、`Prerequisite.Negative`、`Prerequisite.RequiredTheaters` 和 `Prerequisite.StolenTechs`。
- [工厂来源限制](../../src/sim/production/can_build.rs)（`BuiltAt`、`Factory.ExplicitOnly`）和[国家计划资格](../../tools/rules_oracle/ares_factory_owners.md)（`FactoryOwners`、被禁止的国家和永久计划）。
- [车辆驾驶员](../../src/sim/vehicle_theft.rs)：`CanDrive`、国家 `CanBeDriven`、车辆盗窃和驾驶员替换，以及乘客和幸存者交接。[KillDriver](../../src/sim/vehicle_theft/driver_kill.rs) 尊重类型/等级保护、健康和概率门；无人驾驶的车体会停止行动，直到新驾驶员进入。`Foot` 的 `Operator` 要求会停用空车体，并在合格乘客进入时通过共享的电力/EMP 准入恢复它。建筑专用的 Operator 更新仍在此路径之外。每种类型的 `Survivor.*`、`Crew.TechnicianChance`、`Crew.EngineerChance` 和可空飞机 `Crashable` 共享现有的机组与安置所有者。这些路径在游戏运行 Ares 时生效。
- [扩展 IFV 模式](../../src/rules/gunner_turrets.rs)：炮手车辆读取超出原版十八个槽位的 `WeaponCount`，包括普通/精英武器、ART 射击偏移和 `WeaponTurretIndexN` 映射。`WeaponUINameN` 提供当前模式的完整工具提示名称。其他游戏保留原版边界和仅 FV 映射。炮管几何和 `TurretLocked` 保留[开火偏移所有者](../../src/rules/weapon_offsets.rs)中记录的单独支持限制。
- [类型选择组](https://ares-developers.github.io/Ares-docs/new/typeselect.html)：保留的 `GroupAs` 键在 T 轻按、按住 T 点击/框选和加选移除中共享类型 ID 的不区分大小写命名空间。`General/TypeSelectUseDeploy` 控制自动部署形态的种子。没有 Ares 的游戏中，两个标签都会被忽略，原版选择仍然有效。
- [NoManualFire](../../src/app/input/context_order.rs) 阻止普通的手动攻击；C4 和渗透仍不完整。
- [AttachEffect](ares-attach-effect.md)：地面弹头效果和类型自有效果、生命周期、动画、速度/火力/装甲/ROF 乘数、临时隐身和强制解除隐身。时间和空中受害者的收集仍在此链之外；手动游戏验收仍待完成。
- [GenericWarhead](ares-generic-warhead.md)
- [击杀赏金](../../src/sim/bounty.rs)：`Bounty`、`Bounty.Value` 按等级覆盖、`GivesBounty`、地图上的 `BountyEnablers`、带符号的钱包变化与可选浮动金钱标签。它们在游戏运行 Ares 时生效；其他游戏保留原版击杀路径。
- [HunterSeeker 发射与初始目标获取](ares-hunter-seeker.md)
- [阵营生存](ares-house-survival.md)
- [超级武器建筑门](ares-superweapon-building-gates.md)
- [超级武器金钱](ares-superweapon-money.md)
- [UnitDelivery](ares-unit-delivery.md)
- [武器光束、闪电和波视觉效果](ares-weapon-visuals.md)：`Beam.*`、`Bolt.Color1..3`、`Bolt.ParticleSystem`、`Wave.Color`、`Wave.Intensity`、`Wave.IsHouseColor`、`Wave.ReverseAgainst*` 和 `IsDetachedRailgun`。波保留自己的武器来计算射程和格伤害。TS 激光波（`Wave.IsLaser`、`Wave.IsBigLaser`）仍在此链之外。
- 弹头伤害修正和效果（[读取器](../../src/rules/ares_warhead.rs)）：`RelativeDamage.*`、`Culling.*`、`AllowZeroDamage`、`Damage.Deployed`、`DamageAirThreshold`、`CellSpread.MaxAffect`、`PreventScatter`、`Malicious`、`BridgeAbsoluteDestroyer`、`DeathWeapon.Suppress*`、`UnitLost.Suppress`、`DieSound.Override`、`VoiceDie.Override`、`Flash.Duration`、`IronCurtain.Flash`、`Temporal.HealthFactor`、`Temporal.WarpAway`、`IronCurtain.Duration`/`.Cap` 以及每种类型的 `IronCurtain.Modifier` 和 `ForceShield.Modifier`、`MindControl.Permanent`、`DisableWeapons.Duration`、`Sonar.Duration`、`InfDeathAnim` 和 `IonCannon.*`/`Ripple.Radius` 爆炸。这些效果的空中受害者和建筑的 `EVA.Lost` 通告仍在此链之外。
- [建筑渗透和破坏](ares-infiltration.md)：`SpyEffect.*`、`Saboteur`、`ImmuneToSaboteurs` 和间谍老练。揭示所有者的雷达视野和自定义间谍光标仍在此链之外。
- [隐身、PoweredBy、雷达干扰器和传感器阵列](ares-cloak-power.md)
- [超级武器通用键、Battery、Protect 和 SonarPulse](ares-superweapon-common.md)：充能消耗、`SW.AlwaysGranted`、`SW.Unstoppable`、EVA、消息和侧边栏文本键，以及 `SidebarPalette`。DropPod 和原版类型选项（Chronosphere、Dominator、Lightning 等）保持独立。
- [老练、学院、建造时间和克隆](ares-veterancy.md)：`Promote.*`、`Experience.*`、`Academy.*`、`BuildTime.*`、`FactoryPlant.Multiplier`、`Cloneable`、`ClonedAt`、`ClonedAs` 和 `CloningFacility`。
- [伊万炸弹、绑架者和武器附加项](ares-ivan-bomb-abductor.md)：安放武器产生的 `IvanBomb.*`、`Abductor.*`（含 `ImmuneToAbduction`）、`ApplyDamage`、`ProjectileRange` 与玩家的手动引爆（`IvanBomb.CanDetonate*`）。`Cursor.Attack*` 仍在此链之外。
- [建筑类型](ares-building-types.md)：高级废墟（`Rubble.*`）、`EngineerRepairable`、城市战斗和可突袭驻军（`UC.*`、`Bunker.Raidable`、`CanBeOccupiedBy`）、`IsPassable`、`EngineerDamage`、`EngineerAlwaysCaptureTech`，以及第二部分的出售、归还、降级、电源切换和停靠键。`SolidHeight`/`SolidLevel` 的射界阻挡仍在此链之外。
- [Techno 类型](ares-techno-types.md)：定制导弹（`Missile.*`）、重装和空弹药键、`Gattling.Cycle`、碾压伤害、狂暴射速、被动获取、`CivilianEnemy`、伤害烟雾和火花、`CrashSpin`、`PassengerTurret`、自愈率和战斗延迟、坠落率、`AirRate`、`NoManualUnload`/`NoManualEnter`、Desolator、牛和炸弹角色、电力消耗键和建筑重装。
- [超级武器原版类型](ares-superweapon-types.md)：Chronosphere 和 ChronoWarp（`Chronosphere.*`、`Chronoshift.*`）、核弹（`Nuke.*`、`NukeFlash.Duration`、`PreImpactAnim`）、心灵支配者（`Dominator.*`）和基因突变者（`Mutate.*`）的 Ares 处理器，以及 `Light.*`。建筑时间转移、SpyPlane 和闪电风暴（`Lightning.*`、`LightningRod.Modifier`）以及 EMPulse 和原版 EMP 炮任务在第 2–4 部分，第 5 部分是 DropPod 发射及其 AI 目标。
- [棱镜转发](ares-prism-forwarding.md)：`PrismForwarding.*` 网络，含支援武器、链和网络限制、伤害加成、充能延迟、盟友供能和支持破坏，以及激光、辐射束和电击束支援视觉。
- [触发事件和动作](ares-triggers.md)：事件 62..88 及 TechTypeExists 和 Player@X 查找、它们的伤害/击杀/聚光灯/绑架/超级武器提升位点，以及动作 98 和 146..149。逆向工程事件见[逆向工程](ares-reverse-engineering.md)。
- [泰伯矿、矿石和收割机](ares-tiberium.md)：TiberiumExt 治疗、爆炸和碎片键、泰伯矿伤害与治疗开关、`TiberiumProof`/`Remains`/`Spill`、爆炸收割机、收割机和奴隶矿工扫描、`RandomCrateMoney` 和 `RepairStopOnInsufficientFunds`。炼油厂储存（`Refinery.UseStorage`）、链式反应覆盖层和变异体生成随后；变异体合并首先需要原版移植。
- [射界和子弹类型](ares-line-of-fire.md)：使用 `SolidHeight`、`SolidLevel` 和 `AlliedSolidTransparency`、BulletTypeExt 的 `SubjectToBuildings`、`SolidLevel`、`SubjectToTrenches` 和 `BallisticScatter.*`、隐形冲击和弹片武器的 Ares 障碍行走。空爆分裂见[战斗与模拟钩子](ares-combat-sim-hooks.md)；伞降子弹仍在此链之外。
- [火风暴墙](ares-firestorm.md)：防火墙超级武器（`Type=Firestorm`）、带动画的 `Firestorm.Wall` 段、燃烧、可通行性、子弹拦截和出售门、`Firestorm*` 全局变量以及触发动作 92/93。切换后的区域重建和战壕线见[建筑钩子](ares-building-hooks.md)；没有 Ares 函数会引发 FirewallToggle 事件。
- [鼠标光标](ares-cursors.md)：`[MouseCursors]` 列表含九个 Ares 光标，Techno、武器、建筑和超级武器类型的每个 `Cursor.*` 键，以及战术地图与雷达上的动作覆盖。
- [键盘命令](ares-commands.md)：TogglePower 命令及其装备的电源模式、FPSCounter 命令和战场左下角显示的版本说明，以及 VERA 无对应项的调试命令。
- [游戏性修复](ares-bugfixes.md)：Misc/Bugfixes 钩子，每个都列为已移植、表现层、等效或不适用，包括仅 Find 的类型列表读取器（没有注册表持有的列表名会被丢弃）。
- [动画和粒子扩展](ares-anim-particles.md)：`Damage.Delay`、动画 `Weapon`、`SpawnsParticle.Range*`、气体 `DamageRange` 和 ParticleSystemExt、Ares 自己的烟雾、火花和轨道炮模拟及其 Air 之后的绘制。
- [其余 Techno 钩子](ares-techno-hooks.md)和[建筑、阵营、步兵和 SWType 钩子](ares-building-house-hooks.md)：每个钩子的处理方式，包括治疗者、缺口和聚光灯钩子、等级免疫、AI 基地计划和单位选择器修复、电源切换和 EMP 供电，以及步兵死亡动画所有者。
- `report/ini_coverage.tsv` 的最后一批 ExtData 键。[RulesExt 通用键](ares-techno-hooks.md#rulesext-general-keys)和[表现层键](ares-techno-types.md#presentation-keys)列出了已接线的消费者（空袭音效、`EnemyUIName`、门和关门音效、子弹 `AnimLength`、`InfantryElectrocuted`、`EnemyWrench`、`DiskLaserAnimEnabled`、`AIFriendlyDistance`、`StartInMultiplayerUnitCost`、`CameoPalette`）以及机制仍然缺失的键（见[剩余工作](ares-remaining.md)）。
- [战斗与模拟钩子](ares-combat-sim-hooks.md)：Ares 的单元格扩散行走、EMP 建造过滤器、`LaserThickness` 和 TS 激光波（`Wave.IsLaser`、`Wave.IsBigLaser`）、时间转移验证、建筑的自由单位、工厂交接、DropPod 队伍飞机、子弹 `Splits` 和空爆、`StartInMultiplayer.Types` 和 `.WithConst`、飞机 `Dock=` 点击、HunterSeeker 飞行和地形火力。
- [建筑钩子](ares-building-hooks.md)：`Wall=` 任意墙查询、墙上的门、战壕线和战壕穿越（事件 0x60）、自定义地基标记、Ares 隧道（`[TunnelTypes]`、`Tunnel=`）、`Passengers.Allowed` 和 `Passengers.Disallowed`，以及火风暴区域重建。
- [逆向工程、单位出售和秘密实验室](ares-reverse-engineering.md)：粉碎机逆向工程及其触发事件和 `SpyEffect.UndoReverseEngineer`、在仓库上的 `UnitSell`/`Unsellable` 出售、带 `ProduceCashDisplay` 的 ProduceCash 重做，以及 `SecretLab.*`。
- [运输和载荷](ares-transports.md)：`InitialPayload.*`、`Convert.Deploy`、出售和捕获时医院/军械库的驱逐、Carryall 吊索（`Carryall.Allowed`、`Carryall.SizeLimit` 和 3.0 投放钩子）、飞机运输上的 `Passengers.Allowed`/`.Disallowed`，以及覆盖原版突击的 `Assaulter.Level`（[dormant-stock-rules.md](dormant-stock-rules.md#assaulters)）。
- [弹头、AI 和 Techno 残留](ares-warhead-residuals.md)：铁幕的空中受害者、EMP 和 AttachEffect、PoweredBy 队伍、Spawn 和 Slave 更新、`TeamRetaliate`、`AIInnerBase`、`EVA.Lost`、Fly 和 Jumpjet 受害者的 EMP，以及 `CanMakeStuffUp` 抽取。
- [侧边栏和界面钩子](ares-sidebar-ui-hooks.md)：无图标限制、Ares 图标插入和顶行、Shift 单击批量生产、额外的字符串表和 `NOSTR:` 标签。
- [辐射类型](ares-radiation.md)：Ares 3.0 从不加载 `[RadiationTypes]`；它的雪地地形钩子是唯一生效的辐射钩子。
- [随机地图生成器](ares-rmg.md)：对话框中的 Archipelago 和 Desert、Urban Areas 框和 Surprise Me、`GenerateUrbanAreas` 和 `[Urban]` 列表、带道路、建筑、`Foot` 和广场的城市区域，以及桥梁、路端和 `Medians` 修复。
- [有意跳过的钩子](ares-skipped-hooks.md)和[剩余工作](ares-remaining.md)。
- [INI Include 和继承](ini-directives.md)。只读的 `asset ini-expand` 探针在每个构建中都可用。
- [INI 语法](ares-ini-syntax.md)：每次 INI 加载的 `+=` 键、`[Child]:[Base]` 段与后者胜出的重复键，包含文件会加载进列出它们的 INI。
- [扩展的作者阵营盟友列表](../../tools/input_oracle/ares_allies_reader.md)。

## VERA20K 移植贡献

Rust 移植是个人对 VERA20K 的贡献；GitHub 用户名标出承载每条链的已合并拉取请求：

- **zzzzzzzh123** — 选择加入的构建能力本身、EMP（及其动力防御分支）、水/陆类型转换和脚本 68、自定义装甲、补充字符串表、每种类型的建筑调色板、EVA 语音标签、国家加载美术和文本、通用生产先决条件、`FactoryOwners`、车辆驾驶员和 KillDriver、扩展 IFV 模式、类型选择组、NoManualFire、Ares AttachEffect 链（地面弹头效果、附加装甲/火力/速度/重装、自附加隐身效果、强制解除隐身、动画弹头和资产、弹头阵营过滤）、HunterSeeker、阵营生存、零费用和初始/虚拟超级武器充能、扩展阵营盟友列表、步兵重装和每种武器弹药成本、每种类型的晋升音效，以及击杀赏金。
- **baixiong443** — GenericWarhead、超级武器建筑门、单级和两级超级武器费用与奖励、UnitDelivery，以及 INI 包含和继承（含 ra2-mono 的 `IniFile` 改编）。
- **1372704087** — 通过 SideExt 的第四阵营默认值、国家呈现、国家伞降覆盖和国家 AI 发电厂，以及继承 INI 的扩展预算。
- **hrusten** — Ares 超级武器掩码/AI 模式的原生读取器遍历、赏金标签的原生槽位，以及加载游戏后仍保留的辐射衰变时钟修复。
- **EncoreAlpha** — 保留的 `EMPulseWarhead` 规则状态。
- **libi** — 武器光束、闪电和波视觉效果、弹头伤害修正和效果（铁幕持续时间、永久控制、武器禁用、离子炮）、建筑渗透和破坏、隐身、PoweredBy、雷达干扰器和传感器阵列、带 Battery、Protect 和 SonarPulse 的通用超级武器键、老练、学院、建造时间和克隆、伊万炸弹和绑架者、建筑和 TechnoType 键，以及 Chronosphere、核弹、支配者、基因突变者、SpyPlane 和闪电风暴超级武器类型，含建筑时间转移、棱镜转发、触发事件和动作、泰伯矿和收割机、射界、EMPulse、火风暴墙、鼠标光标、Misc/Bugfixes 钩子、动画和粒子扩展、其余 Techno/建筑/阵营/步兵钩子、最后一批 ExtData 键，以及战斗、建筑、隧道、DropPod、逆向工程、运输、炼油厂储存、秘密实验室、先决条件列表和侧边栏链。

## 原始项目与作者

VERA20K 是一个独立的 Rust 重新实现。它不加载 `Ares.dll`，也不重新分发 Ares 二进制文件。支持的行为遵循 [Ares 3.0 文档](https://ares-developers.github.io/Ares-docs/)、已安装 DLL 与 Ares 源代码。VERA20K 的一部分 Ares 支持译自该源代码，包括从 Ares 3.0 DLL 恢复的源码，并保留 Ares 版权声明和[许可证](https://github.com/YuriPlanet/vera20k/blob/main/LICENSES/Ares.txt)。

本产品包含由 Ares 贡献者开发的软件。

Ares 由 **pd** 于 2007 年创建，由 [The Ares Contributors](https://ares-developers.github.io/Ares-docs/credits.html) 开发：

- 当前开发者：**AlexB**。
- 过去的开发者：**pd**（创建者）、**DCoder**、**Renegade**、**Electro**、**Marshall** 和 **Graion Dilach**。
- 贡献者：**Gluk-v48**（高级废墟扩展）、**Marshall**（棱镜转发、Launch Base 和 YR 非官方 1.002 迷你补丁）和 **A Mystery Guest**（新动力单位逻辑）。
- 合作者：**Nighthawk**（项目经理）、**Steel Mirage**（文档）、**Graion Dilach**（用户支持和大使）、**Speeder**（宣传材料）、**Starkku**（FinalAlert 支持）、**Project z Zomboid**（中文翻译）和 **Kik0u**（法文翻译）。

Ares 没有为这里移植的功能逐键公布作者，因此本页归功于项目及其开发者，而不是虚构个人所有者。官方 [Ares credits](https://ares-developers.github.io/Ares-docs/credits.html) 列出了其余的测试人员和社区成员。

English: [Ares compatibility](../en/ares.md)。
