---
layout: default
title: "Phobos 建筑扩展"
lang: zh-CN
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos 建筑扩展

每份构建（包括发布构建）都带这些 Phobos 建筑规则；出现其中任一 Phobos 专属键会为本局开启 Phobos，`SpyEffect.Custom` 为 Ares 共享键，仅在 Phobos 已启用时生效。零售数据不含这些键，因此零售对局仍按原版运行。

```ini
[RULES]                            ; BuildingType
Adjacent.Allowed=                  ; 提供建造范围的建筑类型列表；空表示全部
Adjacent.Disallowed=               ; 不提供建造范围的建筑类型列表
Adjacent.Disallowed.Prohibit=no    ; 禁止在 Disallowed 建筑附近放置
Adjacent.Disallowed.ProhibitDistance=0 ; 单位为格；>0 时覆盖 Prohibit 的 Adjacent 距离
NoBuildAreaOnBuildup=false         ; 建筑播放建造动画时不提供建造范围
IsDestroyableObstacle=false        ; Destroyer 类移动区将其视为可摧毁墙体
EngineerRepairAmount=0             ; 0 为修满，正数为生命值，负数为百分比
BuildingRepairedSound=             ; 音效条目；默认继承 [AudioVisual]
PowersUp.Owner=owner               ; none|owner/self|allies/ally|team|enemies/enemy|all
PowersUp.Buildings=                ; 该建筑加载物可以放置的建筑类型列表
SpyEffect.Custom=yes               ; 启用 Ares/Phobos 渗透逻辑
SpyEffect.VictimSuperWeapon=       ; 被渗透方在建筑处发射的超武
SpyEffect.InfiltratorSuperWeapon=  ; 渗透方在建筑处发射的超武

[INFANTRY]                         ; InfantryType
EngineerRepairAmount=0             ; 0 为修满，正数为生命值，负数为百分比
```

`Adjacent.Allowed` 过滤哪些提供建造范围的建筑类型可以为正在放置的建筑提供范围。`Adjacent.Disallowed` 会排除这些提供者（仅比较同一所属方）；设置 `Adjacent.Disallowed.Prohibit=yes` 后，匹配的提供者会让该处放置直接失败。`Adjacent.Disallowed.ProhibitDistance` 大于 0 时，先用该距离检查被禁止的提供者，再按普通 `Adjacent=` 距离检查可用范围。提供者设置 `NoBuildAreaOnBuildup=yes` 且处于建造任务时，不提供建造范围。

`IsDestroyableObstacle=yes` 使该建筑成为墙体类寻路障碍：无法通过墙体的单位不能通过，`AmphibiousDestroyer`、`InfantryDestroyer` 等可通过墙体的移动区可以规划穿过；若单位没有能对障碍造成伤害的武器，会像原版墙体障碍一样卡住而不是绕开。

工程师维修取建筑与工程师 `EngineerRepairAmount` 计算结果中的较小值。正数最多修复对应生命值，负数最多修复建筑最大生命值的对应百分比，0 修复至满血。`BuildingRepairedSound` 单独覆盖该建筑的维修音效；`<none>` 显式静音该建筑的维修音效。

`PowersUp.Buildings` 接受可放置的建筑类型列表（同时兼容旧键 `PowersUpBuilding`）；`PowersUp.Owner` 控制加载物可放置到哪些所属方的建筑上。安装会消耗处于 limbo 的加载物建筑并把其类型挂到宿主上，宿主侧效果按宿主所属方结算。与 Phobos 相同，仅通过 `PowersUp.Buildings` 提供的建造前提无法可靠提供给 Ares 的建造前提检查，建议改用 LimboDelivery 投放虚拟建筑。

Phobos 已启用且 `SpyEffect.Custom=yes` 时，渗透会立即让被渗透方在建筑中心发射 `SpyEffect.VictimSuperWeapon`，并让渗透方发射 `SpyEffect.InfiltratorSuperWeapon`，同时保留两座超级武器的充能计时器。Phobos 自行读取 `SpyEffect.Custom`，因此无论 Ares 是否启用，该发射都会生效：Ares 启用时以自定义 Ares 渗透效果替换原版 YR 间谍效果；Ares 未启用时，原版 YR 渗透效果仍会执行，并额外发射这两座超级武器。

## VERA20K 归属

- `rules/object_type.rs`、`rules/object_type/reader.rs`、`rules/object_type/queries.rs`：逐类型配置项与音效绑定。
- `rules/building_upgrade.rs`：`PowersUp.Owner` 与 `PowersUp.Buildings`。
- `sim/production/production_placement.rs`：相邻范围、禁止距离与建造中提供者过滤。
- `sim/production/production_repair.rs`：工程师维修上限与按建筑维修音效。
- `sim/building_upgrades.rs`：多宿主与所属方关系的加载物安装。
- `map/resolved_terrain.rs`、`map/resolved_terrain/mutation.rs`、`sim/world/lifecycle/placement.rs`：可摧毁障碍的区域分类、路径发布与区域修复。
- `sim/superweapon/fire.rs`、`sim/world/world_orders.rs`：间谍渗透超武发射。
- `app/presentation/build_perimeter.rs`、`sim/production/production_placement.rs`：过滤后的建造范围预览轮廓。
- `rules/ruleset/loading.rs`、`rules/ruleset/config_hash/later_parts.rs`：关闭 Phobos 时的字段清理与 `phobos-building-extensions-v1` 规则摘要分段。
