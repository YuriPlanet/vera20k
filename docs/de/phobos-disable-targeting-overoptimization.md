---
layout: default
title: "Die Überoptimierung der Zielwahl abschalten"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Die Überoptimierung der Zielwahl abschalten

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Phobos-Funktion. Der Phobos-Schalter des Spiels öffnet sich, wenn die Regeln, der Modus oder die Karte `DisableOveroptimizationInTargeting` in `[General]` enthalten oder `[General] Phobos=yes` gesetzt ist; der Wert des Schlüssels (Standard no) entscheidet dann, ob die Optimierung abgeschaltet wird. Bei ausgeschaltetem Schalter bleibt gamemds Optimierung erhalten.

gamemds Ringscan kehrt zurück, sobald er irgendeinen Kandidaten auf dem Ring `radius/4` oder `radius/2` seiner Suchgrenze hält. Eine Einheit beschießt daher den Feind vor ihren Füßen statt eines schlechter platzierten, aber bedrohlicheren einige Zellen weiter draußen. Dieser Schlüssel nimmt diese Rückkehr heraus, und der Durchlauf besucht jeden Ring bis zur Grenze.

```ini
[General]                              ; rulesmd.ini
DisableOveroptimizationInTargeting=no  ; boolean, default no
```

Phobos merkt an, dass die Optimierung im Durchschnitt so gut wie nichts kostet — die meisten Zielaufrufe finden überhaupt kein Ziel —, aber das Spielgeschehen durchaus verändert. Nur der native `Greatest_Threat`-Ringdurchlauf hat ein Band zum Entfernen: Die flachen Durchläufe (Hunt, die Quarry-Masken, Phobos' eigene Angriffsskriptaktionen) nehmen es nie.

Eine verwandte Korrektur braucht nur eingeschaltetes Phobos, nicht diesen Schlüssel. Das Original sucht fliegende Objekte in einem Raster aus 20 x 20 Kartensektoren und lässt bei größeren Reichweiten einige Sektoren nahe den Ecken des Suchbereichs aus. Phobos (Hook `0x412B40`) liest jeden Sektor, den der Bereich berührt, sodass Zielsuche und Flächenschaden dort keine Flugzeuge mehr übersehen.

## Native Fundstellen

- `TechnoClass::Greatest_Threat @ 0x006F8DF0`, nach jedem Ring: `MOV EAX,ECX` / `CDQ ; AND EDX,3 ; ADD EAX,EDX` / `SAR EAX,2` (`0x006F9AEE..0x006F9AFC`) bildet `radius/4`, und `CMP EDI,EAX` / `JE 0x006F9B49` kehrt zurück, wenn der Ringindex dieser Ring ist. Derselbe Vergleich bei `radius/2` folgt (`0x006F9B01..0x006F9B0A`, `JZ 0x006F9B49`). `0x006F9B49` ist der gemeinsame Ausgang der Funktion (`POP EDI ; POP ESI ; MOV EAX,EBX`), sodass der Durchlauf mit dem bereits gehaltenen Kandidaten endet.
- Phobos `Hooks.Targeting.cpp`, Hook `0x006F9AF4`, Länge 6, ersetzt die Vorzeichenbehandlung der ersten Division (`CDQ ; AND EDX,3 ; ADD EAX,EDX`) durch einen Sprung nach `0x006F9B1B`, unterhalb beider Vergleiche, sodass keiner läuft.
- Quelle: `src/Ext/Techno/Hooks.Targeting.cpp`, `src/Ext/Rules/Body.cpp` und `src/Ext/Rules/Body.h`, von TaranDahl (航味麻酱).

## Wo VERA20K es verankert

- `rules/ruleset/general.rs`: `[General] DisableOveroptimizationInTargeting`.
- `rules/ruleset/config_hash.rs`: `phobos-disable-overoptimization-in-targeting-v1`, nur gehasht, solange Phobos läuft, sodass ein Spiel, das den Schlüssel ohne Phobos liest, den Stock-Digest behält.
- `sim/combat/greatest_threat.rs`: `is_early_return_ring` benennt die beiden Ringe, `early_return` steuert die Rückkehr; bei ausgeschaltetem Schalter läuft der native Pfad.
