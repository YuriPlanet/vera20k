---
layout: default
title: "Optionale kritische Treffer von Phobos"
lang: de
---

# Optionale kritische Treffer von Phobos

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Merkmal ist in jedem Build enthalten. Ist der Phobos-Schalter des Spiels an (`[VERA] Phobos=`, die Optionseinstellung, `[General] Phobos=` oder ein Phobos-eigener Schlüssel in den geladenen Regeln; siehe [Phobos](phobos.md)), erhalten Sprengköpfe eine Chance auf einen kritischen Treffer: Ein Treffer kann zusätzlichen Schaden verursachen, einen zweiten Sprengkopf auf das Ziel abfeuern und eine Animation abspielen. Mit Retail-Daten ist der Schalter aus; ein Standardspiel führt nie zu einem kritischen Treffer und spielt wie `gamemd.exe`.

```ini
[WarheadType]                       ; rulesmd.ini
Crit.Chance=5%                      ; per-hit chance (also an absolute number)
Crit.ExtraDamage=50                 ; extra damage on a critical
Crit.ExtraDamage.ApplyFirepowerMult=no
Crit.Warhead=                       ; a second warhead detonated on the target
Crit.Warhead.FullDetonation=no      ; full cell spread instead of one target
Crit.AnimList=                      ; animations, one plays on a critical
Crit.AnimList.PickRandom=no         ; pick one instead of the first alive
Crit.AnimList.CreateAll=no          ; create every listed animation
Crit.AnimOnAffectedTargets=no       ; play on each affected target instead
Crit.ActiveChanceAnims=             ; anims shown while the chance is armed
Crit.ApplyChancePerTarget=no        ; [CombatDamage]
Crit.SuppressWhenIntercepted=no     ; [CombatDamage]
ApplyPerTargetEffectsOnDetonate=no  ; [CombatDamage]

[TANK]
ImmuneToCrit=no                     ; TechnoType never takes a critical
VeteranAbilities=CRITCHANCE         ; rank ability: +[General] VeteranCritChance
EliteAbilities=CRITCHANCE           ; (RELOAD/EMPTY_RELOAD/RANGE/CRITIMMUNE parse too)

[General]
VeteranCritChance=0.05              ; the rank ability's per-rank bonus
```

`CRITCHANCE` ist der Rangfähigkeitsmarker, der die kritische Chance des Trägers um `[General] VeteranCritChance` pro Rang erhöht; `CRITIMMUNE`, `RELOAD`, `EMPTY_RELOAD` und `RANGE` werden parallel analysiert, aber nur `CRITCHANCE` und `CRITIMMUNE` haben Verbraucher in dieser Kette.

`Crit.Multiplier`, `Crit.ExtraChance`, `Crit.AllowWarheads` und `Crit.DisallowWarheads` eines AttachEffectTypes skalieren oder steuern die Chance, während der Effekt gehalten wird; siehe [AttachEffect](phobos-attach-effect.md).

## Wo VERA20K es besitzt

- `rules/phobos_crit.rs`: der Sprengkopf-`Crit_*`-Block (`WarheadTypeExt::LoadFromINI`-Befehl), die `[CombatDamage]`/`[General]`-Standardeinstellungen und die Rangfähigkeitsanalyse (`ReadAdditionalAbilities`).
- `sim/combat/crit.rs`: `GetCritChance`/`ApplyCrit` (`Detonate.cpp:525..608, 735..778`) innerhalb des Gefechtskopfdurchgangs pro Ziel, aufgerufen von `BulletClass_Detonate 0x46920B` und `MapClass_DamageArea 0x489286`. Der Durchgang verläuft vor dem Schaden im ursprünglichen Gebiet, sodass ein von ihm getötetes Ziel verschwunden ist, wenn der Hauptsprengkopf abfeuert.
- `rules/object_type.rs`: `ImmuneToCrit`.

## Reste

- Der Pro-Ziel-Pass läuft nur im normalen Schadenszweig der Kugeldetonation und in `DamageArea`; Phobos lässt es vor dem gesamten Kugelarm laufen, sodass ein Sprengkopf an einem speziellen Zweig (Ivan-Bombe, Gedankenkontrolle, Temporal, Locomotor, ...) seinen kritischen Wurf und das Präfix-Ziehen überspringt.
- Von den Mitgliedern von `PossibleCellSpreadDetonate` liest VERA nur die AttachEffect-Listen; ein Sprengkopf, der nur ein ungelesenes Mitglied einstellt, überspringt die beiden Pufferentnahmen, die das System pro Detonation durchführt, und verschiebt so den RNG-Strom des Szenarios.
- Die Liste pro Ziel verwendet die Bereichsempfängersammlung anstelle von Phobos‘ `getCellSpreadItemsExt`-Walk, sodass Mitgliedschaft und Befehl unterschiedlich sein können (keine Luftphase, unterschiedliche Zellfilter).
