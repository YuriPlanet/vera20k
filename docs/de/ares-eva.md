---
layout: default
title: "Optionale Ares EVA-Stimmen"
lang: de
---

# Optionale Ares EVA-Stimmen <a id="optional-ares-eva-voices"></a>

[English](../ares-eva.md) · [简体中文](../zh-CN/ares-eva.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, liest in jedem Build ([Ares](ares.md)) zusätzliche EVA-Voice-Tags. Andere Spiele behalten die ursprünglichen drei Stimmspalten und das ursprüngliche Verhalten der Seitenbindung bei.

Registrieren Sie zusätzliche Tags im festen `EVAMD.INI` neben seinen gewöhnlichen Ereignissen:

```ini
[EVATypes]
0=ExampleVoice

[DialogList]
0=EVA_Example

[EVA_Example]
Allied=EXAMPLEA
Russian=EXAMPLER
Yuri=EXAMPLEY
ExampleVoice=EXAMPLEV
```

Das ausgewählte Beispiel des Ereignisses ist ein physischer Dateiname ohne `.WAV`, begrenzt auf acht native Bytes. Eine fehlende zusätzliche Spalte ist stumm; es fällt nicht auf Yuri zurück. Tags behalten ihre erste Registrierungsreihenfolge und werden ohne ASCII-Groß-/Kleinschreibung verglichen. `Allied`, `Russian` und `Yuri` bleiben die integrierten Tags.

Wählen Sie unter „Regeln“ ein Tag für eine vorhandene Seite aus:

```ini
[ExampleSide]
EVA.Tag=ExampleVoice
```

Jeder erreichte Regeldurchlauf löst diesen Schlüssel anhand desselben festen EVAMD-Katalogs auf. Fehlende, leere und unbekannte Werte behalten die bisherige Auswahl bei. Nicht registriertes `none` oder `<none>` löscht es; Stattdessen gewinnt ein registrierter Tag mit dieser Schreibweise. EVAMD ist keine Karten-/Modusregelebene. Der Status „Gespeicherte Seite“ behält den aufgelösten Index bei.

Neue/erfolgreiche Saved-Load-Akzeptanzbindungen von `Scenario.Side`. Die Warteschlange enthält Ereignisidentitäten und wählt das Beispiel beim Entfernen aus der Warteschlange aus, sodass sich eine spätere explizite Bindung auch auf ein bereits in der Warteschlange befindliches Ereignis auswirkt. Durch das Zurücksetzen der Warteschlange bleibt diese Bindung erhalten.

Lesergrenzen, native Kontrollabdeckung und Ausschlüsse sind im [native component evidence](../tools/spatial_oracle/ares_eva.md) dokumentiert. Diese Funktion lädt keine Ares-DLLs und stellt keine vollständige Mod-Kompatibilität her.
