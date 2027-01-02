---
layout: default
title: "子机、飞行器受损模型与动画扩展"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# 子机、飞行器受损模型与动画扩展

本批实现 Phobos 的子机控制、自定义巡航导弹、飞行器受损换模型，以及动画生成单位、附加粒子系统与自定义可见性。

## 子机

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `Spawner.LimitRange` | `false` | 目标超出武器射程后停止追击 |
| `Spawner.ExtraLimitRange` | `0` | 额外追击距离 |
| `Spawner.DelayFrames` | 导弹 9，其它 20 | 每次发射之间的最小帧数 |
| `Spawner.AttackImmediately` | `false` | 子机生成后立即执行攻击任务 |
| `Spawner.UseTurretFacing` | `false` | 生成时继承母舰炮塔朝向 |
| `Spawner.RecycleRange` | `-1` | 回收距离；负值保持原版规则 |
| `Spawner.RecycleAnim` | 无 | 回收动画列表，随机播放其一；动画名需在 ART 中注册 |
| `Spawner.RecycleCoord` | `0,0,0` | 回收点 FLH 偏移，按原始 leptons 读取（256 为一格） |
| `Spawner.RecycleOnTurret` | `false` | 回收点跟随炮塔 |
| `Spawns.Queue` | `Spawns` | 按顺序生成/补充的子机类型队列 |
| `InitialSpawnsNumber` | `SpawnsNumber` | 初始携带的子机数量 |
| `Promote.IncludeSpawns` | `false` | 子机提升到母舰的等级 |

设置 `Spawner.RecycleCoord` 时建议同时设置不小于 0.5 格的 `Spawner.RecycleRange`，否则母舰可能无法正常回收子机。`Spawner.RecycleRange` 以格为单位（浮点数），`Spawner.RecycleCoord` 按原始坐标单位（leptons）读取。

`Spawner.AttackImmediately` 发射子机前会清除刚发射子机的 `IsReturningFromAttackRun` 状态。`Spawner.RecycleCoord` 同样作用于 Ares 的高空母舰召回：子机继续以母舰对象为目标，并叠加回收 FLH 偏移。

## 飞行器

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `Image.ConditionYellow` | 无 | 血量低于黄色阈值时显示的模型 |
| `Image.ConditionRed` | 无 | 血量低于红色阈值时显示的模型（优先） |
| `Missile.Cruise` | `false` | 配合 `Missile.Custom=yes` 将自定义导弹作为巡航导弹 |
| `Missile.TakeOffSeparation` | `24` | 起飞尾迹动画间隔帧数 |
| `Missile.TakeOffAnim` | `V3TAKOFF` | 上升阶段创建的起飞动画；`none`/空值清除，未知名称保留默认 |

## 动画

| 键 | 默认值 | 作用 |
| --- | --- | --- |
| `DestroyAnim` / `DestroyAnim.Random` | 无 / yes | 单位死亡动画列表与选取方式 |
| `CreateUnit` | 无 | 动画结束时生成的单位 |
| `CreateUnit.Owner` | `victim` | 所属来源（`invoker`、`killer`、`victim`、`civilian`、`special`、`neutral`、`random`） |
| `CreateUnit.RequireOwner` | `false` | 无有效所属时放弃生成 |
| `CreateUnit.RemapAnim` | `false` | 动画使用所属色 |
| `CreateUnit.Mission` / `.AIMission` | `Guard` | 玩家/AI 生成单位的任务 |
| `CreateUnit.Facing` | `0` | 朝向（0-255） |
| `CreateUnit.RandomFacing` | `true` | 随机朝向 |
| `CreateUnit.InheritFacings` | `false` | 继承被摧毁单位朝向 |
| `CreateUnit.InheritTurretFacings` | `false` | 继承被摧毁单位炮塔朝向 |
| `CreateUnit.AlwaysSpawnOnGround` | `false` | 空中动画也在当地地面生成 |
| `CreateUnit.SpawnParachutedInAir` | `false` | 空中生成的单位伞降 |
| `CreateUnit.ConsiderPathfinding` | `false` | 当前格受阻时在附近寻找可通行格 |
| `CreateUnit.SpawnAnim` | 无 | 生成位置播放的动画列表（随机其一） |
| `CreateUnit.SpawnHeight` | `-1` | 覆盖生成高度 |
| `AttachedSystem` | 无 | 动画附着的粒子系统；`Next=` 类型变化时替换 |
| `VisibleTo` | `all` | 可以看到动画的所属方 |
| `VisibleTo.ConsiderInvokerAsOwner` | `false` | 按发射者所属判定可见性 |
| `RestrictVisibilityIfCloaked` | `false` | 物体隐形时隐藏附着动画/尾迹 |
| `DetachOnCloak` | `true` | 物体隐形时移除附着动画 |

启用 Phobos 时，`AttachedSystem` 对所有 `BehavesLike` 类型的粒子系统都会跟随所属动画的当前位置移动（原版 Smoke 路径共用同一坐标跟随）；`CreateUnit=` 的 Jumpjet 分支会把生成格记录到单位的 `LastMapCoords`。

以上键仅在 Phobos 开启时生效；关闭时保持原版行为。
