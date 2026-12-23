---
layout: default
title: "KI darf Freunde angreifen"
lang: de
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# KI darf Freunde angreifen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

`[CombatDamage] AllowAIAttackFriendlies=` (Boolean, Standard nein) verhindert, dass
`TechnoClass::AI_Update` eines Computerhauses ein Ziel gewaltsam entfernt, das einem Verbündeten
gehört. Es lässt Zielscans keine Verbündeten auswählen; es hält nur ein bereits ausgewähltes
verbündetes Ziel zugewiesen.

```ini
[CombatDamage]
AllowAIAttackFriendlies=yes
```

Kratos definiert den Wert auf `CombatDamageData` (`src/Ext/Common/CommonStatus.h`, Standard
false) und hakt `TechnoClass_Update_NotHuman_ClearTarget_Stand` bei `0x6FA45D` ein
(`src/Hooks/StandExtHook.cpp`). Bei aktivem Schalter springt die Steuerung nach `0x6FA472` und
überspringt das `Assign_Target(NULL)` am Ende des Computerhaus-Drops
(`0x006FA30C..0x006FA46C`). VERA liest den Schlüssel in `rules::kratos_ai_attack_friendlies`
(innerhalb `kratos_read`, sodass sein Vorhandensein Kratos im Auto-Modus einschaltet) und
überspringt den Drop in `world::techno_ai::allied_target_drop_step`. Die separate
Kratos-Stand-Bedingung am selben Hook wird nicht portiert.
