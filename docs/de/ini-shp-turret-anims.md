---
layout: default
title: "SHP baut Geschütztürme"
lang: de
---

# SHP baut Geschütztürme

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Ein Gebäudeturm ist ein Voxelmodell, wenn sein Typ `TurretAnimIsVoxel=yes` festlegt. Ohne diesen Schlüssel benennt `TurretAnim=` eine gewöhnliche Animation mit 32 gegenüberliegenden Frames, die im Animationsslot 9 des Gebäudes gezeigt wird. Dies ist das ursprüngliche Verhalten von `gamemd`; kein Retail-Gebäude nutzt es, daher erreichen es nur Mods und Karten.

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

All dies ist dem Abschnitt über die Gebäudeordnung zu entnehmen. `TurretAnim` in der Grafikdatei wird nicht gelesen. Ein Name, der nicht in `[Animations]` aufgeführt ist oder dessen SHP kein Archiv enthält, verlässt das Gebäude ohne Turmbild.

## Frame-Reihenfolge

Ohne Phobos wird die Animation nicht abgespielt. In jedem Frame schreibt das Gebäude den Frame für seine Überschrift hinein und stoppt seinen Frame-Schritt. Mit `bucket` der 32-stufigen Überschrift (0 = Norden, 8 = Osten, 16 = Süden, 24 = Westen):

```
frame = (28 - bucket) & 31
```

Bild 0 zeigt also nach Nordwesten (gerade nach oben auf dem Bildschirm) und der Ring verläuft gegen den Uhrzeigersinn: 28 ist Norden, 20 Osten, 12 Süden, 4 Westen. Schattenrahmen folgen, sofern das SHP vorhanden ist, den 32 gegenüberliegenden Frames.

## Phobos-Frameblöcke

Mit Phobos teilen sechs BuildingType-Schlüssel den Richtungsring in bis zu vier
Animationsblöcke. Das SHP muss die Blöcke in dieser Reihenfolge ablegen, mit 32
Frames pro Richtung und Block:

1. Leerlauf
2. Leerlauf bei Strommangel
3. Feuern
4. Feuern bei Strommangel

```ini
[SOMEBASE]
TurretAnim.IdleFrames=1              ; Leerlaufframes pro Richtung; Standard 1
TurretAnim.LowPowerIdleFrames=0      ; Standard 0
TurretAnim.FiringFrames=0            ; Standard 0
TurretAnim.LowPowerFiringFrames=0    ; Standard 0
TurretAnim.IdleRate=1                ; Spielframes zwischen Leerlaufframes; Standard 1
TurretAnim.FiringRate=1              ; Spielframes zwischen Feuerframes; Standard 1
```

Ein Block mit null Frames belegt keine Frames und wird übersprungen.
`LowPowerIdleFrames=0` fällt auf den normalen Leerlaufblock zurück;
`FiringFrames=0` bedeutet, dass ein Angriff bei voller Leistung keinen
Feuerblock startet. Für den Frame-Index einer Richtung (`(28 - bucket) & 31`,
wie oben) und die Framezahl des gewählten Blocks gilt:

```
frame = block_start + facing * frames_in_block + block_frame
```

Die Blockanfänge summieren sich: Leerlauf bei 0, Strommangel-Leerlauf nach
`32 * IdleFrames`, Feuern nach `32 * (IdleFrames + LowPowerIdleFrames)` und
Feuern bei Strommangel nach allen drei vorherigen Blöcken. Der Leerlaufblock
läuft nur bei mehr als einem Frame weiter; der Feuerblock läuft bei jedem
Rate-Tick weiter. Raten unter eins werden als ein Spielframe behandelt.

Feuern beginnt, wenn das Gebäude angreift und die Waffe die Feuerprüfung
erreicht, vor dem nativen `FireAt`-Aufruf. Auch eine durch den
Verzögerungsfeuer-Timer blockierte Waffe läuft durch die Feuerframes; wird
`FiringFrames` auf die Verzögerung gesetzt, entsteht eine Vorfeuer-Animation.
Der Feuerblock kehrt nach seinem letzten Frame zum Leerlauf zurück.

Strommangel bedeutet, dass das Stuff-Flag des Gebäudes aus ist oder das Gebäude
offline ist. Ein laufender Feuerblock verwendet bei Strommangel
`LowPowerFiringFrames`; ist dieser Block null, fällt er auf den
Strommangel-Leerlaufblock zurück, und bei dessen Null auf den normalen
Leerlaufblock.

## Native Stellen

- `BuildingTypeClass::ReadINI` `0x00464450..0x00464647` liest die
  Stock-Schlüssel `TurretAnim`, `TurretAnimDamaged`, `TurretAnimX`,
  `TurretAnimY`, `TurretAnimZAdjust`, `TurretAnimYSort` und
  `TurretAnimIsVoxel` aus der Regel-INI.
- Phobos `BuildingTypeExt::ExtData::LoadFromINIFile` liest die sechs
  `TurretAnim.*`-Block- und Raten-Schlüssel.
- Grand_Opening `0x00446580..0x004466D5` erstellt die Slot-9-Animation beim ersten Öffnen eines Gebäudes, für ein Gebäude, das einen Turm hat und nicht `TurretAnimIsVoxel` ist.
- Der Frame stammt aus der Tabelle bei `0x007F4890`, geschrieben bei `0x004466BE` (Grand_Opening), `0x0045127F` (jeder Frame) und `0x0044FE10` (Kartenladen).
- Mit Phobos übergibt `0x00451242` das Schreiben jedes Frames an `BuildingExt::GetTurretFrame`; `0x0044B6C7` startet den Feuerblock direkt vor `FireAt` bei `0x0044B6D0`.

In VERA20K ist die Zeile `rules::art_data::building_turret_anim_config`, das
Öffnen `sim::building_art::open_turret_anim`, das Frame-Schreiben
`sim::building_art::aim_building_turret_anim` und der Feuerstart
`sim::building_art::begin_building_turret_anim_firing`. Die sechs
Phobos-Felder liegen auf `rules::object_type::ObjectType`.

## Nicht erledigt

- `TurretAnimGarrisoned=` wird nicht gelesen; ein Garnisonsgebäude behält seine normale Turmanimation.
- Der Map-Load-Schreibvorgang ist kein separater Schritt. Beim Schreiben in jedem Frame wird derselbe Frame auf den ersten Spielframe gesetzt.
- Phobos speichert die Turmanimationsphase. VERA hält sie als Zeichen-Cache außerhalb
  des Speicherlayouts; ein Spielstand, der während eines Feuerblocks geladen wird,
  beginnt wieder beim Leerlaufblock. Auslöser: Speichern und Laden mitten im Feuern;
  Wirkung: der Feuerzyklus startet neu; keine Spielregel liest diesen Zustand.
