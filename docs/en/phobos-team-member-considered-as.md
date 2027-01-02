---
layout: default
title: "Phobos team-member considered-as types"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos team-member considered-as types

`[TechnoType] TeamMember.ConsideredAs=` lists other TechnoTypes that a unit
may stand in for when a team takes members. It applies to the AI's team
recruitment and to the `Create Team` script action. Only technos already on
the map are affected: the key never makes the AI want or produce the listed
type on its own.

```ini
[SOMETECHNO]
TeamMember.ConsideredAs=OTHER,ANOTHER  ; list of TechnoTypes
```

The TaskForce is searched in entry order. An entry accepts the object when
its type is the object's own type, or when its type appears in the object's
list. One object fills one entry per recruitment, so a listed type can take
an earlier entry and leave the object's own type for a later one. The same
rule chooses the entry a member frees when it leaves its team. The list is
kept in INI order.

When a team asks which members it still lacks, an existing member is
subtracted from its own type first. Only when that type is no longer needed
does the list decide: the first listed type that is still missing is
consumed. The AI's production tally uses the same order for objects already
on the map, own type first and then the list, and an object whose considered
type covers the last need leaves no production candidate. An object is still
subject to the ordinary recruit checks (ownership, mission, not already in a
team, the map and team recruit flags); the key changes only the type test.

The map is installed with the team definitions from the live Phobos switch
([the Phobos switch](phobos.md#the-phobos-switch)). With Phobos off, or with
the launch setting **Off**, the processed rules keep the list but the team
definitions do not use it, and stock recruitment keeps exact type identity.

Source: Phobos reads `TechnoTypeExt::TeamMember_ConsideredAs` in
`src/Ext/TechnoType/Body.cpp` (the field is declared in
`src/Ext/TechnoType/Body.h`) and hooks four native sites in
`src/Ext/Team/Hooks.cpp`:

- `TeamClass_CanAddMember_Consideration @ 0x006EA6BE` — `Can_Add_Member`
  finds the first TaskForce entry whose type is the object's own type or is
  in its list.
- `TeamClass_LiberateMember_Consideration @ 0x006EA8E7` — leaving a team
  uses the same search to find the entry the member occupied.
- `TeamClass_RecruitMember_Consideration @ 0x006EAD73` — recruitment accepts
  an object when the current entry's type matches its own type or its list.
- `TeamClass_GetTaskForceMissingMemberTypes_Consideration @ 0x006EF57F` —
  the missing-member scan takes the object's own type first, then walks its
  list in INI order and removes the first type that is still missing.

## Where VERA20K owns it

- `rules/object_type.rs` — the per-type `team_member_considered_as` string
  list, kept in INI order.
- `rules/object_type/reader.rs` — the Phobos read of
  `TeamMember.ConsideredAs`, read through the `0x800`-byte INI buffer, with
  empty entries dropped.
- `sim/teams/definitions.rs` — the `member_considered_as` map and its
  `considered_as`, `accepts`, `entry_slot` and `remove_needed` operations.
- `sim/teams/registry_install.rs` — builds the map from the rules when the
  team definitions are installed, only while `RuleSet::phobos()` says Phobos
  plays.
- `sim/teams/saved.rs` — the map travels in the saved team definitions;
  a save without the field reads it as empty.
- `sim/team_script_vm/mod.rs` — `needed_types` removes a present member
  through `remove_needed`.
- `sim/team_script_vm/membership.rs` — `Can_Add` and recruitment choose the
  first accepted TaskForce entry, and the live Unit/Infantry/Aircraft paths
  use the same type test.
- `sim/team_script_vm/parallel_team.rs` — the pre-indexed recruit buckets
  hold each object under its own type and every listed type, with duplicates
  removed.
- `sim/team_script_vm/roster.rs` — leaving a team finds the entry through
  `entry_slot`.
- `sim/team_script_vm/ai_team_creation.rs` — a campaign team with no factory
  admits an entry through an owned object that is considered as that entry's
  type.
- `sim/ai_unit_choice.rs` — the production tally gives each map object its
  own type first, then the listed types in INI order, and consumes at most
  one need per object.

## Compatibility notes

- Only same-class targets are installed. Native recruitment walks the class
  array of the TaskForce entry's type, so a Vehicle listed by an InfantryType
  (or the reverse) is not reached by the paths VERA ports; the install drops
  it instead of keeping a mapping no recruit path can use.
- `TeamMember.ConsideredAs` is read through the same 0x800-byte INI buffer
  as the other Phobos value lists; a longer value is truncated at that
  buffer.
- A save written before this field existed loads its saved team definitions
  with an empty map, so that save keeps exact type matching. A save written
  with the feature keeps the map it was written with.
