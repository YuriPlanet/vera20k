---
layout: default
title: "Optionale Phobos-Superwaffen-Seitenleiste"
lang: de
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

`Interval` addiert sich zur festen 60-Pixel-Cameo-Breite, um die Spaltenhintergrundbreite zu bilden. `CameoHeight - 48` ist die Lücke zwischen Cameos. `Max` ist an `(screen height - 96) / CameoHeight` geklemmt, der 96-Pixel-Vertikalreserve der Quelle.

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

In `RA2MD.INI` (VERA liest es durch seine importierten Client-Einstellungen):

```ini
[Phobos]
SuperWeaponSidebar.RequiredSignificance=0 ; integer, default 0
```

Es werden nur Superwaffen mit `Significance >= RequiredSignificance` angezeigt. Mit `SuperWeaponSidebarKeysEnabled=yes` erhalten die ersten zehn Cameos der ersten Spalte die Positionsbefehle `FireTacticalSW1..10`; eine zugewiesene Taste ersetzt den fertigen Text auf dem Cameo. Lokalisieren Sie sie mit `TXT_FIRE_TACTICAL_SW_XX` und `TXT_FIRE_TACTICAL_SW_XX_DESC` (`%d` erhält 1..10) und schalten Sie mit `TXT_TOGGLE_SW_SIDEBAR` und `TXT_TOGGLE_SW_SIDEBAR_DESC` um.

Superwaffen, die die Spalten nicht halten können, behalten ihren normalen Cameo in der rechten Seitenleiste. Wenn Sie auf ein linkes Cameo klicken, werden derselbe Start-/Auswahlpfad und dieselben Sounds wie beim rechten Cameo verwendet. Ein Rechtsklick löscht die ausgewählte Superwaffe. Wenn Sie auf den Schalter klicken, werden die Spalten ein- oder ausgeblendet und der Sound der GUI-Hauptschaltfläche wird abgespielt. Der Umschaltstatus wird mit der lokalen Seitenleisten-Reihenfolge gespeichert: Ein Laden stellt den eingeklappten Zustand wieder her; ein Speicherstand ohne dieses Feld beginnt ausgeklappt. Wenn Sie den Mauszeiger über ein Cameo bewegen, werden der Tooltip-farbige Ein-Pixel-Umriss und der gleiche Name/Kosten-Tooltip wie beim rechten Cameo gezeichnet.

Ohne Ares liest Phobos seine eigenen Kopien von `SidebarPCX`, `Money.Amount` und `SW.UseAITargeting`: Ein `SidebarPCX=`-Bild ersetzt das SHP-Cameo, ein negativer `Money.Amount` dunkelt das Cameo ab und verweigert es, und `SW.UseAITargeting=yes` lässt einen Klick in die manuelle Zielauswahl eintreten. Wenn das Spiel Ares spielt ([Ares](ares.md)), behalten diese drei Felder die Ares-Reads, und eine Superwaffe mit `SW.UseAITargeting=yes`, deren `SW.AITargeting.Constraints` fehlschlagen, wird abgedunkelt und lässt sich nicht starten – links und, sobald sie feuern kann, auch rechts.

Die linke Seitenleiste wird in nativen Bildschirmpixeln angezeigt, sodass die Seitenleistengröße des Clients sie nicht skaliert oder in der Größe ändert. Auf der Seite mit den Tastatureinstellungen wird `FireTacticalSW1..10` nur während `SuperWeaponSidebarKeysEnabled=yes` und der Umschaltbefehl nur während `ToggleSuperWeaponSidebarKeyEnabled=yes` aufgeführt.

Die beiden `[GlobalControls]`-Schalter kommen aus den geschichteten Regeln jedes Szenarios, nicht einmalig aus `RULESMD.INI`: VERA liest Regeln pro Szenario, Modus und Karte, sodass eine Karte oder ein Modus sie wie jeden anderen Regelschlüssel setzen kann. Das ist VERAs Regelschichtung, kein Verhaltensunterschied der Seitenleiste.

Quelle: `SWSidebarClass::AddButton`/`AddColumn`/`SortButtons` (`src/Ext/Sidebar/SWSidebar/SWSidebarClass.cpp`), `SWColumnClass::Draw`/`AddButton`/`SetHeight` (`src/Ext/Sidebar/SWSidebar/SWColumnClass.cpp`), `SWButtonClass::Draw`/`Action`/`LaunchSuper` (`src/Ext/Sidebar/SWSidebar/SWButtonClass.cpp`), `ToggleSWButtonClass::{Draw,Action,UpdatePosition,SwitchSidebar}`, das `[Sidebar]` liest ein `src/Phobos.INI.cpp`, `RulesExt`/`SWTypeExt` Haupttext und `src/Commands/FireTacticalSW.h`.

## Wo VERA20K es besitzt

- `rules/phobos_sw_sidebar.rs` — `uimd.ini`, globale Schalter und Seitengrafiknamen.
- `rules/superweapon_type.rs` – Erlaubnis pro Typ, Hauslisten, Bedeutung, `SW.ShowCameo` und Phobos' eigene `SidebarPCX`/`Money.Amount`/`SW.UseAITargeting`-Kopien ohne Ares.
- `ui/sw_sidebar.rs` — `AddColumn` Kapazität und `SortButtons` Geometrie.
- `app/presentation/sw_sidebar.rs` – Mitgliedschaft, Befehl, Umschaltstatus, Zeichnungsstatus pro Frame und Treffertests.
- `app/presentation/sw_sidebar_build.rs` und `render/sw_sidebar_art.rs` – der PCX-Atlas und seine Zeichenebenen.
- `app/input/sw_sidebar.rs` und `app/input/dispatch.rs` – Zeigereingabe und die Positions-/Umschaltbefehle.

## Originalprojekt und Autoren

Phobos‘ „Exclusive SuperWeapon Sidebar“ wird **NetsuNegi** und **CrimRecya** in Phobos‘ `CREDITS.md` zugeschrieben. VERA20K implementiert das Verhalten in Rust und lädt oder verteilt die Phobos-DLL nicht.
