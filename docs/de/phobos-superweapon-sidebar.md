---
layout: default
title: "Optionale Phobos-Superwaffen-Seitenleiste"
lang: de
---

# Optionale Phobos-Superwaffen-Seitenleiste <a id="optional-phobos-superweapon-sidebar"></a>

[English](../phobos-superweapon-sidebar.md) · [简体中文](../zh-CN/phobos-superweapon-sidebar.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos` und setzen Sie `[Sidebar] SuperWeaponSidebar=yes` in `uimd.ini`, um Superwaffen-Cameos in einer Spalte am linken Rand wie C&C3 zu platzieren. Der Standardwert ist `no`.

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

`Interval` addiert sich zur festen 60-Pixel-Cameo-Breite, um die Spaltenhintergrundbreite zu bilden. `CameoHeight - 48` ist die Lücke zwischen Cameos. `Max` ist auf `(screen height - 96) / CameoHeight`, die 96-Pixel-Vertikalreserve der Quelle, beschränkt.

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
SW.UseAITargeting=false                 ; boolean, Ares constraint gate
SidebarPCX=                             ; Ares PCX cameo, wins over the SHP
SW.AITargeting=                         ; Ares mode, default from the Type's handler
SW.AITargeting.Constraints=             ; overrides the mode's default gate
```

In `RA2MD.INI` (VERA liest es durch seine importierten Client-Einstellungen):

```ini
[Phobos]
SuperWeaponSidebar.RequiredSignificance=0 ; integer, default 0
```

Es werden nur Superwaffen mit `Significance >= RequiredSignificance` angezeigt. Mit `SuperWeaponSidebarKeysEnabled=yes` erhalten die ersten zehn Cameos der ersten Spalte die Positionsbefehle `FireTacticalSW1..10`; Eine zugewiesene Taste ersetzt den fertigen Text auf dem Cameo. Lokalisieren Sie sie mit `TXT_FIRE_TACTICAL_SW_XX` und `TXT_FIRE_TACTICAL_SW_XX_DESC` (`%d` erhält 1..10) und das Umschalten mit `TXT_TOGGLE_SW_SIDEBAR` und `TXT_TOGGLE_SW_SIDEBAR_DESC`.

Superwaffen, die die Spalten nicht halten können, behalten ihren normalen Cameo-Auftritt in der rechten Seitenleiste. Wenn Sie auf ein linkes Cameo klicken, werden derselbe Start-/Auswahlpfad und dieselben Sounds wie beim rechten Cameo verwendet. Ein Rechtsklick löscht die ausgewählte Superwaffe. Wenn Sie auf den Schalter klicken, werden die Spalten ein- oder ausgeblendet und der Sound der GUI-Hauptschaltfläche wird abgespielt. Der ausgeblendete Zustand wird beim Speichern in der lokalen Seitenleistenhülle angezeigt. Wenn Sie den Mauszeiger über ein Cameo bewegen, werden der Tooltip-farbige Ein-Pixel-Umriss und der gleiche Name/Kosten-Tooltip wie beim rechten Cameo gezeichnet. Wenn das Spiel Ares ([Ares](ares.md)) spielt, ersetzt ein `SidebarPCX=`-Bild das SHP-Cameo und eine Superwaffe mit `SW.UseAITargeting=yes`, deren `SW.AITargeting.Constraints`-Fehler dunkler wird und sich nicht starten lässt, auf der linken Seite und, sobald sie feuern kann, auf der rechten Seite.

Die linke Seitenleiste wird in nativen Bildschirmpixeln angezeigt, sodass die Seitenleistengröße des Clients sie nicht skaliert oder in der Größe ändert. Auf der Seite mit den Tastatureinstellungen wird `FireTacticalSW1..10` nur während `SuperWeaponSidebarKeysEnabled=yes` und der Umschaltbefehl nur während `ToggleSuperWeaponSidebarKeyEnabled=yes` aufgeführt.

Quelle: `SWSidebarClass::AddButton`/`AddColumn`/`SortButtons` (`src/Ext/Sidebar/SWSidebar/SWSidebarClass.cpp`), `SWColumnClass::Draw`/`AddButton`/`SetHeight` (`src/Ext/Sidebar/SWSidebar/SWColumnClass.cpp`), `SWButtonClass::Draw`/`Action`/`LaunchSuper` (`src/Ext/Sidebar/SWSidebar/SWButtonClass.cpp`), `ToggleSWButtonClass::{Draw,Action,UpdatePosition,SwitchSidebar}`, der `[Sidebar]` liest in `src/Phobos.INI.cpp`, `RulesExt`/`SWTypeExt` Körper liest, und `src/Commands/FireTacticalSW.h`.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/phobos_sw_sidebar.rs` – `uimd.ini`, globale Schalter und Seitengrafiknamen.
- `rules/superweapon_type.rs` – Erlaubnis pro Typ, Hauslisten, Bedeutung und `SW.ShowCameo`.
- `ui/sw_sidebar.rs` — `AddColumn` Kapazität und `SortButtons` Geometrie.
- `app/presentation/sw_sidebar.rs` – Mitgliedschaft, Befehl, Umschaltstatus, Zeichnungsstatus pro Frame und Treffertests.
- `app/presentation/sw_sidebar_build.rs` und `render/sw_sidebar_art.rs` – der PCX-Atlas und die fünf Zeichenebenen.
- `app/input/sw_sidebar.rs` und `app/input/dispatch.rs` – Zeigereingabe und die Positions-/Umschaltbefehle.

## Originalprojekt und Autoren <a id="original-project-and-authors"></a>

Phobos‘ „Exklusive Superwaffen-Seitenleiste“ wird **NetsuNegi** und **CrimRecya** in Phobos‘ `CREDITS.md` gutgeschrieben. VERA20K implementiert das Verhalten in Rust und lädt oder verteilt die Phobos-DLL nicht.

## Reste <a id="residuals"></a>

- Bei einer Ares-Einschränkungsverweigerung wird der Cameo-Klickton abgespielt, es wird jedoch keine `Message.CannotFire`-Zeile angezeigt. lediglich der Start wird zurückgehalten.
- Durch einen zulässigen Klick auf einen `SW.UseAITargeting=yes`-Typ wird dieser in einer der Seitenleisten für die manuelle Ausrichtung ausgewählt. Phobos' `LaunchSuper` und Ares' Click-Hook in der rechten Seitenleiste (10034EB7..10034EE4) feuern ihn stattdessen gleichzeitig auf Ares' KI-Zielauswahl der Zelle.
- Phobos verdunkelt einen Cameo-Auftritt mit `DARKEN.SHP` und dem Darken-Blitter; Die linke Seitenleiste halbiert stattdessen die Farbe des Cameo.
- VERA schreibt nie in die zweite Verteidigungszelle des Hauses (+0x54F8), also lehnt `defensive_cell_set` immer ab und `defensive_cell_clear` nie.
- In einem Spiel ohne Ares liest ein Phobos-Build Phobos' eigene Kopien von `SidebarPCX`, `Money.Amount` und `SW.UseAITargeting` nicht: Die linke Seitenleiste zeichnet das SHP-Cameo, wird nie für Geld abgedunkelt und startet `SW.UseAITargeting`-Typen, die Phobos ohne Ares ablehnt.
- Phobos liest die beiden `[GlobalControls]`-Schalter einmal von `RULESMD.INI`; VERA liest sie aus den geschichteten Regeln jedes Szenarios.
- Die linke Seitenleiste schwebt über einem Cameo-Auftritt ohne Bildmaterial und zeigt dennoch einen Tooltip und einen Umriss an, der mit der Existenz der nativen Schaltfläche ohne Bildmaterial übereinstimmt.
