---
layout: default
title: "Phobos-Kippamplituden für Sprengköpfe"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Kippamplituden für Sprengköpfe

Jeder VERA20K-Build enthält diese Phobos-Funktion. Ein Kippamplituden-Schlüssel
an einem Sprengkopf oder `[General] Phobos=yes` schaltet den Phobos-Schalter des
Spiels ein. Bei ausgeschaltetem Schalter verwendet die Bereichskippung die
Originalberechnung aus dem Waffenschaden und die neuen Schlüssel werden
ignoriert.

```ini
[General]                          ; rulesmd.ini
Phobos=yes                         ; optionaler Schalter

[SOMEWARHEAD]                      ; a [Warheads] entry
Rocker=yes
Rocker.AmplitudeMultiplier=1.0     ; double, Standard 1.0
Rocker.AmplitudeOverride=          ; nullbare Ganzzahl; ohne Wert gilt der Waffenschaden
```

`Rocker.AmplitudeMultiplier` ist ein Phobos-`Valueable<double>`: fehlend ergibt
1.0, `%` funktioniert (`50%` = 0.5), und der Text wird zunächst auf binary32
verengt und dann auf das vom Hook genutzte double erweitert. Ungültige oder
leere Werte behalten den vorherigen Wert. `Rocker.AmplitudeOverride` ist ein
`Nullable<int>`: gesetzt ersetzt es den an die Bereichskippung übergebenen
Waffenschaden; `<default>`, `none` und `<none>` löschen es, während fehlende,
leere oder ungültige Werte den vorherigen Wert behalten (standardmäßig unset).
Sind beide gesetzt, wirken beide zusammen.

Mit eingeschaltetem Phobos ersetzt Phobos das Original-`fild` + `fmul 0.01`
durch:

```text
rocker = (Rocker.AmplitudeOverride oder damage) * (0.01 * Rocker.AmplitudeMultiplier)
```

Die Rechnung läuft in binary64 und wird vor dem Original-`fcom 4.0` nach x87
geladen. Die originale 4.0-Grenze gilt weiterhin nach Override und Multiplikator;
größere Werte werden auf 4.0 begrenzt, negative Amplituden bleiben negativ und
werden anschließend vom vorhandenen `> 0.2`-Gate abgelehnt. Bei ausgeschaltetem
Phobos bleibt der x87-chop53-Pfad unverändert.

## Native Stellen

- gamemd `MapClass_DamageArea_Rocker` (`0x00489B49..0x00489B81`): `fild dword
  ptr [esp+0x24]` und `fmul qword ptr [0x7E3808]` (0.01) sind die 10 Bytes, die
  der Hook ersetzt; `0x00489B53` ist `fcom qword ptr [0x7E3CC8]` (4.0), gefolgt
  vom Grenz-/Speicherzweig.
- Phobos `src/Ext/WarheadType/Hooks.cpp:412-424` (`DEFINE_HOOK(0x489B49,
  MapClass_DamageArea_Rocker, 0xA)`, Rückkehr `0x489B53`) besitzt Override,
  Multiplikator und `_asm fld rocker`.
- Phobos `src/Ext/WarheadType/Body.cpp:210-211` liest
  `Rocker.AmplitudeMultiplier` und `Rocker.AmplitudeOverride`;
  `src/Ext/WarheadType/Body.h:59-60,346-347` definiert Typen und Standardwerte.
- Phobos `src/Utilities/TemplateDef.h:1838-1841,1878-1892` und
  `src/Utilities/Parser.h` liefern die Regeln für `Valueable<double>` und
  `Nullable<int>`.

## Zuständigkeit in VERA20K

- `rules/warhead_type.rs`: beide Sprengkopfschlüssel, gelesen hinter dem
  Phobos-Schalter.
- `rules/ruleset/config_hash.rs`: der Phobos-eigene Digest-Block für
  nicht-standardmäßige Kippeinstellungen; Original- und Phobos-aus-Spiele
  behalten ihren alten Digest, alte Spielstände bleiben vor diesem Block
  kompatibel.
- `sim/combat/area_rocker.rs`: `force` wendet die Phobos-binary64-Formel an und
  behält Originalgrenze und Kraftschwelle; der Originalzweig bleibt unverändert.