---
layout: default
title: "可选的 Phobos 兼容性"
lang: zh-CN
---

# Phobos 兼容性

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

所有版本的 VERA20K 都包含[支持列表](#supported-extensions)中的 Phobos 扩展。这些功能由 Rust 实现，无需加载 `Phobos.dll`。各功能页面列出了支持的配置项和使用限制。

<a id="the-phobos-switch"></a>
## Phobos开关

在**选项 → 游戏选项 → 扩展 → Phobos** 中设置开关，对应 VERA.INI 中的 `[VERA] Phobos=`。选择**开启**会启用受此开关控制的功能、其默认值以及 [Fix Original Gameplay Bugs](../en/original-bug-fixes.md) 中列出的 Phobos 引擎修复，选择**关闭**会停用这些功能。`CenterPauseMenuBackground` 和 `BuildingProductionQueue` 等设置独立生效。

模组也可以在 `mod.ini` 中声明 `[Extensions] Phobos=yes`。玩家设置为**自动**时，本次启动会启用 Phobos；若设置为**关闭**，VERA20K 会拒绝该模组并说明如何重新开启，不会修改已保存的选项。`-SPAWN` 启动文件中的 `[Settings] Phobos=Auto|On|Off` 会替换本次启动的设置，`vera20k --probe --phobos <setting>` 会报告对应的规则摘要。

默认的**自动**模式按以下顺序判断。

1. 如果 `[General]` 中设置了 `Phobos=yes`，则开启 Phobos。设置为 `Phobos=no` 则关闭。
2. 如果没有设置这一项，VERA20K 会在规则、美术配置、游戏模式或地图中查找已支持的 Phobos 专用配置项或取值。例如，`Locomotor=Drive` 使用了 Phobos 的别名，会开启 Phobos。Ares 也会读取 `AllowParallelAIQueues`，所以单独设置这一项不会开启 Phobos。

日志中可能会出现 `Phobos plays in this game: [GlobalControls] ForbidParallelAIQueues.Building is a Phobos key`。使用原版数据和默认设置时，Phobos 保持关闭。

存档和回放会保留处理后的规则。联机时，各方通过 `settings.phobos` 和约定的 INI 保持设置一致，详见[联机说明](Networking.md)。Phobos 可以独立使用，也可以和 [Ares](ares.md)、[NPatch](npatch.md#cross-extension-compatibility) 一起使用。

### 自动模式可识别的扩展示例

- [Parallel AI queue limits](phobos-parallel-ai-queues.md)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)
- [AI spare power](phobos-power-surplus.md)
- [单位耗电](phobos-unit-power.md)
- [Target zone scan](phobos-target-zone.md)
- [目标扫描与警戒范围](phobos-guard-range.md)
- [武装建筑警戒重试延迟](phobos-guard-retry-delay.md)（`[General] BuildingGuardRetryDelay` 与 BuildingType 的 `GuardRetryDelay`）
- [小队成员视为其他类型](phobos-team-member-considered-as.md)
- [矿车控制](phobos-harvester.md)（`Harvester.CanGuardArea`、`HarvesterDumpAmount`、`HarvesterDumpRate`、`HarvesterLoadRate`、`HarvesterScanAfterUnload`）
- [储存的矿石类型](phobos-harvester.md#储存的矿石类型)（`Storage.TiberiumIndex`）
- [全局默认值](phobos-global-defaults.md)（`[CombatDamage] Warhead.PreventScatter`、`[AudioVisual] LeptonMindControlOffset` 与 `MindControlRingOffset`）
- [钻地移动高度与速度](phobos-subterranean.md)（`[General]` 与每类型 `SubterraneanHeight` / `SubterraneanSpeed`）
- [电厂增强器](phobos-power-plant-enhancer.md)
- [建筑受损音效开关](phobos-disable-damage-sound.md)
- [围墙链式伤害](phobos-adjacent-wall-damage.md)（`[CombatDamage] AdjacentWallDamage=` 替换原版传给相连邻格的 200 点伤害）
- [Airstrike flare](phobos-airstrike-flare.md)
- [Airstrike 目标资格](phobos-airstrike-targets.md)
- [AlternateFLH 空间选择](phobos-alternate-flh.md)
- [建筑提供的自愈](phobos-self-heal.md)
- [弹头自伤](phobos-allow-damage-on-self.md)
- [建筑类型选择](phobos-building-type-selectable.md)
- [步兵自动部署](phobos-infantry-auto-deploy.md)
- [初始生命值与克隆生命值](phobos-initial-strength.md)（科技类型的 `InitialStrength` 与建筑类型的 `InitialStrength.Cloning`）
- [简单部署载具部署与收起时的弹药变化](phobos-ammo-add-on-deploy.md)
- [按类型的空降仓](phobos-drop-pod.md)
- [子机断电与导弹落点](phobos-spawner-controls.md)（`Powered.KillSpawns` 与 `MissileSpawnAttackCell`）
- [炮塔与炮管后坐抑制](phobos-turret-recoil.md)（武器上的 `TurretRecoil.Suppress`）
- [武器战斗参数](phobos-weapon-keys.md)（`ROF.RandomDelay`、`DiskLaser.Radius`、`Bolt.Disable1..3`、`Bolt.Arcs` 与 `AmbientDamage.Warhead`/`AmbientDamage.IgnoreTarget`）
- [弹头闪光规则与战斗光照](phobos-warhead-combat-light.md)（`[AudioVisual] CombatLightDetailLevel`/`CombatLightDetailLevel.CheckColored` 与按弹头的 `CombatLightDetailLevel`、`CombatLightDetailLevel.CheckColored`、`CombatLightChance` 和 `CLIsBlack`）
- [向自身位置自动开火与复仇武器](phobos-autofire-revenge.md)（`AutoTargetOwnPosition`/`.Self`、`RevengeWeapon` 与 `SuppressRevengeWeapons`）
- [运输机装载](phobos-dropship-loadout.md)（`[Basic] DropshipLoadout.*`，动作 901）

<a id="supported-extensions"></a>
## 扩展页面索引

- [AI 基地建造键](phobos-ai-base-building.md)
- [图像交换](phobos-art-image-swap.md)（`[General] ArtImageSwap`）
- [残血减速](phobos-damaged-speed.md)（`[General]`/`[TechnoType] DamagedSpeed`）
- [自定义 pip 尺寸与帧](phobos-pip-scale.md)
- [按 IFV 模式类型选择](phobos-ifv-type-select.md)（`TypeSelectUseIFVMode` 全局与用户端开关，以及载具的 `WeaponGroupAsN`）
- [按飞行器类型设置 CurleyShuffle](phobos-aircraft-curley-shuffle.md)（`AircraftType` 的可空覆盖，未设置时继承全局攻击间隙换位开关）
- [信标放置](phobos-beacon-placement.md)
- 活着离开地图的单位（例如被巨型乌贼抓住的船、降落到母舰上的飞机）只算看不见（钩子 `0x5F530B`）：同一所属方的单位，以及所属方在该处有探测范围的单位，仍把它当作目标
- [自定义水面尾迹](phobos-custom-wake.md)
- 坡道倾角：车辆在四种直坡上倾斜得更平缓（21 度，原为 29 度），与普通转角坡一致。车辆炮口，以及从这种坡面弹起的毒气、碎片和炮弹，也按同一角度计算
- [VXL 碎片数量限制与 Voxel 碎片的落水行为](phobos-voxel-debris.md)
- [战机攻击时强制地面单位散开](phobos-firing-force-scatter.md)
- 建筑内的步兵选目标时，只按 `OccupyWeaponRange=` 而不是枪的射程来评分，因此优先打更近的目标（钩子 `0x70CF6F`）；能打多远不变
- [开火动画更新](phobos-firing-anim-update.md)（`[AudioVisual] FiringAnim.Update`、`[WeaponType] Anim.Update`）
- [激光 Z 深调整](phobos-laser-z-adjust.md)（`[AudioVisual] LaserZAdjust`、`[WeaponType] LaserZAdjust`）
- 船厂瞄准点：射向建筑的炮弹和攻击指示线瞄准其 `TargetCoordOffset=` 指定的点（原版规则中为三座船厂），而不是建筑中心
- [激光尾迹（LaserTrail）](phobos-laser-trail.md)（`[LaserTrailTypes]`、`LaserTrailN.*`、`LaserTrail.Types`）
- [降落动画和坠毁时的旋转](phobos-fly-landing-and-crash-spin.md)
- [跳跃喷气单位的爬升和转向](phobos-jumpjet-climb.md)
- Jumpjet 倾斜：降落后的 Jumpjet 车辆随所在坡面倾斜，受爆炸震动时会摇晃，射击的发出点也随之变化。被击落时仍只有设置了 `TiltCrashJumpjet=yes` 的单位会翻滚
- [弹头覆盖目标 Jumpjet 属性](phobos-jumpjet-overrides.md)
- [移动时保留目标](phobos-keep-target-on-move.md)
- [弹头动画](phobos-warhead-animation.md)
- [弹头生效条件](phobos-warhead-trigger-conditions.md)（生命值阈值、等级、中立目标与 `EffectsRequireVerses`）
- [Custom radiation types](phobos-custom-radiation.md)
- 已在坠落或沉没的单位，被辐射直接伤害打掉最后的生命值时，那一帧仍会继续坠落或下沉（钩子 `0x4D7431`）
- [Shields](phobos-shields.md)（伤害吸收、护盾条、护盾色调、破坏、重生和自我修复）
- [自定义单位染色](phobos-techno-tint.md)（TechnoType 的 `Tint.Color`、`Tint.Intensity` 与 `Tint.VisibleToHouses`）
- [Custom ore spawners](phobos-ore-spawners.md)
- [地形动画扩展与地形摧毁特效](phobos-terrain-animation.md)（非生成器的 `IsAnimated`、`AnimationLength`、`DestroyAnim` 与 `DestroySound`）
- [地形对象的损伤帧、倒塌动画与可通行/可建造](phobos-terrain-objects.md)
- [地形对象的小地图颜色与自定义色盘](phobos-terrain-radar-palette.md)（`MinimapColor` 与 ART 的 `Palette`）
- [Custom gather animations](phobos-harvester-gather-animations.md)
- [自定义空降任务](phobos-paradrop-missions.md)（步兵与载具的 `ParadropMission`、`AIParadropMission`）
- [空投投放间隔](phobos-paradrop-delays.md)（空投飞机两次投放之间的 `ParadropDelay`、`ParadropEndDelay`）
- [矿石阶段动画隐藏](phobos-hide-if-no-ore-threshold.md)
- [矿场多运行动画](phobos-refinery-active-anims.md)（`Refinery.UseNormalActiveAnim` 改用普通建筑的动画槽）
- [部队回收站扩展](phobos-grinder-extras.md)（准入、音效、累计退款武器与 Build #36 移除的退款显示）
- [建筑建造中的 ZShapePointMove](phobos-zshape-point-move-buildup.md)（`ZShapePointMove.OnBuildup` 让建筑在建造或出售时保留 Z 形偏移）
- [建筑部署开火](phobos-building-deploy-fire.md)（`DeployFire`、`DeployFireWeapon` 与 `DeployFireDelay` 让建筑在 `Unload` 对自身格开火）
- [建造期间禁用 AlphaImage](phobos-building-no-alpha-image-on-buildup.md)（全局与建筑类型 `NoAlphaImageOnBuildup` 在建造动画期间隐藏 AlphaImage）
- [自定义出售建造动画长度](phobos-sell-buildup-length.md)（`SellBuildupLength` 改变被出售的 `UndeploysInto=` 建筑播放多少帧建造动画）
- [自定义盖特降档逻辑](phobos-rate-down.md)（`RateDown.Delay`、`RateDown.Reset` 与 `RateDown.Cover.*` 自定义盖特降档）
- [工厂限制与 MultipleFactory](phobos-factory-plant-restrictions.md)（`ExcludeFromMultipleFactoryBonus` 与 `FactoryPlant.AllowTypes`/`DisallowTypes`/`MaxCount`）
- [泰伯利亚藤蔓与藤蔓洞](phobos-veins-weeds.md)（`Weeder=` 采集与储存、侧边栏藤蔓总量、`UseWeeds` 超武，以及 TS 藤蔓洞的生长、收缩、嘴部状态、喷气与攻击动画）
- [RevealToAll 半径](phobos-reveal-to-all-radius.md)（`RevealToAll.Radius` 指定揭示的半径）
- [吊运拾起语音](phobos-voice-pickup.md)（`VoicePickup` 替换吊运载具时的 VoiceMove）
- [Digital display](phobos-digital-display.md)（健康栏附近的数字健康/弹药/货物/计时器值）
- [Placement preview](phobos-placement-preview.md)（放置时构建艺术品和网格半透明）
- [自定义军衔](phobos-custom-insignia.md)（`[InsigniaTypes]`、每类型形状与帧、炮塔/载员变体及绘制偏移）
- [坠落伤害](phobos-falling-damage.md)（桥梁坠落的 `FallingDownDamage`，含陆地/水面及 EMP 变体）
- 桥梁附近的爆炸：范围伤害及其造成的车体摇晃在爆炸半径内会同时作用于高桥桥面和桥下的单位。原版只作用于弹药爆炸所在的一侧
- 爆炸与低空单位：正在起飞或降落的单位，受到离地爆炸时只受一次伤害。原版可能伤害两次，一次按飞行单位，一次按其所在格子里的单位
- 岸边的鱼雷：`Level=yes` 的弹离开水面后，比原版晚一步爆炸，落点略微靠里（钩子 `0x468C86`）
- [Infantry auto deploy](phobos-infantry-auto-deploy.md)（`InfantryAutoDeploy` 用于类似 AI GI 的步兵）
- [简单部署载具部署与收起时的弹药变化](phobos-ammo-add-on-deploy.md)（`Ammo.AddOnDeploy` 在简单部署或收起完成时改变载具类型的弹药）
- [按类型的空降仓](phobos-drop-pod.md)（`DropPod.*` 覆盖飞行、落地、武器与外观，含 `HitLandOnly`）
- [固定载具](phobos-fixed-vehicles.md)（`Speed=0` 让载具类型拒绝移动和车体转向）
- [无炮塔载具冷却时转向目标](phobos-no-turret-track-target.md)（`NoTurret.TrackTarget` 在武器冷却期间转动无炮塔车体）
- [Fly wobble switch](phobos-fly-no-wobbles.md)（`FlyNoWobbles` 对于 `Locomotor=Fly`，每种类型和全局）
- [增援飞机生成设置](phobos-reinforcement-aircraft-spawn.md)（`SpawnFromEdge`、`RetreatToEdge`、`SpawnDistanceFromTarget` 与 `SpawnHeight` 用于侦察机、伞兵和空袭）
- [沉船规则](phobos-sinking.md)（`Sinkable`、`SinkSpeed` 与 `Sinkable.SquidGrab` 控制水面载具的沉没）
- [载具摧毁动画选择](phobos-destroy-anim-random.md)（`DestroyAnim.Random` 决定被毁载具的死亡动画按朝向选择，还是抽一次 Scenario 随机数）
- [维修费用精度](phobos-fix-repair-step-cost.md)（`FixRepairStepCost` 把一步维修费用摊在 `Strength / RepairStep` 的小数步数上）
- [任务结束移动判定](phobos-ready-to-next-mission-moving-check.md)（`ReadyToNextMission.MovingCheck` 允许移动中的单位接下一个任务）
- [停止命令](phobos-stop-order.md)（停止会结束攻击移动、区域警戒和部署武器的发射，飞机与 Jumpjet 不再迟疑）
- [建筑连发、路径点与克隆电力](phobos-building-firing-waypoints.md)（`IsAnimDelayedBurst`、`BuildingWaypoints` 与 `Cloning.Powered`）
- [Centred pause-menu background](phobos-center-pause-menu.md) (`uimd.ini [Sidebar] CenterPauseMenuBackground`)
- [Building production queue](phobos-building-queue.md)（排队建筑物并在放置后开始下一个）
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)（最后一站销售/狩猎切换和 MCV 部署重组）
- [Parallel AI queue limits](phobos-parallel-ai-queues.md)（按类别和按类型的 AI 克隆禁止）
- [AI spare power](phobos-power-surplus.md)（`[AI] EnablePowerSurplus`在AI基地规划中保留`PowerSurplus`备用电源）
- [单位耗电](phobos-unit-power.md)（`UnitPowerDrain`让在场的步兵、载具和飞机用各自的`Power=`参与所属玩家的电力）
- [Target zone scan](phobos-target-zone.md)（`TargetZoneScanType`让狩猎单位和 Phobos 攻击脚本动作在其移动区域外挑选目标）
- [目标扫描与警戒范围](phobos-guard-range.md)（`AreaGuardRange` 在区域警戒时替换 `GuardRange`，`MaxGuardRange` 为加倍后的扫描范围封顶）
- [索敌延迟与首帧分散](phobos-targeting-delay.md)（`[General]` 与各类型的 `...TargetingDelay` 按阵营取值，`DistributeTargetingFrame` 分散出生单位的首次索敌）
- [火焰粒子目标与气体漂浮](phobos-particle-rotation-gas.md)（粒子系统的 `AdjustTargetCoordsOnRotation`，以及气体粒子类型上的 `Gas.MaxDriftSpeed`）
- [武装建筑警戒重试延迟](phobos-guard-retry-delay.md)（`BuildingGuardRetryDelay` 全局与 `GuardRetryDelay` 按建筑类型替换武装 `Mission_Guard` 的 AARate 等待）
- [小队成员视为其他类型](phobos-team-member-considered-as.md)（`TeamMember.ConsideredAs` 让地图上已有的单位在 AI 与“创建作战小队”招募时顶替列表类型的 TaskForce 条目）
- [建造上限组](phobos-build-limit-group.md)（`BuildLimitGroup.Types`、`Nums`、`Factor`、`ContentIfAnyMatch`、`NotBuildableIfQueueMatch` 与 `ExtraLimit.*`）
- [矿车控制](phobos-harvester.md)（`Harvester.CanGuardArea`、`HarvesterDumpAmount`、`HarvesterDumpRate`、`HarvesterLoadRate`、`HarvesterScanAfterUnload` 控制矿车的警戒、卸矿与采矿）
- [储存的矿石类型](phobos-harvester.md#储存的矿石类型)（`Storage.TiberiumIndex` 让 `Refinery.UseStorage` 建筑存入指定矿石槽）
- [部署方向与动画](phobos-deploy-direction.md)（`DeployDir`、`DeployingAnims`、`DeployingAnim.*` 与 `IsSimpleDeployer.*` 控制载具部署）
- [自定义着陆朝向](phobos-landing-direction.md)（每架飞机的 `LandingDir`、每个停靠位的 `AircraftDockingDirN`，以及用 `AircraftDockingDir.DefaultToPoseDir` 控制回落到建筑朝向）
- [超时空传送与移动](phobos-chrono-teleport.md)（`ChronoSparkleDisplayDelay`、建筑闪光位置、前后硬直、单位级传送动画列表与 Teleport 延迟键）
- [自定义兵营出兵格](phobos-barracks-exit-cell.md)（建筑的 `BarracksExitCell` 替换原版首选格偏移，并把 `ExitCoord` 应用到实际选中的停靠格）
- [建筑变更所属时同步相链接单位](phobos-building-radio-link-sync-owner.md)（`BuildingRadioLink.SyncOwner` 的全局与按建筑开关，控制建筑换主时是否带走停靠或链接的单位）
- [免排队进出载具或建筑](phobos-no-queue-enter-unload.md)（`NoQueueUpToEnter`/`NoQueueUpToUnload` 让乘客免排队上下运输载具或进出可吸收建筑）
- [被心控单位的命令](phobos-captive-orders.md)（被心控的单位会继续原来的攻击移动）
- [飞机是否为运输机](phobos-is-a-loaner.md)（每架飞机的 `IsALoaner` 直接指定 UnLimbo 时的标志，未设置则沿用原版判定）
- [子机断电与导弹落点](phobos-spawner-controls.md)（`Powered.KillSpawns` 清空并击毁断电建筑的子机，`MissileSpawnAttackCell` 让子机导弹瞄准目标所在格子）
- 高桥旁的 V3 火箭发射车、无畏级战舰、雷鸣攻击潜艇和航空母舰：在桥边收到攻击命令时，会移到远离桥的格子再开火。原版会停在原地不动
- [部分原版与 Ares 语句的全局默认值](phobos-global-defaults.md)（`[CombatDamage] Warhead.PreventScatter=` 与 `[AudioVisual] LeptonMindControlOffset=` / `MindControlRingOffset=` 作为每类型键的默认值）
- [钻地移动高度与速度](phobos-subterranean.md)（全局与每类型 `SubterraneanHeight`、`SubterraneanSpeed`）
- [炮塔与炮管后坐抑制](phobos-turret-recoil.md)（`TurretRecoil.Suppress` 让开火的武器不进入原生后坐臂；后坐键本身是原生的）
- [铁幕与力场护盾：有机单位、染色与部署继承](phobos-invulnerability.md)（`[CombatDamage]`、`[AudioVisual]` 与 TechnoType 的 `IronCurtain.*` / `ForceShield.*`）
- [Superweapon sidebar](phobos-superweapon-sidebar.md)（左边缘超级武器图标、切换和位置热键）
- 触发动作 506：由地图触发在路径点处发射超级武器，所属方不必已获得它。参数依次为超级武器编号、所属方（`-1` 为随机玩家，`-2` 为中立方，`-3` 为随机人类玩家）和路径点
- [Prone movement speed](phobos-prone-speed.md)（`ProneSpeed` 用于爬行和非爬行俯卧步兵）
- [仅陆地副武器开火序列](phobos-wet-secondary-fire.md)（`SecondaryFireSequenceLandOnly` 让水上步兵不再播放 `SecondaryFire`／`SecondaryProne`）
- [Type select for buildings](phobos-building-type-selectable.md)（`BuildingTypeSelectable` 适用于每种建筑类型）
- [扩展的战机任务](phobos-extended-aircraft-missions.md)（路径点、水上目的地、Guard／AreaGuard／Attack Move、闭环巡逻、FastScramble 与 `ExtendedAircraftMissions.*` 全套键）
- [Timer blink colour](phobos-timer-blink-color.md)（`[AudioVisual] TimerBlinkColorScheme=` 命名 `[Colors]` 条目）
- [Missing cameo](phobos-missing-cameo.md)（`[AudioVisual] MissingCameo=` 适用于没有图标艺术的类型）
- [Power plant enhancers](phobos-power-plant-enhancer.md)（`PowerPlantEnhancer.*`输出增强、`PowerPlant.DamageFactor`和放置范围环）
- [建筑受损音效开关](phobos-disable-damage-sound.md)（`BuildingType` 的 `DisableDamageSound` 关闭自身与全局受损提示音）
- [自定义建筑过载充能逻辑](phobos-custom-overpower.md)（`Overpower.KeepOnline`、`Overpower.ChargeWeapon` 与 `ElectricAssaultLevel` 设置磁暴线圈充能阈值）
- [坦克碉堡增强](phobos-tank-bunker-improvements.md)（奇数占地使用占地中心、`BunkerStateUpdateDelay` 更新间隔与 `BunkerableAnyway` 准入放宽）
- [自定义维修厂](phobos-custom-unit-repair.md)（`Units.RepairRate`、`Units.RepairStep`、`Units.RepairPercent` 与 `Units.UseRepairCost` 调整维修厂、医院、装弹建筑与军械库的服务）
- [Warhead self-damage](phobos-allow-damage-on-self.md)（`AllowDamageOnSelf`每个弹头和全球，以及机载`DamageSelf`修复）
- [Projectile gravity](phobos-projectile-gravity.md)（`[Projectiles]` 条目中的 `Gravity=`）
- [自定义殉爆](phobos-explodes-customization.md)（`Explodes.KillPassengers` 与 `Explodes.DuringBuildup`，支持全局和每类型）
- [建筑物视为载具](phobos-considered-vehicle.md)（BuildingType 的 `ConsideredVehicle` 覆盖原版 `IsVehicle` 判定，影响选择、单位计数及被攻击/占领 EVA）
- [寄生单位水中解除](phobos-parasite-water-exit.md)（`Parasite.AllowWaterExit`，支持全局和每类型）
- [碾压倾斜与减速](phobos-crush-tilt.md)（`TiltsWhenCrushes.*`、`CrushForwardTiltPerFrame`、`CrushOverlayExtraForwardTilt`、`CrushSlowdownMultiplier` 与 `SkipCrushSlowdown`）
- [空爆、分裂与碎片](phobos-airburst-splits.md)（`Splits.*`、`Airburst.*`、`ClusterScatter.*`、`BallisticScatter.*` 与 `Shrapnel.*`）
- [Warhead decloaking](phobos-decloak-damaged-targets.md)（`DecloakDamagedTargets` 每个弹头和全局）
- [装填与射程内的重新隐形](phobos-recloak-reload.md)（潜艇、海豚和巨型乌贼在攻击途中会重新潜入隐形：`DecloakToFire=no` 的武器在装填期间或目标处于射程内时，都不再让开火者保持现形。雷鸣攻击潜艇使用鱼雷时同样如此。开火者随后隐形时，飞行中的炮弹仍算作它发射的）
- [仅在本地视野内屏幕抖动](phobos-local-screen-shake.md)（`ShakeIsLocal` 每个弹头和全局）
- [弹头碎片动画与数量限制](phobos-warhead-debris-anims.md)（每个弹头的 `DebrisAnims`、`Debris.Conventional`、`DebrisTypes.Limit` 和 `DebrisMinimums`，以及全局 `Debris.Conventional`）
- [自定义掀翻幅度](phobos-rocker-amplitude.md)（每个弹头的 `Rocker.AmplitudeMultiplier` 和 `Rocker.AmplitudeOverride`）
- [磁电拖拽弹头覆盖目标 Jumpjet 属性](phobos-jumpjet-overrides.md)（每个弹头的九个可空 `Jumpjet*` 键，由磁电坦克类 Jumpjet 拖拽应用）
- 磁电坦克吊起载具的瞬间，载具停止卸货，并且从这一刻到飞行的第一帧为止不占所在格，也不算在桥上（钩子 `0x710352`）。飞行第一帧会把它放回该格（原本在桥上的放到桥下），之后随升高离开，与没有 Phobos 时相同
- 步兵走到运输工具或 `Tunnel=` 建筑门口却被拒绝时，从下一帧起走开（钩子 `0x51D45B`）。原版让他当场起步，结果他可能停在门口不动，而他要去的格子一直被标记为有人占用。使用喷气背包或瞬移的步兵在两种情况下都会留在门口
- [自定义寄生与乌贼缠绕](phobos-parasite-grapple.md)（全局和按弹头的 `Parasite.GrappleAnim`、`Parasite.ParticleSystem`、`Parasite.DisableParticleSystem` 与 `Parasite.CullingTarget`）
- [Temporal 伤害与 Psychedelic 叠加](phobos-temporal-psychedelic.md)（全局和按弹头的 `Temporal.ApplyVersus`、`Temporal.ApplyMultiplier`、`Damage.Deployed` 与 `Psychedelic.StackingMode`）
- [战斗要塞内的超时空军团兵](phobos-temporal-psychedelic.md)（`OpenToppedWarpDistance=` 量到建筑边缘而不是中心，也不计高度）
- [Airstrike flare](phobos-airstrike-flare.md)（每个 TechnoType `LaserTargetColor` 和 `AirstrikeLineColor`，以及线深度修复）
- [AttachEffect](phobos-attach-effect.md)（`[AttachEffectTypes]`目录、弹头和TechnoType附加列表、统计乘数、色调、丢弃条件、过期/复仇/反射武器和武器侧门）
- [Critical hits](phobos-critical-hit.md)（每个弹头`Crit.*`机会，额外伤害，第二弹头和动画，`ImmuneToCrit`，等级能力）
- [Semantic locomotor aliases](phobos-locomotor-aliases.md)（`Locomotor=Drive` 和带括号的 CLSID 旁边的朋友）
- [Airstrike target eligibility](phobos-airstrike-targets.md)（每个TechnoType`AllowAirstrike`，每个弹头`AirstrikeTargets`，以及非建筑物的物体目标）
- [AlternateFLH 空间选择](phobos-alternate-flh.md)（`AlternateFLH5` 及以后的 Phobos 端口列表、`AlternateFLH.OnTurret` 与 `AlternateFLH.ApplyVehicle`、Unit `ExtraTurretCount`/`ExtraTurretOffsetN`/`BurstPerTurret`，以及嵌套开顶运输递归）
- [步兵趴下/部署开火 FLH](phobos-infantry-flh.md)（趴下/部署简单 FLH 键与每发连射行，以及 `GetSimpleFLH` 与 `LaserRT` 规则）
- [建筑提供的自愈](phobos-self-heal.md)（上限、玩家控制/盟友共享、`SelfHealGainType` 和自定义 `Pips.SelfHeal.*` 帧/偏移）
- [按所属方雷达隐形](phobos-radar-invisible-to-house.md)（`RadarInvisibleToHouse` 把原版 `RadarInvisible` 的隐藏像素限制到指定的所属方组合）
- [建筑的初始朝向](phobos-building-start-facing.md)（全局 `BuildingStartFacing`/`BuildingStartFacing.Random`，按建筑类型 `StartFacing`/`StartFacing.Random`）
- [飞机出厂与野外降落朝向](phobos-pose-dir-split.md)（`[AudioVisual] PoseDir.Production` 与 `PoseDir.Field` 分别决定出厂与野外降落的默认朝向）
- [箱子改进](phobos-crate-improvements.md)（`CrateOnlyOnLand`、`UnitCrateVehicleCap`、`FreeMCV.CreditsThreshold`，以及载具类型的 `CrateGoodie.RerollChance`）
- [心控基地车部署与范围圆弧可见性](phobos-controlled-mcv-radial-visibility.md)（`[General] AllowDeployControlledMCV`、`[AudioVisual] RadialIndicatorVisibility`）
- [目标选择过度优化开关](phobos-disable-targeting-overoptimization.md)（`DisableOveroptimizationInTargeting` 让环形扫描走完每一环，而不是在 `radius/4` 或 `radius/2` 停下）
- [接近目标时直接追击](phobos-approach-target-pursuit.md)（`ApproachTarget.PursuitTarget` 把目标本身设为目的地，`ApproachTarget.StopWhenInRange` 在射程内立即停下，含旧别名）
- [围墙链式伤害](phobos-adjacent-wall-damage.md)（`[CombatDamage] AdjacentWallDamage=` 决定围墙在倒数第二个受损阶段传给四个相连邻格的伤害）
- [武器战斗参数](phobos-weapon-keys.md)（`ROF.RandomDelay` 范围、`DiskLaser.Radius`、`Bolt.Disable1..3`/`Bolt.Arcs` 与 `AmbientDamage.Warhead`/`AmbientDamage.IgnoreTarget`）
- [多武器、武器语音与传送武器](phobos-multiweapon.md)（`MultiWeapon`、`MultiWeapon.SelectCount`、`MultiWeapon.IsSecondary`、`VoiceWeaponNAttack`/`VoiceEliteWeaponNAttack`、`WarpInWeapon`、`WarpInMinRangeWeapon`、`WarpInWeapon.UseDistanceAsDamage` 与 `WarpOutWeapon`）
- [弹头闪光规则与战斗光照](phobos-warhead-combat-light.md)（`[AudioVisual]` 与按弹头的 `CombatLightDetailLevel`/`CombatLightDetailLevel.CheckColored`，以及 `CombatLightChance` 和 `CLIsBlack`）
- [自定义电弧](phobos-electric-bolt.md)（`Bolt.Disable1/2/3`、`Bolt.Arcs`、`Bolt.Duration`、`Bolt.FollowFLH`，以及全局和按武器的 `EBoltZAdjust`/`EBoltZAdjust.ClampInitialDepthForBuilding`）
- [FireOnce 重置序列、充能炮塔间隔与飞机踢出乘客](phobos-fireonce-charge-kick.md)（`FireOnce.ResetSequence`、`ChargeTurret.Delays`、`KickOutPassengers` 与 `[General] AircraftWeapon.KickOutPassengers`）
- [被心控单位的自动攻击延迟](phobos-mind-control-threat-delay.md)（`[General]` 与按弹头的 `MindControl.ThreatDelay`）
- [心灵控制增强、自定义过载与变形重置](phobos-mind-control.md)（`MindControlRangeLimit`、`MindControlSize`、`MindControl.IgnoreSize`、`MindControlLink.VisibleToHouse`、`MultiMindControl.ReleaseVictim`、弹头 `MindControl.Anim`、`Overload.*` 与 `Convert.ResetMindControl`）
- [弹头移除、击杀、寄生与范围控制](phobos-warhead-removal.md)（`RemoveDisguise`、`RemoveMindControl` 及其静音全局键、`CanKill`、`RemoveParasite` 与 Allow/Disallow、`CellSpread.Cylinder`）
- [Nonprovocative 弹头](phobos-nonprovocative-warheads.md)（`[Warhead] Nonprovocative`）
- 桥上防空：高桥上的单位可以射击同一座桥上空的飞行单位。原版不允许开火
- [对友军施加狂暴](phobos-allow-berzerk-on-allies.md)（`[CombatDamage] AllowBerzerkOnAllies`）
- [火焰子动画与碎片水面撞击行为](phobos-anim-fire-and-water.md)（`Scorch=`/`Flamer=` 的 `SmallFire*`/`LargeFire*`、`FireAnimDisallowedLandTypes`、`ConstrainFireAnimsToCellSpots`、`AttachFireAnimsToParent`，以及 `ExplodeOnWater`、`Warhead.Detonate`、`WakeAnim`、`SplashAnims*` 与 `ExtraShadow`）
- [动画武器、伤害与附着](phobos-animation-weapon-attach.md)（`Animation.Weapon=`、Phobos `Damage.*` 键、`AttachedAnimPosition=` 与 `Layer.UseObjectLayer=`）
- [弹坑矿石销毁与动画独立声音](phobos-anim-crater-sound.md)（`[General] AnimCraterDestroyTiberium`、按动画覆盖的 `Crater.DestroyTiberium` 与 `DetachedReport`）
- [动画色盘与光照增强](phobos-anim-palette.md)（`AltPalette` 所属方/默认配色、`NO_REMAP` 与迷雾层级、格子抽屉判定优先于 `AltPalette`、`AltPalette.ApplyLighting=`、`[AudioVisual] AnimRemapDefaultColorScheme=`/`AnimRemapUseInvokerFallback=`、建筑槽与 `TheaterPalette=`）
- [Tiled 动画间距与对齐](phobos-tiled-anim.md)（`Tiled.Interval=`、`Tiled.AlignToCenter=` 与 Tiled `CustomPalette=` 色盘钩子）
- [隐形附着动画透明度与关键帧](phobos-cloaked-translucency.md)（`Translucency.Cloaked=`、`Translucency`/`Translucency.Cloaked` 关键帧、`Absolute=` 延迟解析、建筑槽帧与插值）
- [向自身位置自动开火与复仇武器](phobos-autofire-revenge.md)（`AutoTargetOwnPosition=`、`AutoTargetOwnPosition.Self=`、`RevengeWeapon=`、`RevengeWeapon.AffectsHouse=` 与 `SuppressRevengeWeapons*=`）
- [运输乘客、开顶射击与共享弹药](phobos-transport-passengers.md)（`PassengerDeletion.*`、`OpenTopped.*`/`OpenTransport.*` 覆盖键、`Ammo.Shared*`、`Passengers.SyncOwner*` 与 `ReloadInTransport`）
- [上了运输工具的伊文仍保有炸弹](ares-ivan-bomb-abductor.md)（安放者登车后仍记击杀；没有对应的键）
- [混乱状态单位索敌](phobos-berzerk-targeting.md)（`[CombatDamage] BerzerkTargeting`）
- [禁止参与基地中心计算](phobos-ignore-for-base-center.md)（`[TechnoType] IgnoreForBaseCenter`）
- [主动攻击无威胁建筑](phobos-no-threat-buildings.md)（`[General] AutoTarget(.AI).NoThreatBuildings`、`[Weapon] AttackNoThreatBuildings`）
- [晋升后的装填速度](phobos-veteran-reload.md)（`[General]`/`[TechnoType]` `VeteranReload`、`VeteranEmptyReload`）
- [低部署优先级](phobos-low-deploy-priority.md)（`[Phobos] PriorityDeployFiltering`、`[TechnoType] LowDeployPriority`）
- [狂暴任务](phobos-berzerk-mission.md)（`[CombatDamage] BerzerkMission`）
- [重新计算连发](phobos-recount-burst.md)（`[General]`/`[TechnoType]` `RecountBurst`）
- [停止装填与停止装弹](phobos-no-rearm.md)（`[General]`/`[TechnoType]` `NoRearm.*`、`NoReload.*`）
- [晋升动画与乘员晋升](phobos-promote.md)（`[General]`/`[AudioVisual]`/`[TechnoType]` `Promote.*`）
- [驾驶员被杀时的乘客处理](phobos-driver-killed.md)（`[CombatDamage]`/`[TechnoType]` `DriverKilled.*`）
- [血量与弹药自动转换](phobos-convert-auto.md)（`[TechnoType]` `Convert.Health.*`、`Ammo.AutoConvert*`）
- [所属方变化转换](phobos-convert-owner.md)（`[TechnoType]` `Convert.HumanToComputer`、`Convert.ComputerToHuman`）
- [吞噬泰伯利亚](phobos-tiberium-eater.md)（`[TechnoType]` `TiberiumEater.*`）
- [出售 EVA 语音](phobos-eva-sold.md)（`[TechnoType]` `EVA.Sold`）
- [单位创建语音](phobos-voice-created.md)（`[TechnoType]` `VoiceCreated`，`[AudioVisual] IsVoiceCreatedGlobal`）
- [死亡时掉落箱子](phobos-drop-crate.md)（`[TechnoType]` `DropCrate`）

<a id="reference-only"></a>
## 仅供参考

以下页面记录了 Phobos 的功能。目前 VERA20K 的运行时开关还无法启用这些功能。

- [Superweapon techno gates](phobos-superweapon-technos.md)
- [Sidebar positions](phobos-sidebar-gdi.md)（每侧 GDI/NOD 侧边栏坐标）
- [Selection flash](phobos-selection-flash.md)（`[AudioVisual] SelectionFlashDuration`在`[Phobos] ShowFlashOnSelecting`后面）

## 原始项目和作者

VERA20K 在 Rust 中实现了该行为。它不会加载 `Phobos.dll`、导入 Phobos C++ 源代码或重新分发 Phobos 二进制文件；这些页面引用的本地身份是每页中指定的Phobos来源。

该产品包括由 Phobos 开发人员开发的软件。

Phobos 由 **Belonit** (Gluk-v48) 和 **Kerbiter** (Metadorius) 于 2020 年创立，并由 [Phobos Developers](https://github.com/Phobos-developers/Phobos#credits) 开发：

- 维护者：**Kerbiter**（领导）、**Starkku**（联合领导）、**CrimRecya**、**ZivDero**、**Ollerus**、**NetsuNegi**、**TaranDahl** 和 **Noble_Fish**（也是文档和分类）。
- 分类：**FlyStar** 和 **Fryone**。
- 不活跃的维护者：**Belonit**（前领导）、**Uranusian**（也是中国社区大使）、**secsome**、**Otamaa**、**FS-21**、**Morton** 和 **Trsdy**。

此处移植的功能源自：

- 自定义辐射类型 - **Otamaa**，他移植并修复了 **Ares 开发人员**未完成的 RadTypes 代码。
- 盾牌 - **天王星**、**secsome**、**Belonit**；护盾弹头改装**Starkku**；吸收/透过**莫顿**；重生动画和武器 **Ollerus**。
- 定制矿石生成器 - **Kerbiter**。
- 自定义收集动画 - **secsome**、**Uranusian**。
- 矿石阶段动画隐藏（`HideIfNoOre`阈值）- **Otamaa**。
- 超级武器技术门（`SW.AuxTechnos`、`SW.NegTechnos`、`SW.TechLevel`）- **NetsuNegi**；他们的建筑升级计数 - **NetsuNegi**、**Ollerus**。
- 数字显示 - **ststl**、**FlyStar**、**NaotoYuuki**、**Saigyouji**、**JunJacobYoung**、**CrimRecya**。
- 展示位置预览 - **Otamaa**、**Belonit**。
- 侧边栏 GDI/NOD 位置 - **Belonit**。
- 步兵自动部署 - **TaranDahl**。
- 步兵趴下/部署开火 FLH（`Ext/InfantryType/Body.cpp` 与 `Ext/Infantry/Body.cpp`）- **Phobos Developers**。
- 飞摆开关 (`FlyNoWobbles`) - **Noble_Fish**。
- 运输机装载（未合并的 PR 2270）- **FS-21**。
- 居中暂停菜单背景 - **Starkku**。
- 未硬编码的计时器闪烁配色方案 - **Starkku**。
- 语义运动别名（`Locomotor=Drive` 等）- **Belonit**。
- 缺少图标 - **天王星**。
- 发电厂增强剂 - **secsome**、**NetsuNegi**（范围）、**Ollerus** (`MaxCount`)、**Trsdy** (EMP)。
- 发电厂损坏系数 - **Otamaa**、**Ollerus**。
- 关闭建筑受损音效 - **Otamaa**。
- 构建生产队列 - **CrimRecya**。
- INI `$Include` / `$Inherits` - **莫顿**。
- 遭遇战 AI 解硬编码（最后一站销售/狩猎、MCV 部署重组）- **TaranDahl**。
- 并行 AI 队列禁止 - **Trsdy**、**NetsuNegi**（按类别）、**Starkku**（按 TechnoType）。
- 目标评估地图区域检查 (`TargetZoneScanType`) - **Starkku**。
- 目标扫描与警戒范围定制（`AreaGuardRange`、`MaxGuardRange`）- **Starkku**。
- 小队成员视为其他类型（`TeamMember.ConsideredAs`）- **NetsuNegi**。
- 矿车控制（`Harvester.CanGuardArea`、`HarvesterDumpAmount`、`HarvesterDumpRate`、`HarvesterLoadRate`、`HarvesterScanAfterUnload`）- **Noble Fish**。
- 自定义资源储存类型（`Storage.TiberiumIndex`）- **FS-21**。
- `PreventScatter`、`LeptonMindControlOffset` 与 `MindControlRingOffset` 的全局默认值 - **Noble_Fish**。
- 超级武器侧边栏 - **NetsuNegi**、**CrimRecya**。
- 俯卧速度定制 - **TaranDahl**。
- 仅陆地副武器开火序列 - **TaranDahl**。
- 为建筑物输入选择 - **TaranDahl**（代码），**Ollerus**（文档）。
- 选择时闪烁 Technos - **Fryone**。
- 弹头自毁开关 (`AllowDamageOnSelf`) - **Starkku**；它和`DamageSelf` 的空中修复 - **NetsuNegi**。
- 射弹的自定义重力 - **secsome**。
- 弹头隐形切换开关 (`DecloakDamagedTargets`) - **Starkku**。
- 空袭照明弹视觉定制和修复 - **Starkku**。
- AttachEffect - **Starkku**，具有目标过滤 **Flactine** 和附加事件 606 **FS-21**。
- 暴击 - **Starkku**（逻辑）、**AutoGavy**（弹头暴击）和 **Trsdy**（护盾`ImmuneToCrit`）。
- AlternateFLH 空间选择（`AlternateFLH.OnTurret`）- **Starkku**；`AlternateFLH.ApplyVehicle` - **Trsdy**、**NetsuNegi**。
- 建筑提供的自愈定制 - **Starkku**；与盟友或 `PlayerControl` 房屋共享 - **Ollerus**。
- 目标选择过度优化开关 (`DisableOveroptimizationInTargeting`) - **TaranDahl**。

## VERA20K 移植积分

Rust 移植是个人 VERA20K 的贡献； GitHub 用户名命名承载每个链的合并拉取请求：

- **1372704087** — 此处命名的Phobos链：护盾、自定义辐射类型、三个矿石链、超级武器技术门、数字显示、放置预览、侧边栏 GDI/NOD 位置、步兵自动部署、`FlyNoWobbles`、居中暂停菜单背景、建筑生产队列、小规模冲突 AI 解硬编码、并行 AI 队列禁止、超级武器侧边栏、俯卧速度、建筑物的类型选择、计时器闪烁颜色、缺少图标、发电厂增强器、语义运动别名、选择闪光、`AllowDamageOnSelf`、`DecloakDamagedTargets`、射弹重力、自定义殉爆、空袭照明弹颜色、带有暴击链的 AttachEffect、建筑提供的自愈链、小队成员视为其他类型链、全局默认值链、目标扫描与警戒范围链、`DisableOveroptimizationInTargeting` 开关以及 `$Include`/`$Inherits` 原生钩子。
- **Krisztiaan** — 护盾伤害/恢复钩子排序修复。

该项目的完整贡献者列表位于[Phobos CREDITS.md](https://github.com/Phobos-developers/Phobos/blob/develop/CREDITS.md)。 VERA的包含和继承遍历也适应了ra2-mono的`IniFile`；参见[INI directives](ini-directives.md#source-mapping)。

简体中文：[扩展支持与原作者](credits.md)。
