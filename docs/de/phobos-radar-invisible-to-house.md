---
layout: default
title: "Optional: Phobos-Radarunsichtbarkeit nach Haus"
lang: de
---

# Optional: Phobos-Radarunsichtbarkeit nach Haus

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

`RadarInvisible=` verbirgt die Live-Radarpixel eines Typs, aber im Original
sind sie immer für jedes Haus außer dem Besitzer und dessen Verbündeten
verborgen. Dieser Phobos-Schlüssel benennt die Häuser, die blind bleiben:
`enemies` verbirgt sie nur vor Feinden, `none` zeigt sie allen usw. Er wirkt in
jedem Build: Der Schlüssel in den Regeln, im Modus oder auf der Karte schaltet
Phobos für das Spiel ein
([the Phobos switch](phobos.md#the-phobos-switch)).

```ini
[SOMETECHNO]                    ; TechnoType
RadarInvisible=yes              ; erforderlich: ohne dies wirkt der Schlüssel nicht
RadarInvisibleToHouse=enemies   ; none, owner/self, allies/ally, team,
                                ; enemies/enemy, others, all
```

Der Wert ist eine kommagetrennte Liste von Häusern; jedes Token fügt eines
hinzu:

- `owner` / `self`: das eigene Haus des Objekts, sodass auch der Besitzer den
  Punkt verliert.
- `allies` / `ally`: Häuser, die mit dem Besitzer des Objekts verbündet sind.
- `team`: `owner` und `allies`.
- `enemies` / `enemy`: jedes Haus, das weder der Besitzer noch verbündet ist.
- `neutral`: Häuser, deren Regeln `MultiplayPassive=` setzen (die neutralen und
  speziellen Häuser des Spiels); Phobos prüft dies vor der Allianzprüfung.
- `others`: `allies` und `enemies`, jedes Haus außer dem Besitzer.
- `all`: jedes Haus, auch ein neutrales Haus.
- `none`: kein Haus, sodass die Pixel immer gezeichnet werden.

`enemies` ist der Standard, wenn keine Regelschicht einen lesbaren Wert
liefert; so verhält sich das originale `RadarInvisible`. `<default>` löscht den
Wert; eine leere Schicht behält ihn, und ein unbekanntes Token wird ignoriert.

Die Prüfung fragt vom Besitzer des Objekts zum betrachtenden Spieler, wie
Phobos' `EnumFunctions::CanTargetHouse(flags, pTechno->Owner,
HouseClass::CurrentPlayer)`. Das originale `PlayerPtr->Is_Ally_ByObject` fragt
in die andere Richtung, daher unterscheiden sich bei einer einseitigen
Allianz die Antworten; bei den gegenseitigen Allianzen, die ein Spiel setzt,
stimmen sie überein. `RadarVisible=` kann Pixel nicht zurückbringen, die diese
Prüfung verbirgt; die Nebel- und Unbedeutendheitsprüfungen bleiben unverändert.

Quelle: `TechnoTypeExt::RadarInvisibleToHouse` (`src/Ext/TechnoType/Body.cpp`,
`Body.h`) liest den Schlüssel, und `RadarClass_ProcessPoint_RadarInvisible`
(`src/Ext/Techno/Hooks.cpp`) ist bei `0x655DDD` (sechs Bytes) über die gesamte
`RadarInvisible`-Prüfung von `RenderCellPixel` gehakt und kehrt für ein
verborgenes Pixel nach `0x655E66` zurück, sonst für die späteren Prüfungen nach
`0x655E19`.

## Wo VERA20K es besitzt

- `src/rules/object_type.rs` und `src/rules/object_type/reader.rs` — das Lesen
  pro Typ (`RadarInvisibleToHouse`), als Phobos-Eingabe markiert.
- `src/render/radar/tracker.rs` — das Live-Pixel-Tor, das es anwendet.

## Restabweichungen

- Diese Seite deckt Phobos' `TechnoType`-Schlüssel ab. Phobos' separate
  `TerrainType`-Korrektur für `RadarInvisible` (Konstruktor von
  `TerrainTypeExt` und der Terrainfarben-Hook in `CellClass`) ist eine andere
  Portierung und wird hier nicht geändert.
- Phobos prüft einen neutralen Betrachter über `HouseClass::IsNeutral` vor der
  Allianzprüfung; VERA liest dasselbe `MultiplayPassive=`-Merkmal am Haus des
  Betrachters, sodass `neutral` und `all` ein Objekt vor neutralen und
  speziellen Häusern verbergen.
- Der Wert wird für jedes `ObjectType` (Gebäude, Infanterie, Fahrzeuge und
  Flugzeuge) gelesen; nur das Live-Pixel-Tor verwendet ihn, und die
  Registrierungs- und Entdeckungspfade behalten ihr Originalverhalten.
