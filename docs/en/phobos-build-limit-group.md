---
layout: default
title: "Build limit groups"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Build limit groups

This Phobos feature runs in every build and reads its keys only when Phobos
participates in the match. It lets several TechnoTypes share build caps.

```ini
[General]
BuildLimitGroup.ContentIfAnyMatch=false            ; boolean
BuildLimitGroup.NotBuildableIfQueueMatch=false     ; boolean

[TechnoType]
BuildLimitGroup.Types=GI,ZEALOT                    ; TechnoTypes in the group
BuildLimitGroup.Nums=10                            ; one shared total, or per-type limits
BuildLimitGroup.Factor=1                           ; capacity one owned instance uses
BuildLimitGroup.ContentIfAnyMatch=                 ; per-type override of the global boolean
BuildLimitGroup.NotBuildableIfQueueMatch=          ; per-type override of the global boolean
BuildLimitGroup.ExtraLimit.Types=FACTORY           ; owned types that raise the limits
BuildLimitGroup.ExtraLimit.Nums=10                 ; capacity each extra adds
BuildLimitGroup.ExtraLimit.MaxCount=3              ; per-extra count cap (0 = uncapped)
BuildLimitGroup.ExtraLimit.MaxNum=100              ; per-limit cap after extras (0 = uncapped)
```

- `BuildLimitGroup.Types` lists the TechnoTypes sharing the group and
  `BuildLimitGroup.Nums` supplies the limits. A type's own `BuildLimitGroup`
  keys drive its check; the group only works when both lists are nonempty.
- As authored, `Types` only declares the members: add `Nums` to the types
  that should enforce a cap.
- With one `Nums` value, each owned member contributes `owned * Factor` to
  one shared total. With several values, they pair by index with `Types` and
  each member has its own limit.
- `Factor` defaults to 1 and counts how much capacity each owned instance
  uses (for example a 1-point infantry and a 2-point Zealot). Owned counts
  do not add a `DeploysInto`/`UndeploysInto` partner to a member's count.
- `ContentIfAnyMatch` defaults to false. With several `Nums` values, true
  treats the group as full when any member's `owned * Factor` reaches its
  paired limit (a target member also accounts for the new unit's capacity);
  false treats it as full only when every member has reached its paired
  condition.
- `NotBuildableIfQueueMatch` defaults to false. When true, waiting orders
  count toward the limit and are removed when the group stops production;
  when false waiting orders are ignored and only live owned units (including
  an active factory product) count, so they remain queued until the owned
  count reaches the cap. Both booleans can be set globally in `[General]` and
  overridden per TechnoType.
- `ExtraLimit.Types` and `ExtraLimit.Nums` add capacity for every owned
  extra-type instance (`MaxCount` caps the counted instances, `MaxNum` caps
  each resulting limit). For building upgrade types the installed upgrade
  count is used.
- Queue cleanup only removes waiting orders. It never deletes or resets the
  active factory product, so changing the number of factories of a type does
  not reset its production progress.

The keys select Phobos when present in the game data. With Phobos off they
do nothing, and an authored block or non-default global boolean enters the
multiplayer rules digest through its own tagged part.