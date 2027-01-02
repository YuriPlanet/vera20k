# Passagierbehandlung beim Fahrertod (`DriverKilled.*`)

Phobos erlaubt einem Fahrzeug zu wählen, ob verbleibende Passagiere bei einem
passiven Besitzerwechsel durch Fahrertod an Bord bleiben und ob aussteigende
Passagiere zerstört statt ausgeworfen werden.

```ini
[CombatDamage]
DriverKilled.KeptPassengers=false      ; Valueable<bool>
DriverKilled.KillPassengers=false      ; Valueable<bool>

[SOMETECHNO]
DriverKilled.KeptPassengers=           ; Nullable<bool>, fällt auf [CombatDamage] zurück
DriverKilled.KillPassengers=           ; Nullable<bool>, fällt auf [CombatDamage] zurück
```

## Verhalten

- `TechnoExt::ApplyKillDriver` (`Ext/Techno/Body.cpp:930-1017`, der
  Fahrerwechsel-Körper `100458F3..10045953`) liest beide Schlüssel nach dem
  Entfernen des Bedieners (`_ANY_` entfernt den Kopf; `Operator.Types=` entfernt
  den ersten Treffer).
- Ist der neue Besitzer ein passives Haus (`MultiplayPassive=yes`) und
  `KeptPassengers.Get(global)` wahr, wird der Passagierdurchlauf übersprungen
  und alle verbleibenden Passagiere bleiben an Bord.
- Andernfalls steigt jeder verbleibende Passagier über `depart_cargo_head` aus.
  Bei `KillPassengers.Get(global)` wahr wird jedes Aussteigen als registrierte
  Zerstörung (`record_kill_and_uninit`) ohne `EjectRandomly`-Versuch oder
  -Ziehung verbucht; sonst läuft der normale Auswurfversuch.
- Typschlüssel sind `Nullable<bool>` und fallen auf den passenden
  `[CombatDamage]`-Globalwert zurück; beide sind standardmäßig `no`.

## Zuständigkeit in VERA20K

- `rules::phobos_driver_killed::PhobosDriverKilled` und
  `ObjectType::phobos_driver_killed` halten die Typschlüssel;
  `rules::phobos_globals::PhobosGlobals::{driver_killed_kept_passengers,
  driver_killed_kill_passengers}` halten die Globals.
- `sim::vehicle_theft::driver_kill::Simulation::ares_replace_driver` wendet
  beide wirksamen Werte nach dem Entfernen des Bedieners und bei aktivem
  `rules.phobos()` an.
- Der Digest-Teil `phobos-driver-killed-v1` nennt beide Schlüssel und faltet
  globale und typbezogene Werte, wenn Phobos aktiv ist und ein Wert vom
  Standard abweicht.
- Regressionstests liegen in `sim::vehicle_theft::driver_kill::tests`.

## Ares-Fahrerwechselpfad

- **Ares-Fahrerwechselkette.** Phobos hängt `ApplyKillDriver` nur ein, während
  es die Adresse von `KillDriver` aus Ares 3.0/3.0p1 ersetzt
  (`Misc/Hooks.Ares.cpp:486-487,622-623`); auch natives Phobos ohne diese
  Ares-Kette erreicht den Passagierdurchlauf nicht. VERA20K bildet das ab,
  indem es die Schlüssel innerhalb von `ares_replace_driver` anwendet, dem
  Ares-Fahrerwechselpfad. Bei `[Phobos] Phobos=no` werden die Schlüssel auch
  bei einem Fahrerwechsel ignoriert; mit aktivem Phobos und ohne
  Fahrerwechsel bleiben sie ruhend.
