---
layout: default
title: "Ares-Tastaturbefehle"
lang: de
---

# Ares-Tastaturbefehle <a id="ares-keyboard-commands"></a>

[English](../ares-commands.md) · [简体中文](../zh-CN/ares-commands.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ares 3.0 registriert seine Tastaturbefehle dort, wo gamemd UnitTabs zuweist (CommandClassCallback_Register, Hook `0x533058`, Ares.dll `10002A80`, `Ares.Commands.cpp`), in dieser Befehl: AIControl (nur mit `-AI-CONTROL`), MapSnapshot, DumpTypes, DumpMemory, DumpAIBasePlan, FPSCounter und TogglePower. VERA registriert sie an der gleichen Stelle in ihrer Befehlsliste (`app::input::hotkeys::catalog`) und listet sie auf der Tastaturseite auf, während Ares spielt. Ihre Namen, Kategorien und Beschreibungen stammen aus dem CSF (`TXT_TOGGLE_POWER`, `TXT_INTERFACE`, `TXT_TOGGLE_POWER_DESC`, ...). Keiner hat einen Standardschlüssel.

## FPSCounter und die Versionshinweise <a id="fpscounter-and-the-release-note"></a>

Der FPSCounter-Befehl (`src/Commands/FPSCounter.h`, Ares.dll `100022F0`; Texte `TXT_FPS_COUNTER`, `TXT_DEVELOPMENT`, `TXT_FPS_COUNTER_DESC`) zeigt oder verbirgt einen Frame-Zähler. Es beginnt verborgen und bleibt von einem Spiel zum nächsten so eingestellt.

TacticalClass_Draw_TheDarkSideOfTheMoon (Ares.dll `1006BE80`, Hook `0x006D4B25`, `Misc/Surfaces.cpp`) druckt Linien unten links auf dem Schlachtfeld, nach den Timer-Linien und vor dem Ergebnisbanner, von unten nach oben (`app::presentation::ares_tactical_text`):

- `TXT_RELEASE_NOTE` der String-Tabelle in Rot, wenn sie Text enthält. Ares‘ eigenes `ares.csf` hält es leer, also setzt ein Mod es in ein `stringtable00.csf` bis `stringtable99.csf`;
- während der Zähler läuft, `FPS: <rate> Avg: <average>` in Weiß: die Frames, die das Spiel in der letzten Sekunde gezählt hat, und der Durchschnitt seit Beginn der Zählung (gamemd `0x0055E33B`).

Jede Linie befindet sich auf einem schwarzen Kästchen in ihrer eigenen Größe am linken Rand des Schlachtfelds. Die Stabilitätswarnung, die Ares 3.0 zuerst drucken könnte, ist nie gesetzt (`Ares::GetStabilityWarning`, `10003650`, gibt nichts zurück).

## TogglePower <a id="togglepower"></a>

```ini
[General]
TogglePowerAllowed=yes   ; rulesmd.ini: lets the command arm power mode
```

Der Befehl (`src/Commands/TogglePower.h`) ruft `SetTogglePowerMode(-1)` (`0x004AC820`) von gamemd auf, wenn `TogglePowerAllowed=` gesetzt ist. Dadurch wird der Energiemodus aktiviert, das Anzeigebyte YR wird nie aktiviert (`app::input::power_mode`, das Byte in `ui::sidebar::gadget_flash`):

- Für die Teilnahme ist eines der Gebäude des Spielers und keine Gebäudeplatzierung erforderlich, und die Auswahl wird gelöscht. Der Reparatur-, Verkaufs- und Beacon-Modus schaltet sie aus und schaltet sie aus. Klicken Sie mit der rechten Maustaste (Abbrechen `0x004AAD30`), die Teamtasten und Nächstes/Vorheriges Objekt schalten es aus; Dies gilt auch für das Platzieren eines Gebäudes, eines Superwaffenknopfs und einer Eingabesperre für einen Auslöser.
- Wenn nichts ausgewählt ist, ist der Cursor über einem der Gebäude des Spielers, das ausgewählt werden kann, kein 1x1-Deployer, hat `TogglePower=` und verbraucht Strom oder ist `Powered=` und zeigt TogglePower an, andernorts wird NoTogglePower (DetermineAction `0x00692815`, Ares DisplayClass_ChooseAction_TogglePower `1005C790`, Haken `0x0069281E` angezeigt, was ebenfalls verhindert, dass sich ein Gebäude nach außen oder unten verzieht EMP). Beide Cursor sind `[MouseCursors]` Einträge.
- Ein Klick auf ein solches Gebäude schaltet es aus, wenn es eingeschaltet ist, und wieder ein, wenn es ausgeschaltet ist (BandBox_LeftUp `0x004ABFB3`, Ares DisplayClass_LeftMouseButtonUp_ExecPowerToggle `10057ED0`, Hook `0x004ABFBE`), über das vorhandene On/Off-Line-Ereignis (`Command::SetBuildingOnLine`). Im Modus (`0x004AC31A`) startet keine Bandbox.

Ein neues Szenario beginnt mit ausgeschaltetem Energiemodus, wie bei „Reparieren und Verkaufen“ (Display Init_Clear `0x004A88C0`). Eine im Energiemodus erstellte Speicherung wird bei ausgeschaltetem Modus geladen (`sim::snapshot::saved_local_view`).

## Nicht zutreffend <a id="not-applicable"></a>

- AIControl übergibt das Haus des Spielers an den Computer. Ares registriert es nur, wenn es mit `-AI-CONTROL` gestartet wird, einem Schalter. VERAs Launcher hat kein Gegenstück für ([ares-skipped-hooks.md](ares-skipped-hooks.md)).
- DumpTypes und DumpAIBasePlan schreiben die Typlisten und die Basispläne der Computerspieler in das Debug-Protokoll von Ares; DumpMemory schreibt einen Windows-Minidump. VERA hat weder das Log noch den Dump.

MapSnapshot ist in [ares-remaining.md](ares-remaining.md) geöffnet.
