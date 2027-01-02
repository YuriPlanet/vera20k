# 部署过滤（`LowDeployPriority`、`HighDeployPriority`、`DeployForbidTypes`）

Phobos 的部署过滤让多选部署只保留最高优先级的类型，或在某类型的
`DeployForbidTypes` 包含选中列表中的任意类型（包括自身类型）时跳过该类型的部署。

```ini
[Phobos]
PriorityDeployFiltering=yes

[HARV]
LowDeployPriority=yes

[APOC]
HighDeployPriority=yes
DeployForbidTypes=HARV,CMIN
```

## 规则键

- `[TechnoType] LowDeployPriority=`（`Valueable<bool>`，默认 `no`，
  `Ext/TechnoType/Body.cpp:767`，声明 `Body.h:42`）。
- `[TechnoType] HighDeployPriority=`（`Valueable<bool>`，默认 `no`，
  `Ext/TechnoType/Body.cpp:769`，声明 `Body.h:48`）。
- `[TechnoType] DeployForbidTypes=`（`ValueableVector<TechnoTypeClass*>`，
  默认空，`Ext/TechnoType/Body.cpp:770`，声明 `Body.h:49`）。

Phobos 生效时所有单位类别都会读取这些键。`DeployForbidTypes` 使用逗号分隔的
类型名；完整类型表绑定后，空白、`none` 与未知名称会被跳过。

## 客户端开关

`[Phobos] PriorityDeployFiltering=`，默认 `yes`（`Phobos.INI.cpp:46`，读取
`:94`）。关闭后高/低优先级规则不生效，但 `DeployForbidTypes` 仍然生效。

## 原生证据

`ProcessDeployCommand_DeployFilter` 挂钩 `0x730D0F`
（`Ext/Techno/Hooks.Misc.cpp:941-993`）。选择多于一个对象时，它收集每个选中
单位的类型并得出选择等级：任意选中类型有 `HighDeployPriority=yes` 时为 `1`；
否则任意选中类型没有 `LowDeployPriority=yes` 时为 `0`；否则为 `-1`（全部低
优先级）。对每个当前对象：

- 若任意选中类型（包括当前对象自身的类型）出现在其 `DeployForbidTypes` 中，
  不论客户端开关如何都跳过部署事件；
- `PriorityDeployFiltering=yes` 时，等级 `1` 会跳过没有 `HighDeployPriority=yes`
  的对象，等级 `>= 0` 会跳过 `LowDeployPriority=yes` 的对象。

只选择一个对象时不会过滤；只选择低优先级对象时等级为 `-1`，不会被跳过。

## VERA20K 中的归属

- `rules::object_type::ObjectType::phobos_low_deploy_priority`、
  `phobos_high_deploy_priority` 与 `phobos_deploy_forbid_types`。
- `rules::ruleset::loading`：`bind_phobos_type_lists` 在完整类型表存在后将
  `DeployForbidTypes` 解析为规范类型 ID。
- `app::persistence::phobos_settings::PhobosClientSettings::priority_deploy_filtering`。
- `app::presentation::state_owners::MatchDisplayToggles::priority_deploy_filtering`。
- `app::input::dispatch::unit_orders::deploy_key_commands_filtered`：在原生准入与
  已部署/未部署过滤之后，由 `deploy_priority_snapshot` 计算原始选择的等级和选中
  类型，再由 `deploy_filter_skips` 应用 `DeployForbidTypes` 与优先级开关。
- 规则摘要部分 `phobos-low-deploy-priority-v1` 覆盖全部 3 个键，并在 Phobos
  生效时折叠每个具有非默认值的类型。

原始有序选择会统计每个选中对象，包括部署遍历会拒绝的对象；存在于世界中但规则
缺少其类型的对象按 `HighDeployPriority=no`、`LowDeployPriority=no` 和空禁止
列表处理。
