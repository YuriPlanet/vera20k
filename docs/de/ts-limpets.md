---
layout: default
title: "Tiberische Sonnenschnecken"
lang: de
---

# Tiberische Sonnenschnecken <a id="tiberian-sun-limpets"></a>

[English](../ts-limpets.md) · [简体中文](../zh-CN/ts-limpets.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Die Napfschneckendrohne von Firestorm wird in einer Mine eingesetzt, die sich an dem ersten vorbeifahrenden feindlichen Fahrzeug festklammert: Das Fahrzeug wird langsamer und sein Angreifer sieht, was er sieht, bis ein Heiler oder ein Servicedepot die Napfschnecke abnimmt. Yuri's Revenge hat den Code und seine Schlüssel fallen gelassen. VERA liest sie wie Firestorm 2.0. Sie werden von keiner Einzelhandels-INI festgelegt, sodass Standardspiele wie zuvor ablaufen.

```ini
; RULESMD.INI (or a map), Firestorm's own values
[LIMPY]                  ; a warhead
LimpetFactor=35          ; nonzero: every shot with this warhead is a limpet
Verses=0%,100%,100%,100%,100%

[LimpetBullet]           ; a projectile
Inviso=yes
AV=yes                   ; its weapon looks for vehicles only

[LIMP]
Damage=1
Range=2
Projectile=LimpetBullet
Warhead=LIMPY
Report=LIMPBOM1

[DLIMPET]                ; a building
Primary=LIMP
IsLimpetMine=yes
UndeploysInto=LIMPET

[LIMPET]                 ; a vehicle
DeploysInto=DLIMPET
IsLimpetDrone=yes
```

- Ein Schuss, dessen Sprengkopf einen Wert ungleich Null von `LimpetFactor=` auf eine Einheit, einen Infanteristen, ein Flugzeug oder ein Gebäude hat, feuert nichts ab. Das Haus des Schützen wird zu den Napfschnecken des Ziels hinzugefügt, das `Report=` der Waffe wird ohne Position abgespielt und der Schütze wird gelöscht: kein Tod, keine Explosion, Trümmer oder Tötungsgutschrift. Wenn dieses Haus bereits eine Napfschnecke auf dem Ziel hat, hat der Schuss keine Wirkung und der Schütze versucht es beim nächsten Schuss erneut.
- `LimpetFactor=` wird als Zahl gelesen und in Richtung Null gekürzt, sodass `35` 35 und `35%` (0,35) 0 ist, ein gewöhnlicher Wert.
- Die Geschwindigkeit eines Napffahrzeugs ist `Speed=` mal `(100 - LimpetFactor) / 100`, gekürzt; Bei mehreren Napfschnecken zählt der letzte Faktor. Infanterie, Flugzeuge und Gebäude behalten ihre Geschwindigkeit. Ein negativer Faktor beschleunigt das Fahrzeug, wie in Firestorm. Oberhalb von 100 stoppt das Fahrzeug: Firestorm wickelt die Zahl um und treibt sie mit absurder Geschwindigkeit voran.
- Jeder Spieler, dessen Haus einen Gegenstand berührt, sieht, was dieser Gegenstand sieht. Ihre Verbündeten tun das nicht, es sei denn, sie haben es auch hinkt.
- Jede Heilung (negativer Schaden) oder die Reparatur eines Servicedepots entfernt jede Napfschnecke, selbst bei voller Gesundheit. Durch das Bereitstellen oder Aufheben der Bereitstellung werden die Napfschnecken auf das neue Objekt übertragen.
- Ein Servicedepot nimmt ein beschädigtes Fahrzeug bei voller Gesundheit genauso auf wie ein beschädigtes, wie es bei Firestorm der Fall ist: Wenn es zu einem geschäftigen Depot geschickt wird, wartet es darauf, bis es an der Reihe ist, und ein Depot, mit dem es bereits in Kontakt steht, weist es nicht ab. Ein Reparaturfahrzeug kann wie in Firestorm nur für ein beschädigtes Fahrzeug bestellt werden.
- `AV=yes` lässt die Zielsuche der Waffe nur nach Fahrzeugen suchen.
- Ein Fahrzeug kann in die Zelle einer Napfschneckenmine fahren, und ein Spieler kann einer Mine keinen Angriffsbefehl geben: Sie wählt ihre eigenen Ziele aus.
- Ein `IsLimpetDrone=yes` Fahrzeug zeichnet seinen Körper als Zehn-Frame-Schleife, einen Frame für jeden Spiel-Frame, egal in welche Richtung es zeigt, und zeichnet keinen Turm.

Beweise für Feuersturm 2.0: `TechnoClass::Fire_At` `0x006301A0` (der Arm `0x006301EB..0x0063032A`); `UnitClass::Get_Max_Speed` `0x00659710` und seine Leser, die die vt+0x38C-Leser von gamemd sind (`FootClass::GetCurrentSpeed` `0x004DB1C3`, die Antriebsbremse `0x004B10AC`, der Bedrohungswert der Basisverteidigung `0x004D985F`); `TechnoClass::Look` `0x00638160` (`0x0063829A..0x006382B8`); `TechnoClass::Take_Damage` `0x006325A0` (`0x006326E1`); `TechnoClass::Receive_Message` RADIO_REPAIR (`0x0062ABE1`); die Depotzulassung, `BuildingClass::Receive_Message` (`0x00426B4A`) und `UnitClass::Assign_Destination` (`0x00657EA5`), und der Klicktest des Reparaturfahrzeugs in `UnitClass::What_Action` (`0x00656127`); `UnitClass::Unlimbo` (`0x0064F83D`), `UnitClass::AI` (`0x0064E205`) und die SHP-Auslosung der Einheit (`0x00652F2D`) für die Drohne; `UnitClass::Try_To_Deploy` (`0x00650D9E`) und `BuildingClass::Mission_Deconstruction` (`0x004309E1`); `UnitClass::Can_Enter_Cell` (`0x0065570A`); `BuildingClass::What_Action` (`0x0042ECC6`, `0x0042EF65`); `WeaponTypeClass::Allowable_Threat` `0x00681150`; die Leser `WarheadTypeClass::Read_INI` `0x0066EE30`, `BulletTypeClass::Read_INI` (`0x00448027`), `BuildingTypeClass::Read_INI` `0x00440A40` und `UnitTypeClass::Read_INI` `0x0065BBA0`. Code: `sim::limpet`.

Wie VERA es abbildet:

- Firestorm behält ein Bit pro Haus, das über 32 Häuser hinausgeht; VERA behält die Häuser.
- Firestorm hat eine Karte, die des lokalen Spielers. VERA gibt der Karte jedes Spielers den Blick auf das, was das Haus dieses Spielers geschmuggelt hat, und nimmt den Blick zurück, wenn sich die Napfschnecke löst.
- Ein Deploy oder ein Undeploy trägt die Napfschnecken, bevor das neue Objekt erscheint, sodass seine erste Enthüllung den Napfschneckenspieler bereits enthält. Feuersturm kopiert sie unmittelbar danach und dieser Spieler sieht das neue Objekt ab der nächsten Sichtaktualisierung durch.
- Der Napfschneckenarm läuft nach GameMDs eigenem ersten Test in FireAt, sodass ein Ziel in der Schwebe keine Napfschnecke erwischt. Kein gewöhnlicher Befehl feuert auf einen.

Nicht portiert:

- Triggerereignis 55, das Firestorm auslöst, wenn sich eine Napfschnecke an einem Objekt mit einer Markierung festsetzt. Das Event 55 von Yuris Rache ist ein anderes Event, daher wird der Auslöser einer Tiberian Sun-Karte darauf nicht ausgelöst.
- Das Limpeted-Auswahl-Cue. Firestorm fügt 8 zum Auswahlrahmen eines Limpet-Fahrzeugs hinzu (3 für ein Fahrzeug, `0x0062C3D3..0x0062C409`), und diese Form ist SELECT.SHP (geladen bei `0x005879D0`), nicht PIPBRD.SHP, was Tiberian Sun nicht hat. Firestorms SELECT.SHP hat 16 Frames, Tiberian Suns 8: die gleichen vier Bracketgrößen wiederholt. Außerdem wird das Auswahlfeld eines Napfschneckengebäudes in der Farbe 5 gezeichnet, wo andere 15 verwenden (`0x0062B122..0x0062B14B`, `0x0062BED0`). gamemd lädt kein SELECT.SHP und zeichnet kein Gebäudeauswahlfeld; Sein Gesundheitsbalken nimmt PIPBRD.SHP-Rahmen 0 für ein Fahrzeug und 1 für Infanterie (`DrawHealthBar` `0x006F693F`, `0x006F68AB`) an, ohne Napfschnecken-Begriff. Keiner der Hinweise hat etwas, auf dem er landen kann, daher sieht ein Napfsteinobjekt wie jedes andere aus.
- Ein EMP auf einer Napfschneckenmine. Firestorm gibt ihm einen eigenen Ruf (`0x0042AA70`) anstelle der EMP-Deaktivierung; VERA behandelt es wie jedes andere Gebäude.
- Der Reparaturcursor über einem Gebäude mit Napfschnecke bei voller Gesundheit, was Feuersturm zulässt (`TechnoClass::Can_Repair` `0x006321D0`). Bei der Reparatur eines Gebäudes wurde nie eine Napfschnecke entfernt.
- Infanterie geht nur dann durch die Zelle einer Mine, wenn GameMD es ihnen erlaubt: Der Sprung von Firestorm befindet sich allein im Zellentest des Fahrzeugs und sein Infanterietest wurde nicht gelesen.
