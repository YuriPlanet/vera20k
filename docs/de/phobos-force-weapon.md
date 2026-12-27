---
layout: default
title: "Optionales zielbedingtes Phobos-ForceWeapon"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales zielbedingtes Phobos-ForceWeapon

Diese Phobos-Funktion überschreibt die gewöhnliche Waffenwahl, wenn das Ziel eine
Zustands-, Klassen- oder Reichweitenbedingung erfüllt. Alle Schlüssel sind
optional. Ein Typ ohne `ForceWeapon.*`- oder `ForceAAWeapon.*`-Schlüssel behält
die normale Auswahl, und die Funktion ist insgesamt nur bei eingeschaltetem
Phobos aktiv.

```ini
[TechnoType]
ForceWeapon.Naval.Decloaked=1        ; ungetarntes Cloakable+Naval-Ziel
ForceWeapon.Cloaked=2                ; getarntes Ziel
ForceWeapon.Disguised=3              ; verkleidetes Ziel
ForceWeapon.UnderEMP=0               ; EMP-Ziel
ForceWeapon.InRange=3,2,-1           ; Bodenliste, erster passender Eintrag gewinnt
ForceWeapon.InRange.Overrides=0,0,2  ; Reichweite je Eintrag in Zellen; <=0 nutzt Waffen-Range
ForceWeapon.InRange.ApplyRangeModifiers=yes ; nullbarer Bool, fällt auf [General] zurück
ForceWeapon.InRange.TechnoOnly=no    ; nullbarer Bool, Standard true (nur Techno-Ziele)
ForceAAWeapon.InRange=1              ; Luftliste für hoch fliegende Ziele
ForceAAWeapon.InRange.Overrides=0
ForceAAWeapon.InRange.ApplyRangeModifiers=yes
ForceWeapon.Buildings=1              ; Gebäudeziel; Defenses hat bei Combat Vorrang, wenn gesetzt
ForceWeapon.Defenses=2               ; Gebäude mit BuildCat=Combat (wenn >=0)
ForceWeapon.Infantry=3
ForceWeapon.Naval.Units=1            ; Unit mit Naval=yes, vor Units
ForceWeapon.Units=2
ForceWeapon.Aircraft=3
ForceAAWeapon.Infantry=0             ; fliegende Infanterie, vor Infantry
ForceAAWeapon.Units=1                ; fliegende Unit, vor Units
ForceAAWeapon.Aircraft=2             ; fliegendes Flugzeug, vor Aircraft
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `ForceWeapon.Naval.Decloaked` | `-1` | Waffenslot für `Cloakable=yes Naval=yes` im Tarnzustand 0 |
| `ForceWeapon.Cloaked` | `-1` | Waffenslot für Tarnzustand 2 (Cloaked) |
| `ForceWeapon.Disguised` | `-1` | Waffenslot für ein verkleidetes Ziel |
| `ForceWeapon.UnderEMP` | `-1` | Waffenslot für ein Ziel unter EMP |
| `ForceWeapon.InRange` | leer | Bodenliste von Waffenslots; `-1` ist ein Sperreintrag |
| `ForceWeapon.InRange.Overrides` | leer | Reichweite je Eintrag in Zellen; nur Werte `>0` überschreiben |
| `ForceWeapon.InRange.ApplyRangeModifiers` | nicht gesetzt | nullbarer Bool; Rückfall auf global `false` |
| `ForceWeapon.InRange.TechnoOnly` | nicht gesetzt (true) | schließt Nicht-Techno-Ziele aus den Reichweitenlisten aus; Rückfall auf `[General]`, Standard `true` |
| `ForceAAWeapon.InRange` | leer | Luftliste, wenn nicht leer und das Ziel hoch fliegt |
| `ForceAAWeapon.InRange.Overrides` | leer | Reichweiten-Overrides der Luftliste in Zellen |
| `ForceAAWeapon.InRange.ApplyRangeModifiers` | nicht gesetzt | nullbarer Bool; Rückfall auf global `false` |
| `ForceWeapon.Buildings` | `-1` | Gebäudeziel; gilt bei nicht gesetztem `Defenses` (`-1`) auch für `BuildCat=Combat` |
| `ForceWeapon.Defenses` | `-1` | Gebäudeziel mit `BuildCat=Combat`, wenn `>=0`, vor Buildings |
| `ForceWeapon.Infantry` | `-1` | Infanterieziel |
| `ForceWeapon.Naval.Units` | `-1` | Unit mit `Naval=yes`, vor Units |
| `ForceWeapon.Units` | `-1` | Unit-Ziel |
| `ForceWeapon.Aircraft` | `-1` | Flugzeugziel |
| `ForceAAWeapon.Infantry` | `-1` | hoch fliegende Infanterie, vor Infantry |
| `ForceAAWeapon.Units` | `-1` | hoch fliegende Unit, vor Units |
| `ForceAAWeapon.Aircraft` | `-1` | hoch fliegendes Flugzeug, vor Aircraft |

Die `[General]`-Rückfallwerte sind `ForceWeapon.InRange.TechnoOnly=true`,
`ForceWeapon.InRange.ApplyRangeModifiers=false` und
`ForceAAWeapon.InRange.ApplyRangeModifiers=false`.

Die Auswahl prüft zuerst den Zielzustand in dieser Reihenfolge: ungetarntes
`Cloakable`-Marineziel, Cloaked-Ziel, Disguised-Ziel, UnderEMP-Ziel. Ein
passender Zustandsschlüssel gewinnt sofort. Andernfalls — wenn mindestens eine
Reichweitenliste nicht leer ist und das Ziel ein Techno ist (oder
`TechnoOnly=no` gilt) — laufen die Reichweitenlisten: Die Luftliste wird gewählt,
wenn `ForceAAWeapon.InRange` nicht leer ist und das Ziel hoch fliegt; sonst gilt
die Bodenliste, auch für Luftziele bei leerer Luftliste. Einträge werden von oben
nach unten geprüft. `Overrides` ersetzt die Waffen-`Range` nur bei positivem
Wert; sonst gilt die eigene Reichweite der Waffe, bei aktivem
`ApplyRangeModifiers` über den gewöhnlichen AE-/Transport-Reichweitenbesitzer
modifiziert. Ein positiver Slot in Reichweite wird zurückgegeben. Ein negativer
Slot in Reichweite beendet die Suche und kehrt zur normalen Auswahl zurück; ein
negativer Eintrag dient so als Sperre für „Standardwaffe bereits in Reichweite,
nicht erzwingen“. Zuletzt, wenn weder Zustand noch Reichweite greifen, gilt der Klassenschlüssel:
Defenses nur, wenn konfiguriert (`>=0`), und dann vor Buildings (ein Combat-Gebäude
fällt bei `Defenses=-1` auf Buildings zurück), AA.Infantry vor Infantry, AA.Units
vor Naval.Units vor Units und AA.Aircraft vor Aircraft. Ein Ergebnis `-1` lässt die
gewöhnliche Auswahl (MultiWeapon, Gatling oder Leiter für Primär-/Sekundärwaffe)
weiterlaufen.

## Wo VERA20K es besitzt

- `rules/phobos_force_weapon.rs`: `ForceWeaponSettings`, Lesereihenfolge nach
  Phobos (`Body.cpp:921-958`) und `hash_rules`.
- `rules/object_type.rs` und `rules/object_type/reader.rs`: das Typpfeld
  `force_weapon`, gelesen unter `phobos_read`.
- `rules/phobos_globals.rs`: die drei nullbaren `[General]`-Standards aus
  `RulesExt::LoadFromINIFile` (`Body.cpp:233-235`).
- `rules/ruleset/config_hash.rs`: `phobos-force-weapon-v1` erfasst Typen und
  globale Abweichungen nur, wenn ein Typ die Funktion aktiviert oder eine
  globale Einstellung vom Standard abweicht.
- `sim/combat/combat_weapon.rs`: `ForceWeaponQuery`, `force_weapon_query` und
  `select_force_weapon` als Entsprechung von `SelectForceWeapon`
  (`Body.cpp:66-156`) und `ApplyForceWeaponInRange` (`WeaponHelpers.cpp:302-360`).
  Die Entfernung innerhalb der Reichweite nutzt die planaren Koordinaten von
  `ObjectClass::Distance_To @ 0x005F6440` und den Fundamentabzug von
  Gebäudezielen über `planar_target_coords` / `distance_foundation`, gemeinsam
  mit `sim/combat/attack_target.rs`. Der Haken `0x6F3428` liegt nach den nativen
  C..G-/Ares-NoAmmo-Zweigen und vor der MultiWeapon-/Gatling-Auswahl.
- `sim/combat/combat_targeting.rs`, `greatest_threat.rs` und weitere Aufrufer
  mit realem Ziel übergeben die Angreifer-/Zielentfernungsabfrage; Aufrufer ohne
  Ziel übergeben `None`.
- `sim/terrain_object.rs`: `TerrainObjectIds::terrain_object_world_coord`
  liefert die Koordinaten von Geländeobjekten für die Reichweitenprüfung.

## Restpunkte

- Das aktuelle `ApplyForceWeaponInRange` in Phobos develop liest die eigene
  `Range` der Waffe nur innerhalb von `if (range > 0 || applyRangeModifiers)`,
  wodurch ein Eintrag ohne Override bei `ApplyRangeModifiers=false` wirkungslos
  ist. VERA folgt der dokumentierten Schlüsselsemantik (und diesem Vertrag):
  Override `>0` gewinnt, sonst gilt die eigene Waffenreichweite, und
  Reichweitenmodifikatoren werden nur bei aktivem `ApplyRangeModifiers`
  angewendet.
- `UnderEMP` verwendet den Standard-`UnitDeathCounter` von VERA; eine Unit im
  Todescountdown ohne positives EMP-Rest wird von diesem Schlüssel daher nicht
  als UnderEMP behandelt.
- Synthetische `TargetFacts::Terrain`-Aufrufer (`movement/path_batch.rs` und
  `world/object_entry.rs`) haben keine Ziel-Entitäts-ID und keine Entfernung und
  übergeben `None`; Zustands-, Klassen- und Reichweitenzwang sind dort inaktiv,
  einschließlich `TechnoOnly=no`.
- Ein nicht vorhandener Waffenslot wird übersprungen, statt wie bei Phobos den
  fehlenden `WeaponType` zu dereferenzieren; fehlerhafte Moddaten führen nicht
  zum Absturz, und die Auswahl läuft weiter (ohne eine andere passende
  Überschreibung fällt sie auf die normale Auswahl zurück).