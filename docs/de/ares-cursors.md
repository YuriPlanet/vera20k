---
layout: default
title: "Ares-Mauszeiger"
lang: de
---

# Ares-Mauszeiger <a id="ares-mouse-cursors"></a>

[English](../ares-cursors.md) · [简体中文](../zh-CN/ares-cursors.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Während Ares in einem Spiel spielt (`RuleSet::ares`), zieht jeder Build den Software-Cursor durch die Ares `[MouseCursors]`-Liste und lässt Typen die Cursor ihrer Aktionen benennen. Die Superwaffen-Cursor sind Superwaffencode und folgen den Ares-Superwaffen (`RuleSet::ares_form`, wie die Regeln gelesen wurden). Nur Regeln, die auf die Ares-Art gelesen werden, enthalten die Zeilen der Liste und die `Cursor.*`-Tasten, sodass ein Spiel, dessen Regeln auf die Standardart gelesen wurden, die Standardeinstellungen der Liste zeichnet. Bei einem Spiel ohne Schalter bleiben die kompilierte Cursortabelle (`0x0082D028`) und ihre Aktionsschalter (`DisplayClass::SetCursorFromAction @ 0x004AAE90`) erhalten.

```ini
[MouseCursors]                          ; rulesmd.ini, every Rules pass
Spin=100,8,2,-1,-1,center,middle        ; Frame,Count,Interval,MiniFrame,MiniCount,HotX,HotY
Move=Spin                               ; a name copies that entry's cursor

[MTNK]                                  ; TechnoType
Cursor.Move=Spin                        ; also NoMove, Enter, NoEnter, Deploy, NoDeploy
Cursor.NoMove=none                      ; none stores -1

[GAPILE]                                ; BuildingType
Cursor.Spy=Enter                        ; a spy's infiltration cursor

[105mm]                                 ; WeaponType
Cursor.Attack=Attack
Cursor.AttackOutOfRange=AttackOutOfRange

[SpyPlaneSpecial]                       ; SuperWeaponType with an Ares handler
Cursor=SpyPlane                         ; handler default; constructor Attack
NoCursor=Disallowed                     ; over a cell it may not fire at
```

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_mouse_cursor.rs`: die Liste (`MouseCursorTypes`). Die Standardeinstellungen (`InitDefaults @ 10007130`) sind die 86 Vanilla-Reihen unter Ares‘ Namen, sechs davon animiert zuerst durch `YR_GameInit_Pre @ 1005D7F0` (Hook `0x52BA78`: ParaDrop, Chronosphere, IronCurtain, Detonate, `0x36`, IvanBomb), dann Tote, EngineerDamage, TogglePower, NoTogglePower, InfantryHeal, UnitRepair, TakeVehicle, Sabotage und RepairTrench (`0x56..0x5E`). Jeder Regeldurchlauf hängt seine neuen Schlüssel an und liest jeden Eintrag in Listenreihenfolge (`LoadBeforeTypeData @ 1002AEF0`, `MouseCursorTypeEntry::LoadFromINI @ 100075B0`) vor den Typkörpern desselben Durchlaufs. Die Typschlüssel verwenden `detail::read<MouseCursorType> @ 1000FB50` (TechnoTypeExt `1003DFB0`, BuildingTypeExt `1000DD40`, WeaponTypeExt `10055520`, SWTypeExt `10033370` mit den Initialize-Standardwerten der Handler). Die Liste bleibt bei den Regelregistern: gespeichert, bei einem destruktiven Reset neu erstellt.
- `render/cursor_atlas_ares.rs`: Der Übereinstimmungscursor wird aus der Liste erstellt (Hooks `0x5BDC8C`, `0x5BDADF`, `0x5BDDC8`, `0x5BDE64`, `0x5BDBC4`, `0x5BDC1B`, `0x5BDB90`): Jeder Aktiencursor zeichnet den Eintrag seiner Zeile, sodass die Neudefinition eines Vanilla-Namens ihn ändert; Das Radar zeichnet das Mini-Set eines Eintrags oder sein Haupt-Set, wenn es keines hat.
- `app/input/ares_cursor.rs`: die Override-Tabelle pro Abfrage (`Actions::CursorOverrides`, zurückgesetzt wie `0x5BDDC0`), geschrieben dort, wo der What_Action-Port antwortet: `Cursor.Move`/`NoMove` und die schwebenden Technos `Cursor.Enter`/`NoEnter` (`0x6FFEC0`, `0x700600`), die sich selbst bereitstellenden Cursor (`0x7000CD`, der Bunker einer verbunkerten Einheit bei `0x7400F0`), die Waffe `Cursor.Attack` (`0x70055D`, `0x700AA8`) und, für eine Einzelauswahl außerhalb der Reichweite, `Cursor.AttackOutOfRange` (`0x4AB35A`); Cursor.Spy oder Sabotage für eine Infiltration (`0x51EE6B`), TakeVehicle für eine Entführung (`0x51E7BF`), RepairTrench über Trümmern (`0x51E635`) und EngineerDamage (`0x51E5E1`). `DisplayClass_SetAction_CustomCursor @ 10057F10` zeichnet dann nach der Shroud-Neuzuordnung die Überschreibung der Aktion oder ihren Tabellencursor. Eine gehandhabte Superwaffe zeigt `Cursor` oder `NoCursor` (`SWTypeExt::WhatAction @ 10033EB0`), auf der taktischen Karte und auf dem Radar (`0x653B3A`).
- `app/input/radar.rs`: Eine überschriebene Aktion bleibt nur dann auf dem Radar, wenn ihr Cursor Radarrahmen aufweist (`0x653CA6`); andere behalten die Lagerbestandstabelle. Über einem Techno behält das Radar also auch Repair (Grinder, Depot) und NoEnter bei, deren `Cursor.Enter`/`NoEnter` Standardeinstellungen Radarrahmen haben, und eine bewaffnete Chronosphäre lässt keine Radaraktion zu, ob Auswahl oder nicht.

Die TogglePower- und NoTogglePower-Aktionen des Power-Modus (`0x69281E`, `0x4ABFBE`) sind in [ares-commands.md](ares-commands.md).

Die Auswahl des Cursors dient nur der Darstellung: Kein Simulationsstatus, RNG-Zeichnung oder Hash liest die Liste oder die Überschreibungen.

## Nicht abgedeckt <a id="not-covered"></a>

- `DisplayClass_ChooseAction_CanSell` (`0x6929FC`) wird mit dem Einheitenverkauf ([ares-reverse-engineering.md](ares-reverse-engineering.md)) portiert.
- `FootClass_ActionOnObject_Allow` (`0x4D7524`) lässt die Ares-Superwaffenaktionen nur einen Fußklick erreichen; VERAs Radar lässt einen NoCursor-Klick fallen, anstatt ihn auszulösen. `0x4AB366`, `0x4AB44A` und `0x5BDD9F` sind 0.A-Hooks 3.0 werden nicht mehr installiert.
- Infanterieheilung und Einheitenreparatur (`0x5A`/`0x5B`): Die Heilarme (`0x51E710`, `0x73FDBD`) platzieren sie über einem organischen oder Infanterieziel und über jedem anderen (`unit_repair_feedback`); Die Heilung eines Infanteristen zeigt den Cursor direkt an.
- Ein Cursor von -1 (`none`) oder außerhalb der Liste Fehler in Ares; VERA behält den Aktiencursor. Ein Null-Count, durch den Ares dividiert, zeichnet einen Frame.
- Überschreibt die What_Action eines anderen ausgewählten Objekts im selben Frame und wird nicht reproduziert; Nur die Antwort des besten Objekts schreibt sie. Ein Angriff, auf den ein Klassenarm ohne die Techno-Sprosse antwortet, dauert immer noch `Cursor.Attack`.
- Nicht portierte Aktienumleitungen (ParaDrop, IronCurtain, ForceShield, PsychicReveal) behalten den Aktien-Superwaffen-Cursor; UnitDelivery und die anderen behandelten Typen zeigen jetzt ihr `Cursor`.
