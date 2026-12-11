# 泰伯利亚藤蔓与藤蔓洞

Phobos 把《尤里的复仇》里休眠的《泰伯利亚之日》藤蔓代码重新启用。VERA 的每个构建都读取相同键值；使用原版数据时行为不变。

## 除草车采集与储存

- `[VehicleType] Weeder=yes` 让载具像矿车采矿石一样采集藤蔓：格子必须是 `LandType::Weeds`，上面有 `IsVeins=yes` 覆盖物且 `OverlayData >= 0x30`。除草车装载速率为 `HarvesterLoadRate * 3`，每个采集动画周期装载两单位（`UnitClass::Harvest_Ore_Tick @ 0x0073D450`）。
- 扫描走 `Search_For_Weed @ 0x004DD150`：最内环最后一个命中的格子生效，与矿石扫描的“第一个命中”相反。
- `[BuildingType] Weeder=yes` 建筑在卸货点接收除草车，把载货计入所属方的藤蔓仓库；容量由 `[General] WeedCapacity=` 按阵营定义，而不是按建筑。
- 除草车也能像超时空矿车一样超时空移动。

侧边栏总量由 `CreditsClass_GraphicLogic_HarvesterCounter @ 0x4A25E0` 的第三个分支绘制：纯数字，位置为侧边栏中点 X `+50`、第 2 行。开关是 `uimd.ini [Sidebar] WeedsCounter.Show=`（默认 no）与 `[Phobos] ShowWeedsCounter=`（默认 yes），偏移和颜色由 `[<SIDE>] Sidebar.WeedsCounter.Offset=` / `.Color=` 决定。

## 消耗藤蔓的超武

`[SuperWeaponType]`：

- `UseWeeds=`（默认 no）让超武从所属方藤蔓仓库充能（`SuperClass_AI_UseWeeds`，hook `0x6CBD2C`）。
- `UseWeeds.Amount=`（默认 `[General] WeedCapacity=`）是每次充能消耗的数量。
- `UseWeeds.StorageTimer=`（默认 no）在侧边栏计时器里显示仓库百分比。
- `UseWeeds.ReadinessAnimationPercentage=`（默认 0.9）驱动“即将就绪”动画阶段；数量不足时，仓库达到该比例后计时器停在 15 帧，低于则停在 915 帧。
- `ShowTimer=` 对消耗藤蔓的超武强制关闭，与 Phobos 一致；Mod 写 `ShowTimer=yes` 也不会显示充能倒计时。

`Type=ChemMissile` 已不存在；用普通超武加上述键即可重建化学导弹。

## 藤蔓洞

每一个 `IsVeinholeMonster=yes` 覆盖物都会生成一个 `[TerrainType] IsVeinhole=yes` 实例（原版为 `VEINTREE`），生命值取该类型的 `Strength=`。TS 的藤蔓怪不是格子占用者：它通过独立索引拥有自己的藤蔓格。

`[General]`：

- `VeinholeGrowthRate=`、`VeinholeShrinkRate=` 是生长/收缩的基础帧间隔；每步结束后计时器重置为速率加 `Random(0, rate/2)`。
- `MaxVeinholeGrowth=` 限制记录的生长数与成熟藤蔓格数，并在门槛中保留原版的 40/100 格余量。
- `VeinDamage=` 是藤蔓攻击动画在每个偶数场景帧对每个合格占用者造成的伤害；TS 构造器默认 `2`，零售 `[General]` 显式写 `0`，所以只有 Mod 提高它才会真正造成伤害。
- `VeinholeTypeClass=` 指定藤蔓怪使用的 TerrainType（默认 `VEINTREE`）。

`[CombatDamage] VeinholeWarhead=` 加 `[Warhead] Veinhole=yes` 是唯一能伤害藤蔓怪本体的伤害；没有 `Veinhole=yes` 的战争头会被忽略，无论 `Wood=` 或 `Immune=` 如何设置。生命归零时 `Destroy_Monster` 先把中心及 5×5 范围变成普通 `VEINS` 藤蔓块，再用本体拥有的成熟格建立收缩队列。此后停止生长，每个收缩步骤降低一个生长阶段；仍与成熟藤蔓相邻的格子回落到年轻的连接帧，孤立格则移除覆盖物。队列耗尽后清除剩余藤蔓和中心。

`[AudioVisual] VeinAttack=` 指定攻击动画，该动画还必须列在 `[Animations]` 下并带 `IsVeins=yes`。成熟、平坦的藤蔓格上有地面占用者时生成该动画；对象 Unlimbo 到该格（`ObjectClass::Unlimbo` 遍历占用列表）、移动到达该格、以及每次 `Place_Veins` 铺完时都会检查（每次铺完立即触发，不等 tick 末尾），每个合格占用者各生成一个动画。动画自身的 AI 在偶数帧伤害所有 `GetHeight() <= 5` 的占用者。`ImmuneToVeins=yes` 或 `VEIN_PROOF` 老兵/精英能力会让占用者免疫。

生长从藤蔓怪 5×5 范围内已有的 `IsVeins=yes` 格开始，先认领连通的藤蔓块，再让年轻格变厚或向满足 `Can_Place_Veins` 的相邻格扩张。每个新成熟格都会重算四方向 `Get_Vein_Frame` 掩码，并给相邻格铺上年轻的连接帧，所以藤蔓块在画面上能接合起来。平坦格写 `0x30..0x32` 的成熟数据；四个标准方向坡（`Ramp <= 4`）写 `2*Ramp + Random&1 + 0x33`，且不从坡格继续铺四邻。只放 `VEINHOLE` 覆盖物，或只有成熟格而没有年轻格可加厚的地图没有生长起点。原版 YR 的 `[OverlayTypes]` 中 `VEINS` 一项被注释，所以原版地图保持惰性；Mod 需要恢复三个固定索引（126 `VEINS`、167 `VEINHOLE`、178 `VEINHOLEDUMMY`）。126 没有 `IsVeins=yes` 时，VERA 不会碰该覆盖物，也不会创建藤蔓怪运行时。

绘制与选择：藤蔓怪读取固定的 `VEINHOLE.<theater>` SHP（`DisplayClass_ReadIni_LoadVeinholeArt @ 0x4AD097`），以格心抬高 49 像素绘制，帧号来自其 `StageClass` 嘴部状态机；格子处于战争迷雾中时强制画第 0 帧（`VeinholeMonsterClass::Draw_It`）。即使不在任何格子的占用链表里，也会以 `drawpoint.Y + 49`（抵消绘制抬高的格锚点）作为独立锚点参与点选（`VeinholeMonsterClass::Add_To_Selectables @ 0x6D4656`）。原版 YR 不附带 `VEINHOLE.SHP`，`artmd.ini` 中的 `[VEINHOLE]` 也被注释，Mod 必须提供 TS 的图像资源才能看到嘴部。旧存档只有 `VEINHOLE` 覆盖物、没有运行时实例时，读档会按新地图的同一路径补建藤蔓怪。

嘴部按 native `Control.Graphic_Logic` 的 stage 时钟推进，速率 4：`IDLE` 按帧表呼吸，每轮循环有 0.4% 概率张嘴再合上。native 5×5 `Is_Something_Nearby` 范围内出现地面占用者时进入 `ALERT`，范围清空后回到 `IDLE`。非致命受伤设置 `ATTACKING` 并启动 8 秒 `LogicTimer`（`8 * TICKS_PER_SECOND`）。`ATTACKING` 期间，张开的第 11 帧每次保持只喷出一个 `GasCloudM1` 粒子，位置为格心高度 `+400`，水平漂移为长度 8 的随机方向，`GasDrift.Z = 12`；计时结束且最后一次喷气结束后回到 `IDLE`。致命伤只请求 `DYING` 姿态，待该姿态走到最后一阶才置 `IsDead` 并执行 `Destroy_Monster`。

`IsAnimAttached` 按 native `CellClass` 的单 bit 标志实现为每格一个持久化 bit：`Trigger_Veins` 生成完该格的藤蔓攻击后置位，置位期间不再生成；只有 `IsVeins` 动画 `Limbo` 时才清除该格 bit，其他动画离开不影响。与 native 一致，第一个离开的 `IsVeins` 动画就会清除 bit，即使还有另一个仍附着。

残留：收缩队列用平方距离排序，在地图尺寸内与 native 浮点距离保持同样的“最远优先”顺序；图集缺少的嘴部帧回落到第 0 帧。
