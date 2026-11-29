---
layout: default
title: "Optionale Eignung für Phobos-Luftangriffsziele"
lang: de
---

# Optionale Eignung für Phobos-Luftangriffsziele <a id="optional-phobos-airstrike-target-eligibility"></a>

[English](../phobos-airstrike-targets.md) · [简体中文](../zh-CN/phobos-airstrike-targets.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Bauen Sie mit `--features phobos`, um zu wählen, welche Typen ein `Airstrike=` Sprengkopf unabhängig von `CanC4=` bezeichnen kann, und um das Flugzeug einem Ziel zu folgen, das sich nicht im Gebäude befindet, anstatt der Zelle, auf der es stand.

```ini
[SOMETECHNO]                  ; a TechnoType
AllowAirstrike=               ; boolean, unset keeps the vanilla rule

[SOMEWARHEAD]                 ; a WarheadType
AirstrikeTargets=buildings    ; none|infantry|units|buildings|aircraft|all
```

`AirstrikeTargets` ist eine Kommaliste, die ohne Berücksichtigung der Groß-/Kleinschreibung gelesen und gekürzt wird. Ein Token, der kein Ziel nennt, belässt den gesamten Schlüssel auf dem Standardwert `buildings`. `aircraft` liest das `units`-Bit: Der Eignungstest von Phobos berücksichtigt Flugzeuge nicht separat.

`AllowAirstrike` unset behält die Vanilla-Regel an jedem Standort bei: Ein Gebäude folgt `CanC4`, jeder andere Typ ist ein gültiges Ziel. Der Cursor behält seine `InvisibleInGame`-Ablehnung für Gebäude bei.

Der Waffenwahlarm wendet eine weitere Vanilla-Standardeinstellung an: Ein Gebäude, das sowohl Ressourcenziel als auch Ressourcensammler ist, wird abgelehnt, sofern `AllowAirstrike` nichts anderes angibt. Der Cursor wendet diese Klausel nicht an, wie in Phobos.

## Native Websites <a id="native-sites"></a>

- `TechnoClass::What_Weapon_Should_I_Use` Arm I bei `0x006F3477` gibt die Sekundärseite nur für ein C4-fähiges Gebäude zurück, das nicht sowohl Ressourcenziel als auch Ressourcensammler ist. Phobos `TechnoClass_WhatWeaponShouldIUse_Airstrike` (`0x006F348F`) gibt die primäre zurück, es sei denn, der Zieltyp ist in `AirstrikeTargets` und der Zieltyp erlaubt den Angriff.
- `TechnoClass::What_Action` `0x0051EAE0` testet den `CanC4` des schwebenden Gebäudes. Phobos `TechnoClass_WhatAction_AllowAirstrike` liest `AllowAirstrike` für jede Art.
- `TechnoClass::CanFire` verweigert einen Schuss auf eine Art, die der Sprengkopf ausschließt, oder auf eine Art, die den Schlag verweigert (`src/Ext/Techno/Hooks.Firing.cpp`), unabhängig vom Waffenplatz.
- `AirstrikeClass::Fire @ 0x0041D97B` fährt mit dem Code fort, der das Ziel nur für ein Gebäude (`src/Ext/Techno/Hooks.Airstrike.cpp`) in seine Zelle umwandelt. Jedes andere Ziel bleibt das Objekt, sodass die Flugzeuge des Einsatzes eine sich bewegende Einheit verfolgen.
- `TechnoClass::DrawAirstrikeFlare` zieht seine Grenze nur, wenn das Ziel des Managers ein Gebäude ist. Phobos `DEFINE_JUMP(LJMP, 0x6D481D, 0x6D482D)` („Airstrike Flare Draw to Foot erlauben“) überspringt dieses Tor, sodass die Linie auch ein Fußziel erreicht.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/airstrike_targets.rs` – das gesetzte Bit, seine Namensliste und die Regel zum Lesen von Einheiten des Flugzeugs.
- `rules/warhead_type.rs` – die `AirstrikeTargets=`-Lesung.
- `rules/object_type.rs` – der `AllowAirstrike=`-Read und seine beiden Auflösungshilfen (Cursor und Waffenauswahl).
- `sim/combat/combat_weapon.rs` – Arm I der Waffenwahl.
- `sim/combat/fire_error.rs` – das `CanFire` Tor.
- `sim/world/airstrike_aircraft.rs` – das Objekt-gegen-Zellen-Ziel.
- `sim/airstrike.rs` – das Gebäudetor der Bezeichnungslinie.
- `app/input/context_order.rs` – die Cursor-Antwort.

Der Angriff selbst hat bereits eine Ziel-ID angesprochen; Lediglich das eigene Angriffsziel des Flugzeugs musste aufhören, eine Zelle zu sein, und die Bestimmungslinie musste aufhören, ein Gebäude zu erfordern.
