---
layout: default
title: "Optionale Eignung für Phobos-Luftangriffsziele"
lang: de
---

# Optionale Eignung für Phobos-Luftangriffsziele

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

> **Unterstützungsstatus: implementiert, optional.** „Optional“ bedeutet, dass die Funktion zur Laufzeit über den Phobos-Schalter abgeschaltet werden kann; es bedeutet nicht, dass sie nicht portiert wurde.

Dieses Merkmal ist in jedem Build enthalten. Ein Spiel verwendet es, wenn seine Regeln, sein Modus oder seine Karte `AllowAirstrike=` oder `AirstrikeTargets=` enthalten oder `[General] Phobos=yes` Phobos einschaltet; mit ausgeschaltetem Phobos gelten die ursprünglichen Zielregeln. Es wählt, welche Typen ein `Airstrike=` Sprengkopf unabhängig von `CanC4=` bezeichnen kann, und lässt das Flugzeug einem Ziel folgen, das sich nicht im Gebäude befindet, statt der Zelle, auf der es stand.

```ini
[SOMETECHNO]                  ; a TechnoType
AllowAirstrike=               ; boolean, unset behält die Original-Regel

[SOMEWARHEAD]                 ; a WarheadType
AirstrikeTargets=buildings    ; none|infantry|units|buildings|all
```

Beide Schlüssel sind Phobos-Eingaben: Das Lesen eines der beiden schaltet Phobos für dieses Spiel ein. `[General] Phobos=no` hält dieses Merkmal aus und bewahrt die ursprünglichen Regeln, obwohl die gelesenen Werte in den Regeln bleiben. Die Starteinstellung ist die äußere Antwort; ein Speicherstand oder eine Wiedergabe trägt die Entscheidung mit den Regeln.

`AirstrikeTargets` ist eine Kommaliste, die ohne Berücksichtigung der Groß-/Kleinschreibung gelesen und gekürzt wird. Ein unbekanntes Token belässt den gesamten Schlüssel auf dem Standardwert `buildings`. `aircraft` wird vom gemeinsamen Reader akzeptiert, wählt aber keine eigene Techno-Art; verwenden Sie `units`, um Flugzeuge einzuschließen. Nur `land` oder `water` ohne Inhaltsbit lassen jedes Techno zu und folgen damit Phobos' Fallback für solche Listen. `empty` ist Phobos' `NoContent`-Bit und lässt allein kein Techno zu. Eine Liste mit einem Inhaltsbit (`infantry`, `units`, `buildings`, `aircraft` oder `empty`) prüft nur diese Bits; `land,infantry` lässt daher nur Infanterie zu.

`AllowAirstrike` unset behält die Original-Regel an jedem Standort bei: Ein Gebäude folgt `CanC4`, jeder andere Typ ist ein gültiges Ziel. Der Cursor behält seine `InvisibleInGame`-Ablehnung für Gebäude bei. Ein 1x1-Gebäude mit `UndeploysInto=` ist Phobos' `IsStrange`-Gebäude und liest das `units`-Bit statt `buildings`.

Der Waffenwahlarm wendet eine weitere Original-Standardeinstellung an: Ein Gebäude, das sowohl Ressourcenziel als auch Ressourcensammler ist, wird abgelehnt, sofern `AllowAirstrike` nichts anderes angibt. Der Cursor wendet diese Klausel nicht an, wie in Phobos.

## Native Websites

- `TechnoClass::What_Weapon_Should_I_Use` Zweig I bei `0x006F3477` gibt die Sekundärseite nur für ein C4-fähiges Gebäude zurück, das nicht sowohl Ressourcenziel als auch Ressourcensammler ist. Phobos `TechnoClass_WhatWeaponShouldIUse_Airstrike` (`0x006F348F`) gibt die primäre zurück, es sei denn, der Zieltyp ist in `AirstrikeTargets` und der Zieltyp erlaubt den Angriff.
- `TechnoClass::What_Action` `0x0051EAE0` testet den `CanC4` des schwebenden Gebäudes. Phobos `TechnoClass_WhatAction_AllowAirstrike` liest `AllowAirstrike` für jede Art.
- `TechnoClass::CanFire` verweigert einen Schuss auf eine Art, die der Sprengkopf ausschließt, oder auf eine Art, die den Schlag verweigert (`src/Ext/Techno/Hooks.Firing.cpp`), unabhängig vom Waffenplatz.
- `AirstrikeClass::Fire @ 0x0041D97B` fährt mit dem Code fort, der das Ziel nur für ein Gebäude (`src/Ext/Techno/Hooks.Airstrike.cpp`) in seine Zelle umwandelt. Jedes andere Ziel bleibt das Objekt, sodass die Flugzeuge des Einsatzes eine sich bewegende Einheit verfolgen.
- `AirstrikeClass_Fire_SetAirstrike` markiert das Ziel außerdem mit `AirstrikeTargetingMe` und startet seinen 100000-Frame-Timer. Die Markierung ist ein Zeiger pro Techno: ein späteres `Fire` überschreibt ihn, `ResetTarget` löscht das alte Ziel vor dem Markieren des neuen, `Stop_ResetForTarget` stellt den letzten anderen Manager wieder her, der noch auf das Ziel zeigt, und `PointerGotInvalid` löscht ihn. Phobos' `TechnoClass_DrawShape_GetTintColor` gibt jedem markierten Techno das `TintColorAirstrike` seines Einsatzbesitzers; nur ein Gebäude betritt den Phasen-Schrittschalter `UpdateAirstrikeTint`.
- `TechnoClass::DrawAirstrikeFlare` zieht seine Grenze nur, wenn das Ziel des Managers ein Gebäude ist. Phobos `DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)` („Airstrike Flare Draw to Foot erlauben“) überspringt dieses Tor, sodass die Linie auch ein Fußziel erreicht.

## Wo VERA20K es besitzt

- `rules/airstrike_targets.rs` – das gesetzte Bit, seine Namensliste und die Gebäude-/Flugzeugzuordnungen.
- `rules/warhead_type.rs` – die `AirstrikeTargets=`-Lesung.
- `rules/object_type.rs` – der `AllowAirstrike=`-Read und seine beiden Auflösungshilfen (Cursor und Waffenauswahl).
- `sim/combat/combat_weapon.rs` – Zweig I der Waffenwahl.
- `sim/combat/fire_error.rs` – das `CanFire` Tor.
- `sim/world/airstrike_aircraft.rs` – das Objekt-gegen-Zellen-Ziel.
- `sim/airstrike.rs` – der serialisierte einzelne `AirstrikeTargetingMe`-Besitzer und seine Fire-, ResetTarget-, Stop- und PointerGotInvalid-Aktualisierungen, dazu das Gebäudetor der Bezeichnungslinie und die Bereinigung bei Zielablauf.
- `app/presentation/frame.rs` – liest die gespeicherte Markierung direkt; es leitet sie nicht aus Manager-Zielen ab.
- `app/presentation/lighting.rs` – das Luftangriff-Farbwort des Ziels.
- `app/input/context_order/infantry.rs` – die Cursor-Antwort.

Der Angriff selbst hat bereits eine Ziel-ID angesprochen; Lediglich das eigene Angriffsziel des Flugzeugs musste aufhören, eine Zelle zu sein, die Bestimmungslinie musste aufhören, ein Gebäude zu erfordern, und ein markiertes Nicht-Gebäudeziel musste weiterhin das Farbwort des Besitzers erhalten, ohne den nur für Gebäude geltenden Tint-Phasenschritt zu betreten. Die Markierung wird mit dem Techno gespeichert, sodass ein Ladevorgang denselben einzelnen Besitzer behält, auch wenn dieser die Markierung eines früheren Managers überschrieben hat.
