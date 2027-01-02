---
layout: default
title: "Optionale Phobos-Superwaffen-Seitenleiste"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Superwaffen-Seitenleiste

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Phobos-Funktion; sie bleibt ruhend, bis das Spiel Phobos spielt. Phobos spielt, wenn die Regeln `[General] Phobos=yes` oder einen beliebigen Phobos-eigenen Regelschlüssel tragen, einschließlich der Seitenleisten-Schlüssel unten. Danach platziert `[Sidebar] SuperWeaponSidebar=yes` in `uimd.ini` Superwaffen-Cameos in einer Spalte am linken Rand wie C&C3. Der Standardwert ist `no`.

```ini
[Sidebar]
SuperWeaponSidebar=false            ; boolean, default no
SuperWeaponSidebar.Pyramid=true     ; boolean, default yes
SuperWeaponSidebar.Interval=0       ; pixels between columns, default 0
SuperWeaponSidebar.LeftOffset=0     ; cameo offset from the column's left edge
SuperWeaponSidebar.CameoHeight=48   ; cameo pitch, clamped to at least 48
SuperWeaponSidebar.Max=0            ; first-column cap, 0 derives it from resolution
SuperWeaponSidebar.MaxColumns=      ; column cap, default unlimited
```

`Interval` addiert sich zur festen 60-Pixel-Cameo-Breite, um die Spaltenhintergrundbreite zu bilden, und trennt eine Spalte von der nächsten. `CameoHeight - 48` ist die Lücke zwischen Cameos, und `LeftOffset` wird auf `Interval` geklemmt. `Pyramid=yes` verkürzt jede weitere Spalte um ein Cameo: die erste Spalte trägt die Kapazität, die nächste ein Cameo weniger und so weiter; `no` gibt jeder Spalte die Kapazität der ersten. Ein positives `Max` wird auf `(Bildschirmhöhe - 96) / CameoHeight` geklemmt, die 96-Pixel-Vertikalreserve der Quelle; `Max=0` leitet diese Kapazität ab, und `MaxColumns` beendet die Spaltenerzeugung (Standard unbegrenzt).

In `rulesmd.ini`:

```ini
[GlobalControls]
ToggleSuperWeaponSidebarKeyEnabled=true ; boolean, default yes
SuperWeaponSidebarKeysEnabled=false     ; boolean, default no

[AudioVisual]
SuperWeaponSidebar.AllowByDefault=false ; boolean, default no

[SOMESIDE]                              ; Side
SuperWeaponSidebar.OnPCX=               ; expanded-state collapse button
SuperWeaponSidebar.OffPCX=              ; collapsed-state expand button
SuperWeaponSidebar.TopPCX=              ; column top frame
SuperWeaponSidebar.CenterPCX=           ; per-cameo background and side frames
SuperWeaponSidebar.BottomPCX=           ; column bottom frame

[SOMESW]                                ; SuperWeaponType
SuperWeaponSidebar.Allow=               ; unset falls back to AllowByDefault
SuperWeaponSidebar.PriorityHouses=      ; owners in the list sort first
SuperWeaponSidebar.RequiredHouses=      ; empty means every owner
SuperWeaponSidebar.Significance=0       ; integer, default 0
SW.ShowCameo=true                       ; boolean, left-sidebar membership gate
SW.UseAITargeting=false                 ; boolean, manual-selection gate
SidebarPCX=                             ; PCX cameo, wins over the SHP
SW.AITargeting=                         ; Ares mode, default from the Type's handler
SW.AITargeting.Constraints=             ; overrides the mode's default gate
```

In `RA2MD.INI`, beim ersten Start vom Profillader einmalig nach `VERA.INI` importiert (danach liest das Spiel `VERA.INI`):

```ini
[Phobos]
SuperWeaponSidebar.RequiredSignificance=0 ; integer, default 0
```

Es werden nur Superwaffen mit `Significance >= RequiredSignificance` angezeigt. Mit `SuperWeaponSidebarKeysEnabled=yes` erhalten die ersten zehn Cameos der ersten Spalte die Positionsbefehle `FireTacticalSW1..10`; eine zugewiesene Taste ersetzt den fertigen Text auf dem Cameo. Lokalisieren Sie sie mit `TXT_FIRE_TACTICAL_SW_XX` und `TXT_FIRE_TACTICAL_SW_XX_DESC` (`%d` erhält 1..10) und schalten Sie mit `TXT_TOGGLE_SW_SIDEBAR` und `TXT_TOGGLE_SW_SIDEBAR_DESC` um.

Superwaffen, die die Spalten nicht halten können, behalten ihren normalen Cameo in der rechten Seitenleiste. Wenn Sie auf ein linkes Cameo klicken, werden derselbe Start-/Auswahlpfad und dieselben Sounds wie beim rechten Cameo verwendet. Ein Rechtsklick löscht die ausgewählte Superwaffe. Wenn Sie auf den Schalter klicken, werden die Spalten ein- oder ausgeblendet und der Sound der GUI-Hauptschaltfläche wird abgespielt. Der Umschaltstatus wird mit der lokalen Seitenleisten-Reihenfolge gespeichert: Ein Laden stellt den eingeklappten Zustand wieder her; ein Speicherstand ohne dieses Feld beginnt ausgeklappt. Wenn Sie den Mauszeiger über ein Cameo bewegen, werden der Tooltip-farbige Ein-Pixel-Umriss und der gleiche Name/Kosten-Tooltip wie beim rechten Cameo gezeichnet.

Ohne Ares liest Phobos seine eigenen Kopien von `SidebarPCX`, `Money.Amount` und `SW.UseAITargeting`: Ein `SidebarPCX=`-Bild ersetzt das SHP-Cameo; ein negativer `Money.Amount` sind die Credit-Kosten dieses Starts, also dunkelt das Cameo ab und verweigert den Start, solange der Besitzer sie nicht decken kann (ein positiver Betrag zahlt stattdessen Credits aus); `SW.UseAITargeting=yes` lässt einen Klick in die manuelle Zielauswahl eintreten. Wenn das Spiel Ares spielt ([Ares](ares.md)), behalten diese drei Felder die Ares-Reads, und eine Superwaffe mit `SW.UseAITargeting=yes`, deren `SW.AITargeting.Constraints` fehlschlagen, wird abgedunkelt und lässt sich nicht starten – links und, sobald sie feuern kann, auch rechts.

Die linke Seitenleiste wird in nativen Bildschirmpixeln angezeigt, sodass die Seitenleistengröße des Clients sie nicht skaliert oder in der Größe ändert. Die Tastatureinstellungen zeigen diese Befehle nur bei aktivem Phobos an. `SuperWeaponSidebarKeysEnabled=yes` aktiviert `FireTacticalSW1..10` und `ToggleSuperWeaponSidebarKeyEnabled=yes` den Umschaltbefehl für die Seitenleiste. Gespeicherte Tastenbelegungen bleiben beim Ausblenden erhalten.

VERAs eigene Option `LeftSupportPowerBar` (in den Optionen hinter dem Experimental-Hauptschalter) belegt bei Aktivierung den linken Rand: Die Phobos-Spalte zeichnet dann nichts, sodass sich die beiden Leisten nie überlappen.

Die beiden `[GlobalControls]`-Schalter kommen aus den geschichteten Regeln jedes Szenarios, nicht einmalig aus `RULESMD.INI`: VERA liest Regeln pro Szenario, Modus und Karte, sodass eine Karte oder ein Modus sie wie jeden anderen Regelschlüssel setzen kann. Das ist VERAs Regelschichtung, kein Verhaltensunterschied der Seitenleiste.

Quelle: `SWSidebarClass::AddButton`/`AddColumn`/`SortButtons` (`src/Ext/Sidebar/SWSidebar/SWSidebarClass.cpp`), `SWColumnClass::Draw`/`AddButton`/`SetHeight` (`src/Ext/Sidebar/SWSidebar/SWColumnClass.cpp`), `SWButtonClass::Draw`/`Action`/`LaunchSuper` (`src/Ext/Sidebar/SWSidebar/SWButtonClass.cpp`), `ToggleSWButtonClass::{Draw,Action,UpdatePosition,SwitchSidebar}`, das `[Sidebar]` liest ein `src/Phobos.INI.cpp`, `RulesExt`/`SWTypeExt` Haupttext und `src/Commands/FireTacticalSW.h`.

## Testkarte

`tests/maps/sw-sidebar.map` ist die eingecheckte Szene: ein menschlicher MCV und sechs Ingenieure neben vier neutralen Superwaffen und zwei Kraftwerken. Das Einnehmen der vier Gebäude gibt der Spalte vier fertige Cameos. Layout, der `UIMD.INI`-Schalter, den die Karte nicht setzen kann, und der Regenerationsbefehl stehen in `tests/maps/sw-sidebar.md`.

```powershell
python -m tools.run_test_map sw-sidebar --interactive
```

`python -m tools.run_test_map list` zeigt sie neben den anderen Testkarten, und `--ticks 1` ist der Headless-Ladetest. Die Karte behält den kurzen Griff `sw-sidebar`; der Name `phobos-superweapon-sidebar` dieser Seite ist ihre Dokumentations-URL, kein Testkarten-Griff.

## Wo VERA20K es besitzt

- `rules/phobos_sw_sidebar.rs` — `uimd.ini`, globale Schalter und Seitengrafiknamen.
- `rules/superweapon_type.rs` – Erlaubnis pro Typ, Hauslisten, Bedeutung, `SW.ShowCameo` und Phobos' eigene `SidebarPCX`/`Money.Amount`/`SW.UseAITargeting`-Kopien ohne Ares.
- `ui/sw_sidebar.rs` — `AddColumn` Kapazität und `SortButtons` Geometrie.
- `app/presentation/sw_sidebar.rs` – Mitgliedschaft, Befehl, Umschaltstatus, Zeichnungsstatus pro Frame und Treffertests.
- `app/presentation/sw_sidebar_build.rs` und `render/sw_sidebar_art.rs` – der PCX-Atlas und seine Zeichenebenen.
- `app/input/chrome_input.rs`, `app/input/dispatch.rs` und `app/input/tooltips.rs` – Zeigereingabe, die Seitenleisten-Aktion und die Hover-Tooltips.
- `app/in_game_dispatch.rs` und `app/in_game_dispatch/hotkeys.rs` – der Klickpfad und die Positions-/Umschaltbefehle.
- `app/persistence/phobos_settings.rs` – `[Phobos] SuperWeaponSidebar.RequiredSignificance`, aus `RA2MD.INI` befüllt.

## Kompatibilitätshinweise

VERA zentriert die Spalte an der Höhe des Interface-Rahmens (in einem verschobenen Layout an der Höhe des Schlachtfelds) und verankert sie an der Ecke des Powers-Felds plus dem Layout-Offset; Phobos zentriert an `DSurface::ViewBounds.Height` und verankert am linken Desktoprand. Pitch, Lücke, Kapazität, Reihenfolge und die Zeichenebenen sind die der Quelle.

## Originalprojekt und Autoren

Phobos‘ „Exclusive SuperWeapon Sidebar“ wird **NetsuNegi** und **CrimRecya** in Phobos‘ `CREDITS.md` zugeschrieben. VERA20K implementiert das Verhalten in Rust und lädt oder verteilt die Phobos-DLL nicht.
