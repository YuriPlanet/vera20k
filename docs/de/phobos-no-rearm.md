# Kein Nachladen und kein Munitionsnachladen

`NoRearm.*` und `NoReload.*` halten einen laufenden Nachlade- oder
Munitionsnachladetimer an, solange ein Techno unter EMP steht, deaktiviert ist
oder von einer Temporal-Waffe gehalten wird.

| Schlüssel | Geltungsbereich | Standard |
|---|---|---|
| `NoRearm.UnderEMP=` | `[General]`, `[TechnoType]` | `no` |
| `NoRearm.Temporal=` | `[General]`, `[TechnoType]` | `no` |
| `NoReload.UnderEMP=` | `[General]`, `[TechnoType]` | `no` |
| `NoReload.Temporal=` | `[General]`, `[TechnoType]` | `no` |

Typwerte sind `Nullable<bool>` und fallen auf den passenden
`[General]`-Wert zurück (`Ext/TechnoType/Body.cpp:1054-1057`,
`Ext/Rules/Body.cpp:383-386`).

```ini
[General]
NoRearm.UnderEMP=yes
NoReload.UnderEMP=yes

[TankType]
NoRearm.Temporal=yes
```

## Verhalten

- `TechnoExt::UpdateRearmInEMPState` (`Ext/Techno/Body.Update.cpp:866-880`,
  aufgerufen aus `OnEarlyUpdate` bei `:23`) hält den Nachladetimer, wenn
  `NoRearm.UnderEMP` wahr ist, und den Munitionsnachladetimer, wenn
  `NoReload.UnderEMP` wahr ist, während das Techno unter EMP steht oder
  deaktiviert ist. Jeder haltende Besuch führt `StartTime++` auf einem
  laufenden Timer aus (`InProgress`: gestartet mit Restzeit zu diesem Frame;
  ein abgelaufener, aber noch tickender Timer wird nicht gehalten).
- `TechnoExt::UpdateRearmInTemporal` (`:882-895`, über
  `TemporalClass_AI @ 0x71A88D`) tut dasselbe mit den `*.Temporal`-Schlüsseln
  für das Ziel einer Temporal-Waffe, solange deren Warp noch Zeit hat.

## Zuständigkeit in VERA20K

- `rules::object_type::ObjectType::{phobos_no_rearm_under_emp, phobos_no_rearm_temporal, phobos_no_reload_under_emp, phobos_no_reload_temporal}`.
- `rules::phobos_globals::PhobosGlobals::{no_rearm_under_emp, no_rearm_temporal, no_reload_under_emp, no_reload_temporal}`.
- `sim::phobos_no_rearm` implementiert beide `Simulation`-Einstiege über
  `RearmTimer::delay_one_frame` und `GameEntity::delay_ammo_reload_one_frame`.
- `sim::temporal::temporal_update_head` ruft den Temporal-Zweig vor dem
  `remaining > 0`-Rückkehr auf; `sim::world::techno_ai::common_body::techno_common_post`
  ruft den EMP-Zweig nach der Discovery und vor dem Ares-EMP-Erholungstakt auf.
- Der Digest-Teil `phobos-no-rearm-v1` nennt alle vier Schlüssel und faltet die
  Global- und Typwerte, solange Phobos aktiv ist.
- Tests liegen in `sim::combat::no_rearm_tests`.

## Kompatibilitätshinweise

- Beide Halte entsprechen dem `StartTime++`-Ankerstoß von Phobos nur für
  laufende (gestartete und nicht abgelaufene) Timer. Der Originaltimer bleibt
  ein einfacher Countdown; es gibt keinen separaten Pausenzustand.
- Der Temporal-Halt läuft nur auf dem noch laufenden Warp-Pfad; endet oder
  löst sich der Warp früh, wird das Ziel wie bisher gelöscht bzw. gibt seine
  Timer frei.
