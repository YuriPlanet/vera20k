# Deploy filtering (`LowDeployPriority`, `HighDeployPriority`, `DeployForbidTypes`)

Phobos' deploy filter keeps a multi-object deploy selection to its highest
priority types or skips a type whose `DeployForbidTypes=` names any selected
type, including its own.

```ini
[Phobos]
PriorityDeployFiltering=yes

[HARV]
LowDeployPriority=yes

[APOC]
HighDeployPriority=yes
DeployForbidTypes=HARV,CMIN
```

## Rules keys

- `[TechnoType] LowDeployPriority=` (`Valueable<bool>`, default `no`,
  `Ext/TechnoType/Body.cpp:767`, declaration `Body.h:42`).
- `[TechnoType] HighDeployPriority=` (`Valueable<bool>`, default `no`,
  `Ext/TechnoType/Body.cpp:769`, declaration `Body.h:48`).
- `[TechnoType] DeployForbidTypes=` (`ValueableVector<TechnoTypeClass*>`,
  default empty, `Ext/TechnoType/Body.cpp:770`, declaration `Body.h:49`).

Every techno category reads them while Phobos plays. `DeployForbidTypes` tokens
are comma-separated type names; blank, `none` and unknown names are skipped when
the complete type table is bound.

## Client switch

`[Phobos] PriorityDeployFiltering=`, default `yes` (`Phobos.INI.cpp:46`, read
`:94`). With it off, the high/low priority rules do not run;
`DeployForbidTypes` still does.

## Native evidence

`ProcessDeployCommand_DeployFilter` hooks `0x730D0F`
(`Ext/Techno/Hooks.Misc.cpp:941-993`). With more than one object selected it
collects every selected techno's type and derives the selection rank: `1` when
any selected type has `HighDeployPriority=yes`, else `0` when any selected type
does not have `LowDeployPriority=yes`, else `-1` (all low priority). For each
current object:

- if any selected type (including the current object's own type) appears in its
  `DeployForbidTypes`, skip its deploy event regardless of the client switch;
- with `PriorityDeployFiltering=yes`, rank `1` skips objects without
  `HighDeployPriority=yes`, and any rank `>= 0` skips `LowDeployPriority=yes`
  objects.

A selection of one object is never filtered; a selection of low-priority
objects only has rank `-1` and is not skipped.

## Where VERA20K owns it

- `rules::object_type::ObjectType::phobos_low_deploy_priority`,
  `phobos_high_deploy_priority` and `phobos_deploy_forbid_types`.
- `rules::ruleset::loading`: `bind_phobos_type_lists` resolves
  `DeployForbidTypes` to canonical type IDs after the complete type list exists.
- `app::persistence::phobos_settings::PhobosClientSettings::priority_deploy_filtering`.
- `app::presentation::state_owners::MatchDisplayToggles::priority_deploy_filtering`.
- `app::input::dispatch::unit_orders::deploy_key_commands_filtered`: after the
  native admission and deployed/undeployed filters, `deploy_priority_snapshot`
  derives the raw selection's rank and selected types, and `deploy_filter_skips`
  applies `DeployForbidTypes` and the priority switch.
- Digest part `phobos-low-deploy-priority-v1` names all three keys and folds
  every type with a non-default value while Phobos plays.

The raw ordered selection counts every selected object, including objects the
deploy walk would refuse; an existing object whose type is missing from the
rules keeps `HighDeployPriority=no`, `LowDeployPriority=no` and an empty forbid
list.
