---
layout: default
title: "Benutzerdefinierte Verkaufsaufbau-Länge"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Benutzerdefinierte Verkaufsaufbau-Länge

Ein Gebäude mit `UndeploysInto=` spielt normalerweise nur die letzten 23 Frames
seiner Aufbausequenz rückwärts, wenn es verkauft statt eingepackt wird.
`SellBuildupLength` ändert die Aufbaustufe, bei der der Verkauf bereit wird.

```ini
[SOMEBUILDING]                 ; BuildingType, rulesmd.ini
SellBuildupLength=23           ; Ganzzahl, Standard 23
```

Der Schlüssel gilt für einen gewöhnlichen Verkauf: Das Gebäude ist in der
Selling-Mission, sein Typ hat `UndeploysInto=` und es gibt kein ArchiveTarget.
Das Einpacken über den Undeploy-/Redeploy-Weg oder ein Verkauf mit ArchiveTarget
behält die normale Packsequenz und ignoriert den Schlüssel. Der Wert ist der
exakte Animationsframe, an dem der Verkauf bereit wird, keine Untergrenze. Der
Originalwert ist 23; fehlend, ungültig oder Phobos aus behält ihn.

`SellBuildupLength` ist ein Rules-Schlüssel, kein ART-Schlüssel. Sein Vorhandensein
wählt Phobos, solange der Spielschalter auf Auto steht; `[General] Phobos=no`
lässt ihn aus und spielt die originalen 23 Frames. Der Schlüssel ändert den
Zeitpunkt der Verkaufsbereitschaft, nicht Start, Anzahl oder Rate der
Aufbausteuerung.

## Native Stellen

- `BuildingClass::UpdateAnimation @ 0x004509D0`, Verkaufsblock ohne ArchiveTarget
  `0x00451186..0x004511DF`, liest den Animationswert bei `0x004511D6`:
  `cmp dword ptr [esi+0xF8], 0x17`. `0x004511DD` springt bei einem Wert ungleich
  23 zu Skip `0x004511E6`; Continue `0x004511DF` schreibt das Bereitschaftsbyte
  bei `+0x6DD` und schließt danach die Stufe ab.
- Phobos' `BuildingClass_AnimationAI_SellBuildup` bei `0x4511D6`
  (`src/Ext/Building/Hooks.cpp:381-388`) ersetzt diesen sieben Byte langen
  Vergleich samt Sprung. Er liefert Continue `0x4511DF`, wenn
  `BuildingTypeExt::SellBuildupLength == Animation.Value`, sonst Skip
  `0x4511E6`.
- `BuildingTypeExt::SellBuildupLength` ist ein `Valueable<int>` mit
  Konstruktorstandard 23 (`src/Ext/BuildingType/Body.h:65,197`) und wird in
  `Body.cpp:220` über `exINI` (den Rules-Abschnitt) gelesen; der Schlüssel gehört
  daher in `rulesmd.ini`.
- VERA liest ihn über `rules/object_type/reader.rs` in
  `ObjectType::phobos_sell_buildup_length` (`src/rules/object_type.rs`);
  `ObjectType::sell_buildup_length` liefert 23, solange Phobos aus ist.
  `archive_less_sale_length` (`src/sim/production/production_sell.rs`) wendet
  ihn nur auf den Selling-Pfad ohne ArchiveTarget an, und `BuildingBody::update`
  (`src/sim/building_construction.rs`) vergleicht den Stufenwert exakt.
- `rules/ruleset/config_hash.rs` nimmt eine vom Standard abweichende Länge in
  den Mehrspieler-Regeltext auf, während Phobos läuft; ein ausdrückliches 23
  behält den alten Digest.

## Abweichungen

- Nur der Verkauf ohne ArchiveTarget wird geändert. Ein Verkauf mit ArchiveTarget
  oder ein ausdrücklicher Undeploy-Befehl nutzt weiterhin das normale
  Sequenzende.
- Der Wert wird wie im nativen Hook exakt verglichen. Eine Länge, die die
  Aufbausequenz nie erreicht, schließt den Verkauf nicht früher ab.
- Der Schlüssel ändert weder Frame-Zuordnung noch Rate oder Rückwärtswiedergabe
  des Aufbau-SHP; er verschiebt den Frame, an dem der Verkauf in die nächste
  Stufe geht.
