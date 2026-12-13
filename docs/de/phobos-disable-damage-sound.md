---
layout: default
title: "Den Schadensound eines Gebäudes stummschalten"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Den Schadensound eines Gebäudes stummschalten

Phobos erlaubt einem `BuildingType`, den Sound zu unterdrücken, der beim Treffer
normalerweise abgespielt wird. Alle anderen Sounds des Gebäudes bleiben
unberührt, darunter `DieSound`, `VoiceDie`, `CrashingSound` und
Waffeneinschläge.

```ini
[BuildingType]                  ; rulesmd.ini oder Typdaten der Karte
DisableDamageSound=yes          ; boolescher Wert, Standard false
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[BuildingType] DisableDamageSound` | `false` | Überspringt den eigenen `DamageSound` des Gebäudes und den globalen Treffersound |

Der Schlüssel wird nur aus `[BuildingType]` gelesen. Ein gleichnamiger Schlüssel
an einem Infantry-, Vehicle- oder Aircraft-Typ wird ignoriert und aktiviert
Phobos nicht. Ist der Schlüssel vorhanden, aktiviert er Phobos für die Szene wie
andere Phobos-Schlüssel; `[General] Phobos=no` behält den ursprünglichen Sound.

## Welche Anfragen übersprungen werden

`BuildingClass::ReceiveDamage` erreicht die globale `BuildingDamageSound`-Anfrage
bei `0x004426DB`. Der Phobos-Hook
`BuildingClass_ReceiveDamage_DisableDamageSound` kehrt dort nach `0x0044270B`
zurück und überspringt diese Anfrage. Der Ergebnis-1-Zweig von
`TechnoClass::ReceiveDamage` spielt den eigenen `DamageSound` des Typs normalerweise
zweimal ab, bei `0x0070272E` und `0x00702777`; derselbe Hook kehrt nach
`0x00702765` beziehungsweise `0x007027AE` zurück. Alle drei Hooks prüfen
`specific_cast<BuildingClass*>(pThis)` und
`BuildingTypeExt::Fetch(pBuilding->Type)->DisableDamageSound`
(`Ext/BuildingType/Hooks.cpp:389-411`). Eine Einheit, die nur den Sound eines
Gebäudes wiederverwendet, wird dadurch also nicht stummgeschaltet.

`DisableDamageSound=yes` unterdrückt beide Quellen auch dann, wenn der Typ
zusätzlich `DamageSound=` definiert. Ohne den Schlüssel fällt ein Gebäude mit
fehlendem oder nicht auflösbarem `DamageSound` weiterhin auf den globalen Sound
zurück, wie im Original.

## Zuständigkeit in VERA20K

- `rules/object_type.rs` und `rules/object_type/reader.rs`: das Feld nur für
  BuildingType, gelesen mit Phobos' booleschem Reader.
- `sim/combat/world_receiver.rs`: die Typsound-Schleife des Ergebnis-1-Zweigs
  und die Bedingung für den globalen Gebäudesound. Beide Anfragen werden vor
  dem Senden eines Sound-Events übersprungen.
- `rules/phobos_switch.rs`: der Schlüssel aktiviert Phobos für die Szene.

## Abweichungen

- Die native Ergebnistabelle und die beiden Anfrage stellen bleiben sonst
  unverändert; diese Funktion sperrt nur ihre Sound-Anfragen.
- Ein `DamageSound`, der existiert, aber kein Katalogeintrag auflöst, bleibt in
  VERA20K unaufgelöst; ohne `DisableDamageSound` gilt weiterhin der globale
  Rückfall des Originals.
