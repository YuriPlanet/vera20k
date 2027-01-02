---
layout: default
title: "Optionaler Phobos-zentrierter Pausenmenü-Hintergrund"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionaler Phobos-zentrierter Pausenmenü-Hintergrund

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Phobos-Funktion. `[Sidebar] CenterPauseMenuBackground=yes` in `uimd.ini` platziert den modalen Hintergrund des aktiven Szenarios in seiner eigenen Größe in der Mitte des Schlachtfelds. Der Standardwert ist `no`, wobei VERA die Grafik stattdessen über das gesamte Schlachtfeld ausdehnt, da VERAs Rahmen jede Größe annehmen (`InGameShellLayout::with_battlefield_background`).

`uimd.ini` ist die Client-Darstellungsebene, daher wirkt dieser Schlüssel für sich allein: Er benötigt den Phobos-Schalter des Spiels weder noch öffnet er ihn; diesen entscheiden die Regeln, bevor die UI-Datei geladen wird.

```ini
[Sidebar]
CenterPauseMenuBackground=false  ; boolean, default no
```

`0x0072FC60` passt den Hintergrund anhand der Auflösung an und veröffentlicht ihn an `0x00B0FC30` als `(0, 0, canvas)`. Der Schalter verschiebt die Ecke dieses Rechtecks in die Mitte des Schlachtfelds: den Rahmen abzüglich der rechten 168-Pixel-Spalte und des unteren 32-Pixel-Streifens. Retail `BKGDSM/MD/LG[Y].SHP` füllt diesen Bereich genau mit 640 x 480, 800 x 600 und 1024 x 768 aus, sodass sich die Lagergrößen weder verschieben noch dehnen; der Wechsel ist bei anderen Rahmengrößen oder bei Kunstwerken mit einer anderen Größe als dem Rahmen von Bedeutung, wobei die Leinwand ihre Größe behält und auf beiden Seiten gleichmäßig beschnitten oder schwarz umrahmt wird.

Quelle: der `[Sidebar]` eingelesene `src/Phobos.INI.cpp` (Standard `false`) und der `InitSideRectangles_CenterBackground` Hook bei `0x72FCB5` (`src/Ext/Sidebar/Hooks.cpp`). Diese Adresse ist `mov [0x00B0FC30], eax`, die das gerade gefüllte Rechteck `0x0072FC60` speichert; der Hook schreibt die X/Y-Achse des Rechtecks, auf das `eax` zeigt, neu, bevor der Speicher ausgeführt wird.

## Wo VERA20K es besitzt

- `rules/phobos_pause_menu.rs` – liest den Schlüssel vom geladenen `UIMD.INI`.
- `ui/shell/in_game_shell.rs` – `InGameShellLayout::with_centered_background`, die Hook-Arithmetik, angewendet auf das Layout, das `0x0072FC60` erzeugt.
- `app/loading/init_helpers.rs` – liest den Schalter neben den Superwaffen-Seitenleisteneinstellungen aus derselben Datei.
- `app/frontend/skirmish_shell_render/in_game_shell.rs` – wendet es an, wenn ein aktives Spiel-Shell angelegt wird, sodass das Pausenmenü, die Spielsteuerung, Abbruch und Diplomatie alle die Platzierungsfarben `0x72F540` teilen.

## Kompatibilitätshinweise

- Der Hintergrund wird immer noch auf den gesamten Rahmen beschränkt, während `0x72F540` ihn zeichnet: Kunst, die breiter als das Schlachtfeld ist, verläuft unter der rechten Spalte, die danach malt, anstatt am Rand der Spalte abgeschnitten zu werden.
