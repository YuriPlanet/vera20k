# 低部署优先级

`LowDeployPriority=yes` 标记一种单位：当选择中还包含非低优先级对象时，部署键可以跳过它。

```ini
[Phobos]
PriorityDeployFiltering=yes

[HARV]
LowDeployPriority=yes
```

## 规则键

`[TechnoType] LowDeployPriority=`（`Valueable<bool>`，默认 `no`，`Ext/TechnoType/Body.cpp:767`，声明 `Body.h:42`）。Phobos 生效时所有单位类别都会读取。

## 客户端开关

`[Phobos] PriorityDeployFiltering=`，默认 `yes`（`Phobos.INI.cpp:46`，读取 `:94`）。关闭后类型键不生效。

## 原生证据

`ProcessDeployCommand_LowDeployPriority` 挂钩 `0x730D0F`（`Ext/Techno/Hooks.Misc.cpp:931-956`）。开关开启且选择了多个对象时，类型为 `LowDeployPriority=yes` 的对象会在有序选择中存在任意非低优先级单位时跳过部署事件；其他选中对象照常部署。只选择一个对象，或只选择低优先级对象时不会过滤。

## VERA20K 中的归属

- `rules::object_type::ObjectType::phobos_low_deploy_priority`。
- `app::persistence::phobos_settings::PhobosClientSettings::priority_deploy_filtering`。
- `app::presentation::state_owners::MatchDisplayToggles::priority_deploy_filtering`。
- `app::input::dispatch::unit_orders::deploy_key_commands_filtered`：在原生准入与已部署/未部署过滤之后，仅当选择中存在非低优先级对象时丢弃低优先级对象。
- 规则摘要部分 `phobos-low-deploy-priority-v1` 覆盖 `LowDeployPriority`。

## 残留

- 原生挂钩检查原始 `CurrentObjects` 数组（包括部署遍历会拒绝的对象）；VERA 在丢弃任何对象前对同一有序选择应用过滤，因此这些对象仍会被视为非低优先级。
- 规则未知类型的单位不参与，这与部署遍历现有准入行为一致。
