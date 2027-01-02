---
layout: default
title: "Parasit-Wasserausstieg"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Parasit-Wasserausstieg

Diese Phobos-Funktion steckt in jedem Build und schaltet sich mit dem
Phobos-Schalter ein. Sie entscheidet, ob ein Parasit dort herauskommen darf,
wo sein Opfer über Wasser gestorben ist.

```ini
[General]
Parasite.AllowWaterExit=          ; boolescher Wert, nicht gesetzt = Naval=-Regel

[SOMETECHNO]                      ; TechnoType
Parasite.AllowWaterExit=          ; boolescher Wert, standardmäßig aus [General]
```

Der ursprüngliche Austritt auf dem Feld des Opfers lehnt Wasser-, Strand- und
Felsgelände ab, es sei denn, das Feld trägt eine Brückenmarkierung
(`+0x140 & 0x100`) oder ein Brücken-Overlay (`0x4A..0x63` oder
`0xCD..0xE6`). Ein Besitzer mit `Naval=yes` überspringt diese Prüfung; ein
Unit-Besitzer mit `Naval=no` wird schon vorher abgelehnt, wenn das Feld ein
Terrain-Objekt enthält (`0x47C550`, `AbstractType::Terrain`). Eine Antwort, die
so weit kommt, braucht weiterhin ein Feld ohne Gebäude
(`CellClass::GetBuilding 0x47C520`).

Die Schlüssel ersetzen nur die Antwort des `Naval=`-Werts: der Wert des Typs
gewinnt, dann `[General]`, dann `Naval=` des Typs. `yes` überspringt die
Terrain-Objekt-Prüfung und die Gelände- und Brückenprüfungen, behält aber die
Gebäudeprüfung; `no` lehnt den Austritt auf beiden Wegen ab.
`[General] Phobos=no` und die Phobos-Einstellung des Spielers lassen die
ursprüngliche Regel stehen, und ein Spiel ohne die Schlüssel spielt sie.

## Native Stellen

Phobos' `ParasiteClass_CanExistOnVictimCell_AllowWaterExit` bei `0x0062AB69`
(`src/Ext/Techno/Hooks.cpp`, Hakenlänge 6) liest den TechnoType des Besitzers
in `EAX` und wählt:

- den nullbaren Wert des Typs, sonst den aus `[General]`;
- `yes` springt zu `SkipChecks` `0x0062AC0F`;
- `no` springt zu `ForceFail` `0x0062AB4B` (`xor al, al; ret`);
- nicht gesetzt: `Naval=no` läuft ab `0x0062AB77` weiter, `Naval=yes` springt
  zu `0x0062AC0F` (`mov cl, byte ptr [eax+0xCCE]` bei `0x0062AB69`).

`SkipChecks` überspringt zwei Blöcke: `0x0062AB77..0x0062ABA4`, die
`0x47C550`-Terrain-Objekt-Prüfung des Nicht-Naval-Unit-Besitzers, und
`0x0062ABA5..0x0062AC04`, die Prüfung auf Wasser-/Strand-/Felsgelände samt
Brückenmarkierung und Brücken-Overlays. `0x0062AC0F` führt danach
`CellClass::GetBuilding 0x47C520` aus und lässt das Feld nur ohne Gebäude zu,
für jede Antwort.

Beide Austrittswege rufen diese Funktion auf: `ParasiteClass::ExitUnit` bei
`0x0062A6E4` (eine Ablehnung erreicht das Fehlerende bei `0x0062A851`) und
`ParasiteClass::GetReleaseCoords` bei `0x0062AC53`, erreicht von
`PointerExpired 0x0062A2F3`, wenn das Opfer stirbt.

Der Typwert ist `TechnoTypeExt::Parasite_AllowWaterExit`, der globale Wert ist
`RulesExt::Parasite_AllowWaterExit` (`Nullable<bool>`, gelesen in
`src/Ext/TechnoType/Body.cpp` und `src/Ext/Rules/Body.cpp`).

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs` — der nullbare `[General]`-Wert.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — der nullbare Wert
  pro Typ.
- `rules/object_type/queries.rs` — die Reihenfolge: Typwert, sonst der globale
  Wert; `None`, solange Phobos aus ist.
- `sim/combat/parasite.rs`, `parasite_can_place_at_victim` — die drei
  Antworten des Hakens. `yes` überspringt die Terrain-Objekt- und die
  Gelände-/Brückenprüfungen; die abschließende
  `first_building_on_layer`-Prüfung bleibt für jede Antwort.
- `sim/combat/parasite.rs`, `parasite_release_coords` — die `no`-Ablehnung auf
  dem benachbarten Ausweichweg (siehe Rest unten).
- `rules/ruleset/config_hash.rs` — globale und typspezifische Werte gehen in
  den Hash der Simulationskonfiguration ein, wenn ein Spiel sie setzt; ein
  Spiel ohne sie behält seinen alten Hash.

## Kompatibilitätshinweise

- Phobos' Haken sitzt nur in `CanExistOnVictimCell`. Der benachbarte
  Ausweichweg in `GetReleaseCoords` liest `Naval=` bei `0x0062AD5A` erneut,
  vor diesem Haken, sodass unter Phobos ein `Naval=yes`-Besitzer mit `no`
  trotzdem neben dem Opfer herauskommen kann. VERA wendet die dokumentierte
  `no`-Antwort auch auf den Ausweichweg an, sodass `no` den Austritt auf beiden
  Wegen ablehnt.
- `yes` überspringt die Gebäudeprüfung nicht: ein Gebäude im Opferfeld lehnt
  den Austritt auf dem Opferfeld weiterhin ab, und der Ausweichweg folgt
  danach seinen eigenen `Naval=`- und Geländeregeln.
- Die Terrain-Objekt-Prüfung (`0x47C550`) unterscheidet sich von der
  Gebäudeprüfung (`0x47C520`); nur die erstere gehört zum übersprungenen
  Block.
