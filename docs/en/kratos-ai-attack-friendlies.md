---
layout: default
title: "Allow AI attack friendlies"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# Allow AI attack friendlies

`[CombatDamage] AllowAIAttackFriendlies=` (boolean, default no) stops a computer house's
`TechnoClass::AI_Update` from force-clearing a target that belongs to an ally. It does not make
target scans pick allies; it only lets an already selected allied target stay assigned.

```ini
[CombatDamage]
AllowAIAttackFriendlies=yes
```

Kratos defines it on `CombatDamageData` (`src/Ext/Common/CommonStatus.h`, default false) and
hooks `TechnoClass_Update_NotHuman_ClearTarget_Stand` at `0x6FA45D`
(`src/Hooks/StandExtHook.cpp`). With the switch on, control jumps to `0x6FA472`, skipping the
`Assign_Target(NULL)` at the tail of the computer-house drop (`0x006FA30C..0x006FA46C`). VERA
reads the key in `rules::kratos_ai_attack_friendlies` (inside `kratos_read`, so its presence
turns Kratos on in Auto) and skips the drop in `world::techno_ai::allied_target_drop_step`.
The separate Kratos Stand condition on the same hook is not ported.
