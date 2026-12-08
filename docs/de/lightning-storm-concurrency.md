---
layout: default
title: "Gleichzeitige Gewitterstürme"
lang: de
---

# Gleichzeitige Gewitterstürme

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Das Original spielt mit einem Satz globaler Gewittersturm-Variablen
(`0x00A9FAB4` und Nachbarn): Ein Sturm, der wütet oder herunterzählt, lehnt
jeden weiteren Start ab, egal, wem er gehört (`LightningStorm::HasDeferment @
0x0053A0E0`, geprüft von `SuperClass::ClickFire`). VERA kann dieses Limit aus
den Daten eines Mods oder einer Karte erhöhen. Das Original bleibt die Vorgabe:
Ohne den Schlüssel spielt das Spiel wie gamemd.

```ini
; RULESMD.INI eines Mods oder eine Karte
[General]
LightningStormMaxConcurrent=3   ; 1 ist das Original; auf 1..=20 begrenzt
[LightningStormSpecial]         ; unverändert: eine Superwaffe, viele Stürme
Type=LightningStorm
```

- Das Limit zählt Stürme, die wüten oder herunterzählen. Dauer, Startframe,
  Zelle, Haus und Wolken gehören jedem Sturm selbst; ein neuer Sturm beginnt
  auf der ersten freien Instanz, in Erzeugungsreihenfolge. Die Beleuchtung
  wird geteilt: Jeder wütende Sturm übernimmt das Ion-Profil, und das
  Ares-`Light.*` des ersten Sturms damit gilt. Jeder Sturm startet seinen
  eigenen Radarausfall für jedes Haus, das er nicht als Verbündeten zählt.
- Ein Start über dem Limit hinaus wird abgelehnt wie im Original stets: keine
  Ladung, keine Abklingzeit, der Client des Besitzers zeigt die Zeile „Sturm aktiv“.
- Computer spielen ein Ziel, solange weniger als das Limit wüten. Ein
  Countdown belegt weiterhin einen Platz, sodass der Start danach abgelehnt
  werden kann. Ares' Zielwarnung `lightningstorm_inactive` prüft nur, wie
  viele Stürme wüten: Sie meldet, dass so viele Stürme wüten wie das Limit
  erlaubt, nicht dass jeder Platz belegt ist.
- `Stop` (Triggeraktion 45 und das Teamskript) beendet jeden wütenden Sturm.
- Triggeraktionen 44 und 102 behalten die Originalprüfung: Sie starten nichts,
  solange ein Sturm wütet, und ein Countdown lässt sie nicht zu.

Restpunkte: Die obige Triggerprüfung ist noch nicht auf das Limit angehoben;
der Triggersturm eines Ares-Spiels hängt weiterhin am aktuellen Ares-Sturm,
statt eine neue Instanz zu reservieren; bei mehreren Ares-Stürmen liest die
Blitzexplosion die `Lightning.BoltExplosion` des ersten Sturms; ein Limit pro
Typ wird nicht gelesen. Die zusätzlichen Instanzen sind ein gespeichertes
Feld: Ältere Spielstände werden mit einem Sturm geladen, so wie sie spielten
(`sim::snapshot::migration`,
[Kompatibilität mit Spielerspeichern](save-compatibility.md)).

Der Schlüssel gehört zur Regeln-INI, daher deckt ihn der Mehrspieler-Regeln-Digest
bereits ab, und ein Spiel ohne diese Funktion ist ein anderer Build, den die
Buildprüfung ablehnt.

Code: `sim::superweapon::lightning_storm` (`LightningStorm::more`,
`reserve_slot`, `process_one`) und das Lesen des Limits in
`rules::ruleset::general` (`LightningStormMaxConcurrent`, Vorgabe 1, auf
`1..=20` begrenzt).
