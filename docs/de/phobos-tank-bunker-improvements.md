---
layout: default
title: "Verbesserungen am Panzerbunker"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Verbesserungen am Panzerbunker

Das unveränderte gamemd geht bei einem Panzerbunker von einer geraden
Fundamentbreite aus: Die Einheit dreht sich zum Gebäude, wird auf einen
Unterzellenpunkt nahe der Gebäudemitte gezwungen und verlässt den Bunker über
die Nahzellensuche von `EmptyBunker`. Phobos lässt ungerade Fundamentbreiten
direkt die Fundamentmitte verwenden, legt das Aktualisierungsintervall der
Installationsmaschine offen und kann die fest codierten Prüfungen für Turm,
Waffe und `SpeedType` außer `Hover` überspringen.

```ini
[General]
BunkerStateUpdateDelay=15          ; Spiel-Frames, Standard 15

[BuildingType]                     ; rulesmd.ini oder Typdaten der Karte
BunkerStateUpdateDelay=            ; optional; erbt den globalen Wert

[VehicleType]
BunkerableAnyway=false             ; statische Zulassungsprüfungen überspringen
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[General] BunkerStateUpdateDelay` | 15 | `Mission_Repair`-Intervall, solange der Installationszustand nach Idle und vor Bunkered liegt |
| `[BuildingType] BunkerStateUpdateDelay` | global | Überschreibung pro Bunker |
| `[VehicleType] BunkerableAnyway` | false | Mit `Bunkerable=yes` entfallen Turm-, Waffen- und `SpeedType`-Prüfung außer `Hover` |

Der Pfad für ungerade Fundamente verlangt gleiche X- und Y-Größe, etwa `2x2`
oder `3x3`; andere Formen werden nicht unterstützt. Bei ungerader Breite liefert
`BuildingClass::GetDockCoord` die Gebäudemitte (`0x447BE3`), Zustand 1 dreht die
annähernde Einheit nicht (`0x459069`), und Zustand 2 richtet sie nach dem
Anhalten nach Süden aus und wechselt in `RotateInBunker`, statt sie auf einen
Unterzellenpunkt zu zwingen (`0x459101`). Verkauf, Zerstörung oder manuelles
Entladen eines solchen Bunkers setzen die Einheit mit
`GetMapCoords() + (-1, +1)` und `NearByLocation` in eine nahe befahrbare Zelle,
setzen das Ziel und reihen Move ein, ohne den Locomotor einzuschalten oder einen
Drive-Track zu erzwingen (`0x4593C7`, `0x4596EC`). Danach folgen weiterhin das
Löschen beider Verbindungen und das BREAK.

`BunkerableAnyway=yes` überspringt nur die statischen Prüfungen. Die Einheit
braucht weiterhin `Bunkerable=yes`; eine parasitierte Einheit und ein primärer
`Hover`-Locomotor werden weiterhin abgelehnt, und der primäre Locomotor muss
Drive, Walk, Tunnel, Teleport oder Jumpjet sein. Ein Fahrzeug ohne Turm oder mit
`OmniFire=no` dreht sich im Bunker weiterhin. Dies ist Phobos' Hook `0x70FB73`,
keine allgemeine Umgehung der Bunkerverbindung.

Der Zustandsbesitzer der Installationsmaschine ist `BunkerRuntime`;
`has_odd_foundation` beschränkt jeden Zweig für ungerade Mitten auf
`rules.phobos()`, sodass unveränderte Retail-Daten weiterhin das ursprüngliche
Verhalten mit geradem Fundament spielen. Der Regel-Digest enthält ein
wirksames globales Intervall, wenn es von 15 abweicht und ein Bunkertyp
existiert, typbezogene Intervalle auf Bunkertypen, die von diesem globalen Wert
abweichen, sowie `BunkerableAnyway`-Typen, solange ein Bunkertyp existiert.

`[General] Phobos=no` behält das ursprüngliche Andocken mit geradem Fundament,
den 15-Frame-Reparaturtakt und die ursprünglichen Zulassungsprüfungen. Die
Schlüssel selbst schalten Phobos ein, wenn kein `Phobos=`-Schlüssel antwortet.
