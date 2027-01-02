---
layout: default
title: "Phobos 超级武器扩展"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 超级武器扩展

所有 VERA20K 构建都包含这些功能；只有启用 Phobos 时才会生效。键名与默认值随 Phobos 超级武器文档。

## 可用性与瞄准限制

- `SW.AllowPlayer` / `SW.AllowAI` 与 `SW.TechLevel` 决定所属方能否使用该超武。
- `SW.Shots` 限制所属方成功发射该超武的次数（负数表示不限制）；可用性查询在已达次数上限时返回不可用。
- `SW.AuxTechnos` / `SW.NegTechnos` 检查拥有的在场与 Limbo 科技对象；LimboDelivery 的虚拟建筑同样计入。
- `SW.Designators`、`SW.Inhibitors`、`SW.AnyDesignator`、`SW.AnyInhibitor` 以及科技对象上的
  `DesignatorRange` / `InhibitorRange` 限制瞄准；未设置半径时取 `Sight`。半径读取在无 Ares 的
  Phobos 游戏中也会执行，且共享的 Ares 键名不会单独触发任一扩展开关。

## 虚拟投放、发射效果与联动超武

- `LimboDelivery.Types`、`.IDs`、`.RollChances`、`.RandomWeightsN` 创建带追踪的虚拟建筑，并更新
  建造上限、建造前提、辅助提供者与充能/燃料重检；它们没有地图实体。虚拟建筑参与工业工厂类
  造价因子、矿石精炼器加成、间谍卫星提供者、建造前提与 `BuildLimit=` 计数，并在 Ares 形态下
  计入 `KeepAlive` 的终局存活判定与 Ares 触发事件。
- `LimboKill.AffectsHouse`、`.IDs`、`.Counts` 移除带追踪的虚拟建筑；旧的 `LimboKill.Affected`
  仅作为 `LimboKill.AffectsHouse` 的兼容别名，后者优先。
- `SW.Next` 及其 `.RealLaunch`、`.IgnoreInhibitors`、`.IgnoreDesignators`、`.RollChances`、
  `.RandomWeightsN` 在同一目标格连续发射超武。
- `SW.Link` 及其 `.Grant`、`.Ready`、`.Reset`、`.RollChances`、`.RandomWeightsN` 联动其他超武；
  新授予的一次性超武遵循 `SW.InitialReady`。
- `Message.LinkedSWAcquired` / `EVA.LinkedSWAcquired` 向发射方发送联动提示。

## 目标武器与单位转换

- `Detonate.Weapon`、`Detonate.Warhead`、`Detonate.Damage`、`Detonate.AtFirer` 与
  `Detonate.Warhead.Full` 使用完整的武器/弹头引爆路径落点结算：`Detonate.Weapon` 走武器引爆
  （含弹道/武器专属表现与弹头效果），`Detonate.AtFirer` 优先取发射建筑坐标，没有发射建筑时按
  当前 Phobos 源码的 `CoordStruct::Empty` 在 `(0,0)` 结算。旧中文文档写的“没有发射者则不会
  释放”与当前 Phobos 源码不一致。无法解析的 `Detonate.Weapon` 按空武器处理并回退到
  `Detonate.Warhead`（`Detonate.Warhead.Full` 决定走完整弹头引爆还是 `DamageArea`）。
- `ConvertN.From`、`ConvertN.To`、`ConvertN.AffectsHouse`、`Convert.ResetValues` 转换步兵、载具和
  飞行器；默认所属方掩码为 `owner`（旧中文文档的 `team` 是滞后翻译，当前 Phobos 源码与英文文档
  均为 `owner`）。已放置的运输工具载员、建筑驻军（`InfantryAbsorb`/`UnitAbsorb` 等容器中的
  `FootClass`）会一并转换，并刷新运输工具货舱中的载员尺寸与容量关系；建筑本身不转换。
  `Convert.AffectedHouses` 为旧别名，存在 `Convert.AffectsHouse` 时以后者为准。

## 其他键

- `[General] AISuperWeaponDelay` 用所属方计时器覆盖 AI 超武检查延迟；值 <= 0 时每帧检查。
- `TabIndex` 将超武图标放入建筑、防御、步兵或载具侧栏。
- `EMPulse.WeaponIndex` 选择 EMP 炮建筑开火使用的武器槽；负数时按 EMP 目标执行
  `SelectWeapon` 自动选择武器槽。`EMPulse.SuspendOthers` 在其他 EMP 超武发射期间暂时挂起其余
  同类超武；发射建筑先被摧毁或不再处于开火状态时，下一次所属方超武更新会清理挂起条目并恢复。
- `Message.Activated.Owner/Allies/Enemies` 与 `EVA.Activated.Owner/Allies/Enemies` 按发射方、盟友、
  敌人分别发送文本和 EVA；引擎路径成功发射时会补发 Ares 事件 77（Launch）与 75（Activated）。
- 新增的所属方状态、虚拟建筑与超武次数字段已登记到快照布局迁移历史（`8C9A1BA7`），旧存档可以
  正常迁移。

## 已知边界

- 虚拟 Limbo 建筑仍不执行全部真实建筑交互：上游 LimboCreate 的 `ConYards`/`SecretLabs` 列表、
  `PowerPlantEnhancer`、虚拟对象的 `AutoDeath`、`RecheckPower` 与侦察解锁副作用尚未建模；
  文档保证生效的造价因子、精炼器、间谍卫星、KeepAlive、建造前提/上限以及超武可用性相关提供者
  已实现。
- `KeepAlive` 沿用 Phobos 挂接 Ares 存活检查的形态，仅在 Ares 形态且启用 Phobos 时计数。
