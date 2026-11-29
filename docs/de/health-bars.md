---
layout: default
title: "Anzeigemodi des Gesundheitsstreifens"
lang: de
---

# Anzeigemodi des Gesundheitsstreifens <a id="health-strip-display-modes"></a>

[English](../health-bars.md) · [简体中文](../zh-CN/health-bars.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


`[VERA] HealthBars=` wählt aus, welche Objekte einen Gesundheitsstreifen zeichnen. gamemd zeichnet einen für das ausgewählte Objekt (mit der PIPBRD-Klammer) und einen leeren Streifen für das Objekt unter dem Cursor; jedes andere Objekt zeichnet nichts. Dies ist ein VERA-Anzeigemodus: `sim/` liest ihn nie, daher sind Speicherungen, Wiedergaben, Netzwerksynchronisierung und die KI nicht betroffen.

Legen Sie es unter **Optionen → Benutzeroberfläche → Gesundheitsbalken** fest. Es gilt sofort und wird als `[VERA] HealthBars=` in `VERA.INI` gespeichert; Der Profilschreiber speichert den Schlüssel erneut mit den anderen `[VERA]`-Werten, und auch das direkte Bearbeiten der Datei funktioniert.

| Wert | Verhalten |
|---|---|
| `0` (Standard) | GameMD-Regel: Ausgewählt zeichnet den Streifen und die Klammer, das schwebende Objekt zeichnet einen leeren Streifen. |
| `1` | Modus 0, plus ein nackter Streifen auf jedem anderen Objekt, das der lokale Spieler sehen kann. |
| `2` | Modus 0, plus ein nackter Streifen auf jedem anderen Objekt, das der lokale Spieler sehen kann und dessen Gesundheit nicht mehr voll ist. |

Ein Wert, den dieser Build nicht kennt, lautet `0`, sodass eine handbearbeitete Datei niemals den Originalstreifen verbirgt.

## Welche Objekte gelten als gesehen? <a id="which-objects-count-as-seen"></a>

Der Streifen folgt der Hüllenebene, die die Körper verwenden: Die Zelle des Objekts muss erkundet werden und darf nicht von einer feindlichen Lücke bedeckt werden, und zwar für jedes Haus gleichermaßen, sodass ein Objekt, das zuvor auf nicht offenbartem Boden platziert wurde, ebenfalls keinen Streifen erhält. Unter der Spieloption `FogOfWar` muss sich die Zelle auch in aktueller Sichtweite befinden. `MultiplayPassive` Häuser (serienmäßig neutral und speziell) erhalten in den Modi 1 und 2 kein automatisches Strippen; Wenn Sie einen auswählen oder mit der Maus darüber fahren, wird immer noch GameMDs eigener Streifen gezeichnet. Die Verkleidungsregel von gamemd gilt weiterhin: Eine gegnerische Mirage, die als Baum getragen wird, zieht in jedem Modus keinen Streifen, bis sie ausgewählt wird.

## Volle Gesundheit <a id="full-health"></a>

`Health::is_full(Strength)` entscheidet darüber, sodass ein Objekt genau an `Strength` als voll gilt, ein noch im Bau befindliches Gebäude jedoch nicht. Alle Technos nehmen teil: Infanterie, Fahrzeuge, Flugzeuge und Strukturen.

## Was den Modus nicht erweitert <a id="what-the-mode-does-not-widen"></a>

Nur der Gesundheitsstreifen folgt dem Modus. Die PIPBRD-Klammer bleibt nur ausgewählt, und diese behalten den ausgewählten oder schwebenden Zugriff von GameMd: Fracht-, Munitions- und Garnisonspips, das Selbstheilungssymbol, Kontrollgruppenziffern und Phobos `DigitalDisplay`. Wenn `phobos` einkompiliert ist, folgt ein innerhalb des Gesundheitsstreifens gezeichneter Schildbalken dem Streifen, da er denselben Block teilt.

## Reste <a id="residuals"></a>

- Die Anzahl der sichtbaren Objekte multipliziert mit der Pip-Anzahl (17 für Mobilgeräte, 8 für Infanterie) ist die zusätzliche Instanzlast in den Modi 1 und 2. Es wurde noch keine Frame-Time-Messung mit 20.000 Einheiten aufgezeichnet.
- `docs/ini-commander-personalities.md` und andere Produkterweiterungen behalten ihre eigenen Präsentationsschalter; Diese Option ist unabhängig davon.
