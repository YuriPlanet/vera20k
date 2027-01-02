---
layout: default
title: "Transportpassagiere, offene Feuerluken und geteilte Munition"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Transportpassagiere, offene Feuerluken und geteilte Munition

Jeder VERA20K-Build enthält diese Gruppe von Phobos-Funktionen für Transport und Passagiere. Regeln, Modus oder Karte schalten den Phobos-Schalter über einen dieser Schlüssel ein (sofern nicht ausdrücklich `[General] Phobos=no` gesetzt ist) oder über `[General] Phobos=yes`; ein ausdrückliches `[General] Phobos=no` hält Transport, Passagierbesitz und Munition auch bei vorhandenen Schlüsseln im Originalverhalten, und mit Originaldaten bleibt der Schalter aus.

Diese Schlüssel gehören zu Phobos' `TechnoTypeExt` und `RulesExt` (`Ext/TechnoType/Body.cpp`, `Ext/Rules/Body.cpp`). VERA liest die Typschlüssel für jeden TechnoType in `src/rules/object_type.rs` und die globalen Schlüssel in `src/rules/phobos_globals.rs`; der Block `phobos-transport-passengers-v1` in `src/rules/ruleset/config_hash.rs` steuert, ob sie in den Mehrspieler-Regel-Digest gelangen.

## Automatisches Löschen von Passagieren

`PassengerDeletion.*` ist bereits vollständig über die Digitalanzeige-/AutoDeath-Kette implementiert: `Rate`, `Rate.SizeMultiply`, `UseCostAsRate`, `CostMultiplier`, `CostRateCap`, `AllowedHouses`, `DontScore`, `Soylent`, `SoylentMultiplier`, `SoylentAllowedHouses`, `DisplaySoylent`, `DisplaySoylentToHouses`, `DisplaySoylentOffset`, `ReportSound`, `Anim` und `UnderEMP`, und folgt dem Phobos-Schalter. Schlüsselliste, Uhr und Löschreihenfolge stehen in der [Digitalanzeige](phobos-digital-display.md).

## Offene Transporte und Passagierfeuer

Ein Transport mit `OpenTopped=yes` lässt seine Passagiere mit ihren eigenen Waffen nach außen feuern. Die globalen Schlüssel stehen in `[General]`, die Typschlüssel am `[TechnoType]` des Transports oder Passagiers. Ein nicht gesetzter Typschlüssel fällt auf den globalen Wert zurück.

```ini
[General]
OpenTopped.IgnoreRangefinding=no
OpenTopped.AllowFiringIfDeactivated=yes
OpenTopped.AllowFiringIfAttackedByLocomotor=yes
OpenTopped.ShareTransportTarget=yes
OpenTopped.DecloakToFire=no
OpenTopped.FireWhileMoving=yes
OpenTopped.FireWhileMoving.BasedOnDestination=no
OpenTransport.FireWhileMoving=yes

[TransportType]
OpenTopped.RangeBonus=                 ; Ganzzahl; unset nutzt [CombatDamage] OpenToppedRangeBonus
OpenTopped.DamageMultiplier=           ; Gleitkomma; unset nutzt [CombatDamage] OpenToppedDamageMultiplier
OpenTopped.WarpDistance=               ; Ganzzahl; unset nutzt [CombatDamage] OpenToppedWarpDistance
OpenTopped.IgnoreRangefinding=         ; Boolean; unset nutzt [General]
OpenTopped.AllowFiringIfDeactivated=   ; Boolean; unset nutzt [General]
OpenTopped.AllowFiringIfAttackedByLocomotor= ; Boolean; unset nutzt [General]
OpenTopped.ShareTransportTarget=       ; Boolean; unset nutzt [General]
OpenTopped.DecloakToFire=              ; Boolean; unset nutzt [General]
OpenTopped.FireWhileMoving=            ; Boolean; unset nutzt [General]
OpenTopped.FireWhileMoving.BasedOnDestination= ; Boolean; unset nutzt [General]

[PassengerType]
OpenTransport.RangeBonus=              ; Ganzzahl; unset nutzt [CombatDamage] OpenTransport.RangeBonus
OpenTransport.DamageMultiplier=        ; Gleitkomma; unset nutzt [CombatDamage] OpenTransport.DamageMultiplier
OpenTransport.FireWhileMoving=         ; Boolean; unset nutzt [General]

[CombatDamage]
OpenTransport.RangeBonus=0
OpenTransport.DamageMultiplier=1.0
```

- Zur Reichweite der Passagierwaffe addieren sich `OpenTopped.RangeBonus` des Transports und `OpenTransport.RangeBonus` des Passagiers. Jedes Feld fällt zuerst auf seinen globalen Wert zurück, dann werden beide Boni in Leptonen zur Reichweite addiert. `GetCurrentFirepowerMultiplier` und die tatsächlichen `FireAt`-Schadensstufen wenden die Schadensmultiplikatoren von Transport und Passagier getrennt mit ihren globalen Vorgaben an; `GetCurrentFirepowerMultiplier` multipliziert beide Faktoren nur, solange der Passagier noch einen lebenden `Transporter` hat, während die `FireAt`-Schadensstufe nur `InOpenToppedTransport` prüft und ihr f32-Produkt multipliziert. Diese Typschlüssel wirken nur bei aktivem Phobos, und `[General] Phobos=no` behält den globalen Originalmultiplikator.
- `OpenTopped.IgnoreRangefinding=yes` lässt Transport und KI mit der eigenen Waffenreichweite des Transports statt mit der des Passagiers suchen; der globale Schlüssel liefert die Vorgabe. Bei aktivem Phobos wählt `GetWeaponRange` (`0x7012C0`, Hook `0x7012C2`) die Waffe jedes Passagiers gegen das Ziel des Transports (`OpenTransportWeapon` oder `SelectWeapon`) und lässt nur `FireInTransport=yes`-Passagierwaffen die Transportreichweite verringern; ohne Phobos bleibt die bisherige Reichweite der aktuellen Waffe.
- Die maximale Reichweite einer Chronosphären-Warpwaffe nutzt bei aktivem Phobos `OpenTopped.WarpDistance` des Transports und fällt sonst auf `[CombatDamage] OpenToppedWarpDistance` zurück; ohne Phobos gilt immer der globale Wert.
- Solange der Transport offline/deaktiviert ist (`is_offline()`, z. B. Robot-Tank-Stromausfall `Deactivation`, nicht EMP oder `Paralyzed`), dürfen Passagiere standardmäßig weiter feuern; `OpenTopped.AllowFiringIfDeactivated=no` lässt solche Schüsse `Illegal` liefern. Ein von einer `IsLocomotor`-Waffe betroffener Transport folgt `OpenTopped.AllowFiringIfAttackedByLocomotor` (VERAs Näherung siehe Kompatibilitätshinweise).
- `OpenTopped.ShareTransportTarget=no` verhindert, dass der Transport ein nicht-leeres Angriffsziel an seine Passagiere weitergibt; Aufrufe, die das Ziel löschen (`NULL`), werden weiter durchgereicht.
- `OpenTopped.DecloakToFire=yes` überspringt in der Feuerprüfung eines Passagiers die Tarnblockade des Transports und enttarnt den Transport sofort still (entsprechend `Uncloak(true)` ohne `CloakSound`), sobald die `GetFireError`-Prüfung bei der Schusszulassung `Ok` liefert; das geschieht vor dem Verwerfen von Spinnweben-Zielen und einem Modul-Veto, sodass ein später abgebrochener Schuss den Transport dennoch enttarnt hinterlässt. `no` behält die Original-/Phobos-Tarnprüfung. Die `[General]`-Vorgabe ist der Konstruktorwert `false` (siehe Kompatibilitätshinweis unten). Alle neuen Schlüssel wirken nur bei aktivem Phobos-Schalter.
- `OpenTopped.FireWhileMoving`, `OpenTopped.FireWhileMoving.BasedOnDestination` und `OpenTransport.FireWhileMoving` haben die Vorgaben `yes`, `no` und `yes`. Ein Passagier darf nur dann während der Bewegung seines Transports feuern, wenn sowohl die `FireWhileMoving`-Werte von Transport und Passagier `yes` ergeben als auch die gewählte Waffe selbst `FireWhileMoving=yes` hat. Andernfalls liefert `CanFire` `Illegal`, solange der Transport sich tatsächlich bewegt (`BasedOnDestination=no`), ein `BalloonHover`-Transport sich bewegt (`BasedOnDestination=yes`) oder ein Nicht-`BalloonHover`-Transport ein Ziel hat (`BasedOnDestination=yes`). Erhält ein fahrender offener Unit ein neues Ziel, gibt jeder Passagier sein Lokomotor-/Temporalziel frei, das er während der Bewegung nicht beschießen kann; auch ein gewählter `IsLocomotor`- oder `Temporal`-Sprengkopf mit `FireWhileMoving=no` gibt dieses Ziel frei, selbst wenn Transport und Passagier Bewegungsfeuer erlauben.

## Geteilte Munition

Nur ein Transport mit `OpenTopped=yes`, `Ammo>0` und `Ammo.Shared=yes` teilt Munition mit Passagieren, und der Passagier muss ebenfalls `Ammo.Shared=yes` setzen.

```ini
[TransportType]
OpenTopped=yes
Ammo=5
Ammo.Shared=yes
Ammo.Shared.Group=-1              ; Ganzzahl, Standard -1; -1 gilt für jeden teilbaren Passagier

[PassengerType]
Ammo=5
Ammo.Shared=yes
Ammo.Shared.Group=1
```

Bei jedem Aufruf von `TechnoClass::StartReloading` des Transports (`0x6FB080`, Hook `0x6FB086`) wird die Fracht der Reihe nach durchlaufen: Solange der Transport Munition hat, der Passagier `Ammo.Shared=yes` setzt, die Gruppen passen (Transport `-1` oder gleiche Gruppen) und der Passagier unter seinem eigenen `Ammo=` liegt, wandert eine Patrone vom Transport zum Passagier. Ein fehlerhafter Passagier ohne Munitionskomponente wird übersprungen, ohne den Transport zu belasten. Jeder Passagier erhält höchstens eine Patrone pro Aufruf, volle Passagiere nehmen nichts. Der Transport muss Munition besitzen und seinen eigenen Nachlade-/Auffüllablauf auslösen, damit die Weitergabe läuft.

## Besitzer-Synchronisation der Passagiere

`Passengers.SyncOwner` lässt Frachtpassagiere beim Besitzerwechsel des Transports mitwechseln; `Passengers.SyncOwner.RevertOnExit` entscheidet, ob ein Passagier beim Aussteigen seinen Besitzer von vor dem Einsteigen wiederherstellt. Beide haben `[General]`-Vorgaben, der Typschlüssel hat Vorrang.

```ini
[General]
Passengers.SyncOwner=no
Passengers.SyncOwner.RevertOnExit=yes

[TransportType]
Passengers.SyncOwner=yes
Passengers.SyncOwner.RevertOnExit=yes
```

- Beim Einsteigen speichert der Passagier, wenn `SyncOwner` und `RevertOnExit` beide `yes` sind, seinen bisherigen Besitzer im gespeicherten Feld `original_passenger_owner`; bei `SyncOwner=yes` und `RevertOnExit=no` wird nichts gespeichert und der Passagier behält nach dem Aussteigen den synchronisierten Besitzer.
- Wechselt der Transport tatsächlich den Besitzer (Hook `0x701881` am Ende von `TechnoClass::ChangeOwner`), folgt jeder lebende Passagier über denselben Besitzerwechsel-Einstiegspunkt; auch jede Einheit in einer Folgekette führt bei diesem Aufruf ihre eigene Synchronisation aus.
- Im sterbenden Frachtabschnitt von `UnitClass::ReceiveDamage` (Hook `0x737F80`) stellt ein Transport, dessen `SyncOwner` und `RevertOnExit` beide `yes` ergeben, die ursprünglichen Besitzer seiner Passagiere wieder her, bevor offener Transport geleert und Flucht/Überleben ausgeführt werden.
- Verlässt ein Passagier einen Fußträger (Unit/Infantry/Aircraft) über einen Fracht-Ausstiegspfad, wird an `FootClass::LeaveTransport` (`0x4DE722`) zuerst seine Transport-Nachlade-Registrierung entfernt und danach bei `RevertOnExit=yes` und gespeichertem Besitzer der ursprüngliche Besitzer wiederhergestellt. Während dieser Wiederherstellung wird `RevertOnExitLatch` gehalten, damit `AutoDeath.OnOwnerChange` und `AttachEffect.DiscardOn.OwnerChange` sie erkennen. Der gespeicherte Ursprungsbesitzer bleibt nach dem Aussteigen erhalten, wie bei Phobos. Gebäude-Frachtpfade (Hospital, Absorber und andere Building-Träger) führen diesen `FootClass`-Hook nicht aus und behalten den aktuellen Besitzer und die Registrierung des Passagiers.

## Nachladen im Transport

`ReloadInTransport` lässt einen Infanterie- oder Fahrzeugpassagier mit Munition und diesem Schlüssel seine Munition im Transport mit eigenem `Reload`/`EmptyReload` auffüllen.

```ini
[General]
ReloadInTransport=no

[PassengerType]
Ammo>0
ReloadInTransport=yes
```

- Beim Einsteigen registriert sich ein Passagier, der weder Aircraft noch Building ist, Typ-`Ammo>0` hat und `ReloadInTransport=yes` ergibt, in der Szenario-Liste `TransportReloaders`. Ist er nicht mehr anwendbar (Aussteigen, Typumwandlung oder UnInit), entfernen Phobos' `std::remove`-Semantik seine Einträge.
- Jedes Haupt-Update nach `UpdateAutoDeathObjectsInLimbo` (Hook `0x55B4E1`) durchläuft die Registrierungen: Ist der Passagier lebendig, hat Health > 0 und befindet sich sein Transport noch im Logikvektor, läuft `Reload()` des Passagiers: Units nutzen `UnitClass::Reload` (`0x736CA0`, prüft `ILocomotion+10` und verankert bei `MobileFire=no` eine laufende Uhr neu), andere Fußklassen nutzen `TechnoClass::Reload` (`0x6FB010`). Die Liste wird für tote oder inaktive Einträge nicht beschnitten, wie bei Phobos; bei ausgeschaltetem Phobos läuft sie nicht.
- Auch der Schuss einer transportierten Infanterie (Hook `0x51DF82`) nimmt denselben Nachladeweg; das Nachladen folgt der eigenen Munitionsuhr des Passagiers und Ares' `ReloadAmount`. Sind zusätzlich Ares' Infanterie-Feuernachladen (`0x51DF8C`) aktiv und beide Bedingungen erfüllt, läuft in nativer Hook-Reihenfolge zuerst der Phobos-Aufruf `0x51DF82` und danach der Ares-Hook, jeweils mit einem eigenen `StartReloading` samt geteilter Munition.
- Passagiere mit geteilter Munition füllen nur dann auf, wenn der Transport selbst die Munitionswiederherstellung auslöst; für reines Nachladen im Transport dient dieser Schlüssel.

## Spielstände und Digest

- Neue gespeicherte Felder: `GameEntity.seldom.original_passenger_owner` und `Simulation.transport_reloaders`; ihr Writer-Layout ist `0x9EB881AB` (eingefrorener Spielstand `tools/save_compatibility/fixtures/9EB881AB.sav`), und das aktuelle zusammengeführte Layout ist `0xB73C7FE7` (`tools/save_compatibility/fixtures/B73C7FE7.sav`).
- `phobos-original-passenger-owner-v1` geht nur bei gespeichertem Besitzer in den Welthash ein; `phobos-transport-reloaders-v1` nur bei nicht-leerer Liste.
- Der neue Regelblock `phobos-transport-passengers-v1` ändert den Regel-Digest nur, wenn einer dieser globalen oder Typschlüssel vom Standard abweicht und Phobos im Spiel aktiv ist.

## Native Stellen

- `TechnoClass::AddPassenger`-Einstieg `0x71067B`: speichert beim Einsteigen den Ursprungsbesitzer und registriert `ReloadInTransport`.
- `FootClass::RemoveFirstPassenger` `0x4DE722`: entfernt beim Aussteigen die Registrierung, hält das Revert-Latch und stellt den Ursprungsbesitzer wieder her.
- Ende von `TechnoClass::ChangeOwner` `0x701881`: synchronisiert die Besitzer der Frachtpassagiere.
- Sterbender Frachtabschnitt in `UnitClass::ReceiveDamage` `0x737F80`: stellt Ursprungsbesitzer vor der Todesverarbeitung wieder her.
- Einstieg `TechnoClass::StartReloading` `0x6FB086`: Weitergabe geteilter Munition.
- `ScenarioExt::UpdateTransportReloaders` (`Ext/Scenario/Body.cpp:112-121`), aufgerufen von `LogicClass_Update_BeforeAll` unter `0x55B4E1` nach dem AutoDeath-Durchlauf.
- `0x51DF82` nach `InfantryClass::FireAt`: startet das Nachladen für einen transportierten Infanterieschuss.
- Ende von `TechnoClass::CanFire` `0x6FC5C7`: Prüfungen für Deaktivierung, Locomotor-Halten, deaktivierte Transportwaffen und Feuern.
- `TechnoClass::GetWeaponRange` `0x7012C0` (Phobos-Hook `0x7012C2`): Reichweitenauswahl der Passagierwaffe bei offenem Transport; `TechnoClass::IsCloseEnoughToTarget` `0x6F72D2`: Reichweitenbonus für offene Transporte; `TemporalClass` `0x71A82C`: Warpreichweite; `TechnoClass::SetOpenTransportCargoTarget` `0x710552`: Zielweitergabe.
- `TechnoClass::GetWeaponState` `0x6FCA26` und Schusszeit `0x6FCD1D`: Enttarnung eines offenen Transports zum Feuern.
- Hauptbesitzer: `src/sim/transport_reloaders.rs`, `src/sim/passenger.rs`, `src/sim/passenger/departure.rs`, `src/sim/world/sim_house_ownership.rs`, `src/sim/crew_survival.rs`, `src/sim/combat/fire_error.rs`, `src/sim/combat/world_fire.rs`, `src/sim/temporal.rs`.

## Kompatibilitätshinweise

- Globale Vorgabe von `OpenTopped.DecloakToFire`: Die Phobos-Dokumentation nennt `yes` als Standard, aber der `RulesExt`-Konstruktor (`Ext/Rules/Body.h:897`) initialisiert tatsächlich `false`; VERA folgt dem laufenden Konstruktorwert `false`, sodass nur ein ausdrückliches `yes` enttarnt.
- Enttarnungszeitpunkt: Die stille `0x6FCD1D`-Nebenwirkung läuft unmittelbar nach `GetFireError == Ok` bei der Schusszulassung (vor dem Verwerfen von Spinnweben-Zielen und einem Modul-Veto); reine Reichweiten-/Feuermöglichkeitsabfragen bleiben lesend und enttarnen nicht. Fragt eine Mod nur ab, ohne in die Schusszulassung zu gelangen, kann nativ bei der Abfrage enttarnen, VERA dagegen nicht.
- `UpdateTransportReloaders` beschneidet tote/inaktive Einträge nicht, wie Phobos' Vektor; nur Ausstieg, Typumwandlung und UnInit entfernen Einträge.
- Der `GetWeaponRange`-Hook `0x7012C2` ruft `SelectWeapon` für Passagiere über VERAs weltlosen Selektor auf (`NoTerrainObjects`, kein Gelände-/Allianzkontext, `binary_frame=0`); wählt eine Mod Passagierwaffen anhand von Zielgelände, Allianzen oder Frame-Zustand, kann der Index leicht abweichen. `OpenTransportWeapon`, `DrainWeapon` und `FireInTransport` sind abgedeckt.
- `OpenTopped.AllowFiringIfAttackedByLocomotor` („von Locomotor betroffen“) wird in VERA über das `lift()`-`swap_active()`-Latch des Transports angenähert und entspricht nicht dem nativen Pro-Warhead-Flag; ein Unterschied ist nur möglich, wenn eine Mod Magnetron/IsLocomotor zusammen mit dieser Option auf `no` nutzt.
- Die Phobos-Dokumentation sagt, `Passengers.SyncOwner` gelte nicht für `Abductor=yes`-Fahrzeuge, doch der Upstream-Hook `TechnoClass::AddPassenger` `0x71067B` hat keinen Abductor-Zweig; VERA nutzt den gemeinsamen Einsteige-Hook, daher synchronisieren auch Abductors die Passagierbesitzer. Sichtbar ist das nur, wenn eine Mod zugleich `Abductor=yes` und `Passengers.SyncOwner` setzt.
- Die Besitzer-Synchronisation der Passagiere läuft über VERAs einheitlichen Einstieg `change_owner_with_rules` (mit seinen Ereignissen/Hooks), was in der Nebenwirkungsreihenfolge leicht von nativem `SetOwningHouse(..., false)` abweichen kann; normale Besitzerwechsel- und Tod-Revert-Pfade sind durch Tests abgedeckt.