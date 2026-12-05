---
layout: default
title: "NPatch 战斗与武器修复"
lang: zh-CN
---

# NPatch 战斗与武器修复

属于 NPExt 缺陷修复链的一部分；见 [NPatch 功能与 NPExt 修复](npatch-features.md)。

## 战斗目标、命令、开火与伤害资格

- #2985（NPExt 条目 77）：潜航且 `LandTargeting=1` 的单位会拒绝陆上的地形对象。原生 T41（`0x006FC7EB..0x006FC868`）只对 Cell 目标读取陆地类型；树是 Object 目标，且其鱼雷为 `AG=yes`，于是潜艇和海豚能强制攻击岸边树木。
- #2982（NPExt 条目 66）：驻军击杀付给射手，而不是队列中的下一个占用者。FireAt 在子弹击杀前推进建筑的射击索引（`0x006FF031..0x006FF085`），Record_The_Kill 的分支 4（`0x00702F98..0x00702FEA`）读取的是推进后的槽位，因此单个占用者可能完全拿不到记功。射手是往回一步的轮转槽位。若占用者在开火与击杀之间离开，则保留记录下来的陈旧槽位残留。
- #2937（NPExt 条目 41）：被动索敌扫描（`TechnoClass::Greatest_Threat @ 0x006F8DF0` 的候选闸门）拒绝无敌候选。原生 G1..G13 闸门没有无敌分支——铁幕只在接收端生效——所以自动索敌会把火力倾泻到铁幕内的单位上。夺取与占领扫描（掩码 `0x200`、`0x8000`、`0x10000`）保持原生。
- #2942（NPExt 条目 7）：时间抹除只付一次受阵营限制的老兵奖励。原生把 Update 的 `VeterancyStruct::Add`（`0x0071A917..0x0071A978`，无阵营判定）与 Record_The_Kill 的奖励（`0x00702D40`，对盟友置零）一起结算——友方目标付一次，敌方目标付两次。
- #2945（NPExt 条目 54）：连发中途的 NULL `Assign_Target`（`0x006FCF5B`）保留连发槽位而不是重置，使被打断的连发得以续接，完整 ROF 仍会分隔连发——取消不再跳过装填。
- #2955（NPExt 条目 10）：警戒热键的采矿车回落（`Guard730D60` 的 Unit slave-manager/Harvester 分支）要求下达者拥有所有权。原生把这个无所有权分支与 MegaMission 执行器的无所有者改派配对（Queue `0x004C73B9`），于是被卷入选中的他方采矿车可能卡在区域警戒上。
- #2961（NPExt 条目 72）：开火错误格子分支（`0x006FC7EB..0x006FC868`）只读 LandTargeting，因此 `NavalTargeting=6` 的射手（狗、恐怖与混乱无人机）能强制攻击水面或海滩格子。在 NPatch 下该射手类型（`+0x600`）会拒绝该格子；其他射手不变。
- #2968（NPExt 条目 65）：HP 恰好等于 `strength >> 1` 时算黄色一侧，因此落在其上的这一击就是 `DamageState::Yellow` 跨越（黄色 Tags 39/42，受损建筑提示），而它的下一击不再是第二次跨越。原生 `Object5F5390` 只在 `half <= previous && post < half` 时回答 Yellow，所以正好在边界时仍停留在 Damaged，`BuildingClass::ReceiveDamage @ 0x00442230` 的结果表（`0x00442476`）也就从未触发全局 `BuildingDamageSound` 请求（`0x00442706`）。
- #2963（NPExt 条目 4）：已锁定坠毁的飞机（`Crashable` 锁在撞击前仍持有）既不开火，也不接受新射击。原生 T19（`0x006FC2D2`）只检查下坠字节 `+0x8D`，而 Techno 目标闸门 T12..T18（`0x006FC1B6`）没有坠毁分支，于是火箭飞行兵能在下坠途中开火，也会被瞄准到撞击为止。被动索敌扫描已拒绝 `Health == 0` 的残骸；这里覆盖显式与强制攻击。`GameEntity::is_ai_alive` 保留其坠毁分支，因此 Crashable 残骸仍会更新到落地。
- #2981（NPExt 条目 55）：击杀的老兵奖励按接收者**自己**房屋的造价系数折算。原生 `Record_The_Kill`（`0x00702ED1..0x00702FD4`）把每个接收分支都按受害者的房屋计价，于是受害者房屋的工业工厂或国家折扣会扭曲杀手的晋升速度。
- #2950（NPExt 条目 38）：辐射不会再次杀死已经 Health 0 的步兵。步兵辐射（`0x004DA554..0x004DA635`）没有 Health 闸门，而 `TechnoClass::ReceiveDamage` 在 Health 0 时再次报告 Dead（`0x0070202E`），于是死在辐射场内 `InfDeath=1/2` 弹头下的士兵会第二次走死亡阶梯。在 NPatch 下辐射步骤在其读取格子之前返回。
- #2957（NPExt 条目 26）：寄生体在其飞行器宿主于飞行中死亡时，会在宿主的空中坐标弹出并在那里坠毁。原生的 `CanPlaceAtVictim` 拒绝空中受害者（`0x0062AB52`），`GetReleaseCoords`（`0x0062AC30`）把弹出吸附到击杀点下方的地面格，于是恐怖机器人会把飞行器丢在地面高度。在 NPatch 下释放保留受害者的世界坐标（含 Z），放置所有者执行 `FootClass::Crash` 而不是站立命令；Ares 的投弹分支让位于它。原版保持地面吸附。
- #2952（NPExt 条目 92）：对被选中弹头无法影响的目标做非强制攻击点击时，不产生攻击动作。GetFireError 检查 Verses 与心灵控制，而不检查 ReceiveDamage 的 `Radiation=`/`ImmuneToRadiation=`（`0x701BFE`）、`PsychicDamage=`/`ImmuneToPsionicWeapons=`（`0x701C31`）或 `Poison=`/`ImmuneToPoison=`（`0x701C64`）闸门，因此 `shot_is_illegal` 通过共享的 `warhead_type_immunity` 所有者询问接收者的类型免疫。Psychedelic/ImmuneToPsionics 组合仍排除在外（T26 检查已拒绝它），强制命令仍是覆盖，Infiltrate/C4 分支保留其建筑命令。原版不变。
- #2947（NPExt 条目 44）：非主槽位中的 `Suicide=` 武器仍会执行该类型的 `DeathWeapon`。原生死亡分支读取 `CurrentWeaponNumber`（`+0x138`，炮手的 IFVMode 或 0），因此一个改过的 `Explodes=no` 类型发射副武器自爆时只会自毁，目标毫发无损。自身数据包把这次开火标记为自杀，该分支在开关下把发射槽位视为已编号；射击不会发射，因此恐怖分子与 IFV 乘客保留原生的单次爆炸。原版不变。
- #2944（NPExt 条目 14）：波保留 FireAt 的武器索引，其持续几何重新读取该槽位的 `GetFLH`，而不是硬编码的 `GetFLH(0)`（`0x00762AF0`、`0x00762CA9`）；声波格子伤害（`WaveClass::DamageArea @ 0x0075F330`、`0x0075F395`）读取该槽位的 `AmbientDamage` 与弹头；辐射光束的 `SpawnRadBeam` 锚点（`0x006FD620`）跟随开火槽位。原版通过 `TELE` 的 Secondary `MagneShake` 与 FV 的 `Weapon10/11` 到达 FLH 分支；声波分支在原版数据中处于休眠。原版保留主槽位，波的索引保持未设置，因此原版状态哈希不变。
- #2949（NPExt 条目 43）：单位 `Burst=1` 的一击会消耗双槽奇偶，使 FLH 横向镜像交替神盾的导弹发射；原生的余数把索引回绕到 0，每发都从同一侧出膛。只有单位采用它——DESO 与 SHK 是步兵，保留原生槽位——存储索引仍为 0/1，多槽连发不变。

## 武器、波与抛射物：来源、路径与射程

- #2946（NPExt 条目 59）：声波武器与运行中的电火花/火焰/电磁炮系统的 GetROF 提前返回（`0x006FCFE0..0x006FD036`）也会带上 ROF 能力缩减（`0x006FD0E2..0x006FD14C`），因此老兵与精英海豚、乌贼和效果武器保留装填加成。
- #2948（NPExt 条目 84）：跨结构桥的 InRange 起爆上限（`0x006F74D7..0x006F7504`）会查询抛射物的 `SubjectToCliffs=`——无视悬崖的抛射物可以轰击高三层以上的桥面；遵守悬崖的抛物线射击仍被拒绝。
- #2951（NPExt 条目 99）：导弹的飞行器目标死亡，或在有归航坪、不在空中时寿命耗尽，会丢失目标而不是改取地面格。原生的 PointerExpired 修补（`LoseTarget468430` / `PointerExpired468517` 的格子替换）把低空飞行器当作普通目标，于是击落一架正在降落的飞机的防空火力会飞进空军基地。归航坪（Aircraft+0x6CC）在飞行器整个生命周期内保持设置，因此停靠与起飞中的飞机也会走该分支。
- #2986（NPExt 条目 85）：磁波在其被持有的目标离开所有者武器 0 的 `Range=` 后衰减。原生的追踪衰减（`WaveClass::Update_Wave @ 0x00762AF0`）跳过类型 3，于是磁暴光束会无限距离跟随目标。其他类型 2172 轻子的界限会在原版 MagneticBeam 的 12 格射程内终止光束。
