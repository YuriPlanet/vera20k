---
layout: default
title: "SHP baut Geschütztürme"
lang: de
---

# SHP baut Geschütztürme <a id="shp-building-turrets"></a>

[English](../ini-shp-turret-anims.md) · [简体中文](../zh-CN/ini-shp-turret-anims.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Gebäudeturm ist ein Voxelmodell, wenn sein Typ `TurretAnimIsVoxel=yes` festlegt. Ohne diesen Schlüssel benennt `TurretAnim=` eine gewöhnliche Animation mit 32 gegenüberliegenden Frames, die im Animationsslot 9 des Gebäudes gezeigt wird. Dies ist das ursprüngliche Verhalten von `gamemd`; Kein Einzelhandelsgebäude nutzt es, daher erreichen es nur Mods und Karten.

```ini
[SOMEBASE]                    ; rules: a BuildingType
Turret=yes
TurretAnim=SOMETUR            ; a name from [Animations]
TurretAnimDamaged=SOMETURD    ; optional; the normal name when left out
TurretAnimX=0                 ; pixel offsets from the building's draw origin
TurretAnimY=0
TurretAnimZAdjust=-15
TurretAnimYSort=0
```

All dies ist dem Abschnitt über die Gebäudeordnung zu entnehmen. `TurretAnim` in der Grafikdatei wird nicht gelesen. Ein Name, der nicht in `[Animations]` aufgeführt ist oder dessen SHP kein Archiv besitzt, verlässt das Gebäude ohne Turmbild.

## Rahmenreihenfolge <a id="frame-order"></a>

Die Animation wird nicht abgespielt. In jedem Rahmen schreibt das Gebäude den Rahmen für seine Überschrift hinein und stoppt seinen Rahmenschritt. Mit `bucket` der 32-stufigen Überschrift (0 = Norden, 8 = Osten, 16 = Süden, 24 = Westen):

```
frame = (28 - bucket) & 31
```

Bild 0 zeigt also nach Nordwesten (gerade nach oben auf dem Bildschirm) und der Ring verläuft gegen den Uhrzeigersinn: 28 ist Norden, 20 Osten, 12 Süden, 4 Westen. Schattenrahmen folgen, sofern das SHP vorhanden ist, den 32 gegenüberliegenden Rahmen.

## Native Websites <a id="native-sites"></a>

- `BuildingTypeClass::ReadINI` `0x00464450..0x00464647` liest die Schlüssel aus der Regel-INI.
- Grand_Opening `0x00446580..0x004466D5` erstellt die Slot-9-Animation, wenn ein Gebäude zum ersten Mal geöffnet wird, für ein Gebäude, das einen Turm hat und nicht `TurretAnimIsVoxel` ist.
- Der Frame stammt aus der Tabelle bei `0x007F4890`, geschrieben bei `0x004466BE` (Grand_Opening), `0x0045127F` (jeder Frame) und `0x0044FE10` (Kartenladen).

In VERA20K ist die Zeile `rules::art_data::building_turret_anim_config`, die Öffnung ist `Simulation::open_turret_anim` und das Schreiben des Rahmens ist `Simulation::aim_building_turret_anim`.

## Nicht erledigt <a id="not-done"></a>

- `TurretAnimGarrisoned=` wird nicht gelesen; Ein Garnisonsgebäude behält seine normale Turmanimation.
- Der Map-Load-Schreibvorgang ist kein separater Schritt. Beim Schreiben in jedem Frame wird derselbe Frame auf den ersten Spielframe gesetzt.
