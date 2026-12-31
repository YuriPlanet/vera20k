---
layout: default
title: "Optionales Tarnen bei Phobos während Nachladen und Reichweite"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Tarnen bei Phobos während Nachladen und Reichweite

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Phobos-Funktion. Der Phobos-Schalter des Spiels aktiviert sie; bei ausgeschaltetem Schalter bleibt das Verhalten von gamemd erhalten.

Bei eingeschaltetem Schalter hält eine Waffe mit `DecloakToFire=no` ihren Schützen nicht mehr an zwei Stellen sichtbar: während die Waffe nachlädt und solange das aktuelle Ziel in Reichweite ist. U-Boote, Delfine und Riesenkraken können daher während des Angriffs wieder abtauchen, und das Boomer-U-Boot tut das mit seinen Torpedos. Ein bereits fliegendes Geschoss zählt weiter für einen Schützen, der sich inzwischen tarnt. Die Schlüssel sind die vorhandenen `DecloakToFire`-Werte der Waffen (Standard `yes`); Phobos fügt keinen INI-Schlüssel hinzu.

## Native Fundstellen

- `TechnoClass::GetROF @ 0x006FCFA0`: Phobos'
  `TechnoClass_RearmDelay_CanCloakDuringRearm` (`0x006FCFE0`) merkt sich
  `TechnoExt::CanCloakDuringRearm = !pWeapon->DecloakToFire` für die Waffe, die
  den Nachladetimer startet. `TechnoClass_IsReadyToCloak_Wrapper` stoppt diesen
  Timer vorübergehend, solange `CanCloakDuringRearm` gesetzt ist, damit die
  Nachlade-Sperre das Tarnen zulässt.
- `TechnoClass::InWeaponRange` (`0x006F7792`): Phobos'
  `TechnoClass_InWeaponRange_DecloakToFire` liefert false, wenn die gewählte
  Waffe eines tarnbereiten Objekts `DecloakToFire=no` hat, sodass die
  Reichweiten-Sperre das Tarnen nicht verhindert.
- `BulletClass::PointerExpired @ 0x004684E0`: Phobos'
  `BulletClass_PointerExpired_OwnerFix` (`0x00468503`) behält den Besitzer
  eines Geschosses, außer das abgelaufene Objekt wird gerade entfernt
  (`UnInit`); ein fliegendes Geschoss zählt daher weiter für einen Schützen,
  der sich inzwischen tarnt.

Quelle: `src/Ext/Techno/Hooks.Cloak.cpp`, `src/Ext/Techno/Hooks.Firing.cpp` und
`src/Misc/Hooks.BugFixes.cpp`, von den Phobos Developers.

## Wo VERA20K es verankert

- `sim/world/techno_ai_cloak.rs`: `stock_cloak_tick_facts` liest das gespeicherte
  Nachlade-Flag und wählt die Reichweiten-Waffe gegen das aktuelle Ziel mit der
  aktuellen Gattling-Stufe.
- `sim/game_entity/gunner.rs`: `rearm_after_fire` speichert
  `!DecloakToFire` der abgefeuerten Waffe in `Seldom::can_cloak_during_rearm`;
  das Feld wird gespeichert, ältere Spielstände migrieren auf false.
- `sim/combat/world_fire/shot_phases.rs`: `rearm_firer` übergibt den
  Phobos-Schalter und das Flag der abgefeuerten Waffe.
- `sim/projectile.rs` und `sim/world/lifecycle/pointer_expiry.rs`:
  `ProjectileStore::pointer_expired` nimmt `keep_source` an, behält den Besitzer
  bei `Detach_All` während Phobos läuft und löscht ihn bei `UnInit`.