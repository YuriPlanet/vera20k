---
layout: default
title: "Optionaler Phobos-Auswahlblitz"
lang: de
---

# Optionaler Phobos-Auswahlblitz

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

In Phobos kann eine Einheit beim Auswählen kurz aufblinken. VERA20K unterstützt diese Einstellung noch nicht.

```ini
[AudioVisual]                  ; rulesmd.ini
SelectionFlashDuration=15      ; flash length in frames, 0 = off

[Phobos]                       ; RA2MD.INI, imported into the VERA profile
ShowFlashOnSelecting=yes       ; client switch, default no
```

Eine Auswahl blinkt, wenn beide Einstellungen dies zulassen: Der Client-Schalter muss `yes` und die Dauer über 0 sein, und das ausgewählte Objekt muss vom aktuellen Spieler (`GetOwningHouse()->IsControlledByCurrentPlayer()`) gesteuert werden. Computereigene Einheiten blinken nie.

## Hinweise zum inaktiven Code

Der unten beschriebene Code ist im aktuellen Spiel inaktiv. Er lässt sich weder über eine Startoption noch über eine Karte aktivieren.

- `rules/phobos_selection_flash.rs`: `[AudioVisual] SelectionFlashDuration` (`RulesExt::LoadBeforeTypeData`, Konstruktorstandard 0).
- `app/persistence/phobos_settings.rs`: `[Phobos] ShowFlashOnSelecting`, aus dem importierten Spielerprofil lesen (Phobos liest `RA2MD.INI [Phobos]` direkt; VERA importiert diese Datei in `VERA.INI`).
- `app/presentation/state.rs`: Die Auswahlkante aktiviert den Blitz bei jeder lokalen Auswahl und passt zu den `ObjectClass_Select` Hooks von Phobos (`0x5F46AE`/`0x5F4718`).
