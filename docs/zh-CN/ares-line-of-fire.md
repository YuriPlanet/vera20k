---
layout: default
title: "可选Ares火线、坚固建筑物和弹丸散射"
lang: zh-CN
---

# 可选Ares火线、坚固建筑物和弹丸散射 <a id="optional-ares-line-of-fire-solid-buildings-and-projectile-scatter"></a>

[English](../ares-line-of-fire.md) · **简体中文** · [Deutsch](../de/ares-line-of-fire.md)

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*


当游戏玩 Ares ([Ares](ares.md)) 时，每个构建都会用 Ares 的 `AresTrajectoryHelper` 替换整个火线行走 (`0x4CC100`、`0x4CC310`、`0x4CC360`)，并让射弹停在建筑物上。其他游戏保留原始行走及其几何尾巴（`combat::line_of_fire`）并忽略下面的每个键。

```ini
[GAPILL]                        ; rulesmd.ini BuildingType
SolidHeight=2                   ; levels of 256 leptons over the cell floor
                                ;   that stop shots; 0 (default) never,
                                ;   negative: the type's art Height=
SolidLevel=1                    ; the projectile SolidLevel= that pierces it

[GAPILLART]                     ; artmd.ini, the type's Image=
SolidHeight=2                   ; the Ares <= 0.9 place; rules wins

[Cannon]                        ; projectile
SubjectToBuildings=yes          ; buildings on the line block the shot
SolidLevel=1                    ; pierces enemy buildings up to this level
BallisticScatter.Min=0.5        ; cells; FireAt's scatter magnitude bounds
BallisticScatter.Max=1.5        ;   (Inaccurate=yes Arcing=yes)

[CombatDamage]
AlliedSolidTransparency=yes     ; buildings let their owner's allies through
```

## VERA20K 拥有它的地方 <a id="where-vera20k-owns-it"></a>

- `rules/ares_bullet_type.rs`：BulletTypeExt `SubjectToBuildings`、`SolidLevel`、`SubjectToTrenches`、`BallisticScatter.Min/.Max`（`100193C0`、构造函数`100192C0`），用弹丸读取。 `rules/ares_building_type.rs`：`SolidHeight`（艺术，然后是规则）和`SolidLevel` (`1000DD40`) 和RulesExt `AlliedSolidTransparency` (`1002AB60`)。
- `sim/combat/line_of_fire.rs`，步行的一个所有者，拥有每个本地身体的Ares分支：`GetObstacle 1006E540`（在无符号级别上进行悬崖和墙壁测试，失踪的射击者不是墙壁盟友，建筑测试，没有几何尾巴），`FindFirstObstacle 1006E2B0`（相同的整数步进，在源之前查找目标单元）和`FindFirstImpenetrableObstacle 1006E1F0`（像以前一样的易碎墙；否则，单元建造的房子与射击者不结盟是当它的 `SolidLevel` 最多是射弹时被刺穿）。构建测试 (`CellClass::GetBuilding 0x47C520`) 跳过发射器及其目标、`AlliedSolidTransparency` 下的盟友和打开的门 (`0x4525F0`)，并将样本的 Z 与 `SolidHeight * 256` 上的 `MapClass::GetCellFloorHeight 0x578080` 进行比较。
- `sim/combat/in_range.rs`：InRange 的钩子 `0x6F7511`/`0x6F7631` (`1004D120`) 传递发射器及其目标。每个 InRange 呼叫者都将`LineOfFireInputs::buildings` 中的实时建筑物交给他们。
- `sim/world/projectile_collision.rs`：`BulletClass_ShouldDetonate_Obstacle 1001AB10`（钩子`0x468BE2`）：共享探针的门添加`SubjectToBuildings`（在子弹的碰撞策略中携带，保存并散列）并传递子弹的所有者和目标。
- `sim/combat/projectile_delivery.rs`：`BulletClass_SetMovement_Obstacle 1001A940`（钩`0x4688BD`）：一颗`Inviso=`子弹站在其发射和放置之间的第一个障碍物上，位于该单元的中心，对于FireAt和弹片的子弹来说都是如此。如果没有Ares，原来的步行结果将被覆盖。首先运行的风暴臂位于[ares-firestorm.md](ares-firestorm.md)。
- `sim/combat/shrapnel.rs`：`BulletClass_Shrapnel_WeaponType1/2`（`1001ABF0`，钩子`0x46A5B2`/`0x46AA27`）为每个弹片碎片赋予武器，其爆炸读数为（`RadLevel=`，伊万炸弹），`FlakScatter=` Inviso碎片的火焰位置除以（`Simulation::ares_shrapnel_flak_placement`）。
- `sim/combat/world_fire.rs`：`TechnoClass_Fire_BallisticScatter1/2`（`10019930`、`10019980`、钩子`0x6FE709`/`0x6FE7FE`）从`BallisticScatter.Min/.Max`获取散点绘制的边界。

恢复的源与`(target - source) * (1.0 / steps)`一起行走； 3.0 DLL 对整数进行除法（`IDIV` at `1006E411..1006E42B`），VERA 遵循该除法。在玩 Ares 的游戏中，三个 `0x4CC1xx`/`0x4CC3xx` 挂钩本身没有调用者：它们唯一的调用者位于上面的挂钩跳过的代码内。

`AnimLength`和Ares自己的旋转子弹面转换，`0x3FFF - ftol(angle * 65535/2pi)`，它可以在桶边缘拾取相邻的面（`projectile_shp_frame`，`1001A840`，钩`468000`）：`AnimLength`在每个面拥有那么多帧的情况下，每`AnimRate`帧步进； `AnimRate=0` 将在 DLL 中除以零，VERA 保留面的第一帧。

## 未涵盖 <a id="not-covered"></a>

- 其他 BulletTypeExt 键：`Parachuted` (`46867F`) 和 `AttachedSystem` (`5F4FE7`)。两者都不是由零售规则规定的；零售版唯一的`Airburst=`射弹（`V3AirburstP`）不由任何武器发射。分割键和空爆尾部位于[ares-combat-sim-hooks.md](ares-combat-sim-hooks.md) 中，动画调色板 (`468379`) 位于[ares-anim-particles.md](ares-anim-particles.md) 中。
- 原始共享探测器的预言向量（`shared_collision_vectors.json`，其中包括锚位悬崖）仅覆盖原始步行；Ares的身体受到他们自己的测试的覆盖。
