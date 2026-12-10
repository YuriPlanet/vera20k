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

覆盖物注册表已经识别 `VEINS`、`VEINHOLE`、`VEINHOLEDUMMY`，`[Warhead] Veinhole=`、`[TerrainType] IsVeinhole=` / `Strength=` 和 `VEIN_PROOF` 老兵/精英能力也已存在。以下键**尚未移植**：`VeinholeGrowthRate`、`VeinholeShrinkRate`、`MaxVeinholeGrowth`、`VeinDamage`、`VeinholeTypeClass`、`VeinholeWarhead`、`VeinAttack` 和 `ImmuneToVeins`。没有系统让藤蔓生长或收缩，藤蔓格也不会伤害单位；设置这些键的 Mod 得到的是原版（惰性）行为。
