---
layout: default
title: "Optionale Phobos-Schreddererweiterungen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Schreddererweiterungen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese BuildingType-Schlüssel erweitern einen `Grinding=yes`-Schredder: Sie
lockern oder verschärfen die Aufnahme, ersetzen den Ton und lassen den Schredder
mit gesammelten Rückerstattungen auf sich selbst feuern. Sie stehen in
`rules.ini`:

```ini
[GRINDER]                            ; rules.ini, BuildingType
Grinding.AllowAllies=false           ; boolescher Wert
Grinding.AllowOwner=true             ; boolescher Wert
Grinding.AllowTypes=CIV,E1           ; Typliste
Grinding.DisallowTypes=TANK          ; Typliste
Grinding.PlayDieSound=true           ; boolescher Wert
Grinding.Sound=GrinderSound          ; Klangname
Grinding.Weapon=GrinderWeapon        ; Waffenname
Grinding.Weapon.RequiredCredits=0    ; Ganzzahl
```

## Aufnahme

`Grinding.AllowOwner` entscheidet, ob eine Einheit desselben Hauses hinein
darf, Standard true. `Grinding.AllowAllies` entscheidet über verbündete
Einheiten, Standard false; in `CanGrindTechno` selbst unterliegen feindliche
Einheiten keinem der beiden Besitzschalter, während der Klick einer Einheit
weiterhin die ursprüngliche Feindschaftsprüfung behält. `Grinding.AllowTypes` lässt nur die aufgeführten Typen zu,
sobald die Liste nicht leer ist; `Grinding.DisallowTypes` weist die
aufgeführten Typen zurück. Beide Listen vergleichen den Typnamen ohne Rücksicht
auf Groß-/Kleinschreibung und gelten für Infanterie und Fahrzeuge.

Die Reihenfolge folgt Phobos `BuildingExt::CanGrindTechno`
(`Ext/Building/Body.cpp:228..262`): Das Ziel muss Infantry oder Unit sein, das
Gebäude muss `Grinding=yes` tragen, `InfantryAbsorb`/`UnitAbsorb` müssen seine
Kategorie zulassen, dann entscheiden Besitz, der Verbündeten-Schalter und beide
Typlisten. Automatische Schreddersuche, der Klick einer Einheit und die
Zielaktion eines Ingenieurs nutzen dieselbe Entscheidung; ein abgelehntes Ziel
bleibt nicht mehr als Zielort der Einheit stehen.

## Ton

`Grinding.PlayDieSound=false` überspringt beide Todestöne des Opfers, `VoiceDie`
und `DieSound`, nicht nur einen davon. `Grinding.Sound` spielt den benannten
Klang an den Koordinaten des Opfers und ersetzt den ursprünglichen
`[AudioVisual] EnterGrinderSound`; ohne den Schlüssel, oder wenn der Name der
Klangliste unbekannt ist, läuft der zuvor gebundene oder der Originalton
weiter.

## Waffe

`Grinding.Weapon` benennt eine Waffe, die der Schredder auf seine eigene
Position abfeuert, sobald die gesammelten Rückerstattungen die Schwelle
erreichen, wie Phobos `DoGrindingExtras` (`Ext/Building/Body.cpp:264..290`).
`Grinding.Weapon.RequiredCredits` ist die nötige Rückerstattungssumme,
Standard 0. Rückerstattungen sammeln sich über mehrere Opfer und werden beim
Abfeuern zurückgesetzt. Der Abstand ist die `ROF` der Waffe, gezählt ab
Frame 0; der erste Schuss braucht sowohl den ROF-Abstand als auch die
Gutschwelle. Eine Waffe ohne `Warhead` verursacht keinen Schaden.

Das Verhalten sitzt an den Phobos-Hooks: `0x5198B3` und `0x73A1C3` für die
Extras nach dem Schreddern sowie `0x519790` und `0x739FBC` für den
Tonersatz. Der ursprüngliche `EnterGrinderSound` entfällt, nachdem ein
benutzerdefinierter Klang gespielt wurde.

## In Build #36 entfernte Rückerstattungsanzeige

Phobos Build #36 entfernte `Grinding.DisplayRefund`,
`Grinding.DisplayRefund.Houses` und `Grinding.DisplayRefund.Offset`. VERA20K
liest diese drei Schlüssel nicht und zeichnet keinen schwebenden
Rückerstattungstext; die acht Schlüssel oben sind die vollständige aktuelle
`Grinding.*`-Oberfläche.

## Wo VERA20K es besitzt

- `rules/object_type.rs`, `rules/object_type/reader.rs` — die acht
  Pro-Typ-Felder und ihre `phobos_read`-Leser.
- `rules/phobos_switch.rs` — die Schlüssel treten in die Phobos-Schlüsselliste
  ein, sodass ein gesetzter Schlüssel Phobos einschaltet.
- `rules/ruleset/config_hash.rs` — Nicht-Standardwerte gehen in den
  `phobos-grinding-extras-v1`-Digest ein.
- `sim/building_entry.rs` — `can_grind_techno`, Rückerstattungssammlung,
  `grinding_extras` und die selbst abgefeuerte Waffe.
- `sim/world/world_orders.rs`, `sim/mission/eaten.rs` — Klickaufnahme und
  Zielort-Bereinigung nach einer Ablehnung.

## Kompatibilitätshinweise

- Der Schusszustand eines Gebäudes (letzter Schussframe und gesammelte
  Rückerstattungen) wird mit dem Gebäude gespeichert; ein älterer Speicherstand
  ohne ihn beginnt beide bei 0.
- Die Rückerstattung für die Waffe ist der tatsächliche Zuwachs des
  Schredder-Besitzerguthabens, einschließlich Ares-Hijacker-Rückerstattungen.
  Reicht sie nicht für `RequiredCredits`, wartet die Waffe und der gesammelte
  Wert bleibt erhalten.
