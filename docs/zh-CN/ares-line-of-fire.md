---
layout: default
title: "Ares 火线、坚固建筑与弹丸散布"
lang: zh-CN
---

# Ares 火线、坚固建筑与弹丸散布

*本页由机器初译；术语、代码与路径保持原样，歧义以英文原文为准。*

当游戏按 Ares 运行时（[Ares](ares.md)），每个构建都用 Ares 的 `AresTrajectoryHelper` 替换整段火线遍历（`0x4CC100`、`0x4CC310`、`0x4CC360`），并让弹丸停在建筑上。其他游戏保留原版遍历及其几何尾部（`combat::line_of_fire`），并忽略下面所有键。

```ini
[GAPILL]                        ; rulesmd.ini 的 BuildingType
SolidHeight=2                   ; 格底之上每层 256 leptons 的层数
                                ;   阻挡射击；0（默认）从不，
                                ;   负数：该类型 art 的 Height=
SolidLevel=1                    ; 能穿透它的弹丸 SolidLevel=

[GAPILLART]                     ; artmd.ini，该类型的 Image=
SolidHeight=2                   ; Ares <= 0.9 的位置；rules 优先

[Cannon]                        ; 弹丸
SubjectToBuildings=yes          ; 线上的建筑阻挡射击
SolidLevel=1                    ; 可穿透敌方建筑，直到该等级
BallisticScatter.Min=0.5        ; 格；FireAt 的散布幅度边界
BallisticScatter.Max=1.5        ;   （Inaccurate=yes Arcing=yes）

[CombatDamage]
AlliedSolidTransparency=yes     ; 建筑放行其所有者的盟友
```

## VERA20K 中的归属

- `rules/ares_bullet_type.rs`：BulletTypeExt 的 `SubjectToBuildings`、`SolidLevel`、`SubjectToTrenches`、`BallisticScatter.Min/.Max`（`100193C0`，构造函数 `100192C0`），随弹丸一起读取。`rules/ares_building_type.rs`：`SolidHeight`（先 art 后 rules）与 `SolidLevel`（`1000DD40`），以及 RulesExt 的 `AlliedSolidTransparency`（`1002AB60`）。
- `sim/combat/line_of_fire.rs` 是这段遍历的唯一所有者，持有每个原生实现体的 Ares 分支：`GetObstacle 1006E540`（在无符号等级上做悬崖与墙测试，缺失的发射者不算墙的盟友，建筑测试，无几何尾部）、`FindFirstObstacle 1006E2B0`（同样的整数步进，目标格先于源格查找）与 `FindFirstImpenetrableObstacle 1006E1F0`（可破坏的墙照旧；否则，格中那座与发射者不结盟的阵营建筑，在其 `SolidLevel` 不大于弹丸时被穿透）。建筑测试（`CellClass::GetBuilding 0x47C520`）跳过发射者及其目标、`AlliedSolidTransparency` 下的盟友，以及打开的门（`0x4525F0`），并把采样点的 Z 与 `MapClass::GetCellFloorHeight 0x578080` 之上的 `SolidHeight * 256` 比较。
- `sim/combat/in_range.rs`：InRange 的钩子 `0x6F7511`/`0x6F7631`（`1004D120`）传入发射者及其目标。每个 InRange 调用者都通过 `LineOfFireInputs::buildings` 提供场上建筑。
- `sim/world/projectile_collision.rs`：`BulletClass_ShouldDetonate_Obstacle 1001AB10`（钩子 `0x468BE2`）：共享探测的门加上 `SubjectToBuildings`（随子弹的碰撞策略携带，保存并参与哈希），并传入子弹的所有者与目标。
- `sim/combat/projectile_delivery.rs`：`BulletClass_SetMovement_Obstacle 1001A940`（钩子 `0x4688BD`）：带 `Inviso=` 的子弹停在发射点与落点之间的第一个障碍上，位于该格中心；FireAt 与破片的子弹都一样。没有 Ares 时，这段结果会被原版遍历覆盖。先运行的风暴分支见 [ares-firestorm.md](ares-firestorm.md)。
- `sim/combat/shrapnel.rs`：`BulletClass_Shrapnel_WeaponType1/2`（`1001ABF0`，钩子 `0x46A5B2`/`0x46AA27`）给每块破片分配武器，其起爆会读取该武器（`RadLevel=`、伊万炸弹），而带 `FlakScatter=` 的 `Inviso=` 破片在 Fire 放置时除以它（`Simulation::ares_shrapnel_flak_placement`）。
- `sim/combat/world_fire.rs`：`TechnoClass_Fire_BallisticScatter1/2`（`10019930`、`10019980`，钩子 `0x6FE709`/`0x6FE7FE`）从 `BallisticScatter.Min/.Max` 取散布抽取的边界。

恢复的源码用 `(target - source) * (1.0 / steps)` 步进遍历；3.0 DLL 做整数除法（`1006E411..1006E42B` 处的 `IDIV`），VERA 跟随后者。那三个 `0x4CC1xx`/`0x4CC3xx` 钩子在运行 Ares 的游戏里没有调用者：它们唯一的调用者位于上面这些钩子所跳过的代码里。

`AnimLength` 与 Ares 自己的旋转子弹朝向换算 `0x3FFF - ftol(angle * 65535/2pi)`，后者在分桶边缘可能取到相邻朝向（`projectile_shp_frame`，`1001A840`，钩子 `468000`）：`AnimLength` 大于 1 时，每个朝向拥有那么多帧，每 `AnimRate` 帧步进一次；`AnimRate=0` 在 DLL 中会除以零，VERA 保留该朝向的第一帧。

## 未涵盖

- 其余 BulletTypeExt 键：`Parachuted`（`46867F`）与 `AttachedSystem`（`5F4FE7`）。原版规则都没有设置；原版唯一的 `Airburst=` 弹丸（`V3AirburstP`）没有任何武器发射。分裂键与空爆尾部见 [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md)，动画调色板（`468379`）见 [ares-anim-particles.md](ares-anim-particles.md)。
- 原版共享探测的对照向量（`shared_collision_vectors.json`，包含锚位悬崖）只覆盖原版遍历；Ares 的实现体由它们自己的测试覆盖。
