---
layout: default
title: "Zielerfassungs-Verzögerungen und Verteilung des ersten Scans"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Zielerfassungs-Verzögerungen und Verteilung des ersten Scans

Das Originalspiel startet den passiven Scan jedes Technos mit einem von zwei
globalen Werten neu, die von der Mission abhängen. Phobos erlaubt einer Mod, den
Wert je Seite — Spieler oder KI — und je TechnoType zu setzen, und den ersten
Scan einer Massenplatzierung über 15 Frames zu verteilen, damit nicht alle im
selben Tick scannen.

```ini
[General]
NormalTargetingDelay=27              ; Original-Schlüssel, Rückfallwert
GuardAreaTargetingDelay=36           ; Original-Schlüssel, Rückfallwert im Area Guard
AINormalTargetingDelay=              ; nullable Ganzzahl, erbt NormalTargetingDelay
PlayerNormalTargetingDelay=          ; nullable Ganzzahl, erbt NormalTargetingDelay
AIGuardAreaTargetingDelay=           ; nullable Ganzzahl, erbt GuardAreaTargetingDelay
PlayerGuardAreaTargetingDelay=       ; nullable Ganzzahl, erbt GuardAreaTargetingDelay
AIAttackMoveTargetingDelay=          ; nullable Ganzzahl, erbt NormalTargetingDelay
PlayerAttackMoveTargetingDelay=      ; nullable Ganzzahl, erbt NormalTargetingDelay
DistributeTargetingFrame=no          ; Boolean, Standard no
DistributeTargetingFrame.AIOnly=yes  ; Boolean, Standard yes

[TechnoType]
AINormalTargetingDelay=              ; nullable Ganzzahl, überschreibt [General]
PlayerNormalTargetingDelay=          ; nullable Ganzzahl, überschreibt [General]
AIGuardAreaTargetingDelay=           ; nullable Ganzzahl, überschreibt [General]
PlayerGuardAreaTargetingDelay=       ; nullable Ganzzahl, überschreibt [General]
AIAttackMoveTargetingDelay=          ; nullable Ganzzahl, überschreibt [General]
PlayerAttackMoveTargetingDelay=      ; nullable Ganzzahl, überschreibt [General]
DistributeTargetingFrame=            ; nullable Boolean, überschreibt [General]
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[General] AINormalTargetingDelay` | `NormalTargetingDelay` | Verzögerung eines KI-Technos in jeder anderen Mission |
| `[General] PlayerNormalTargetingDelay` | `NormalTargetingDelay` | Dasselbe für einen menschlichen Besitzer |
| `[General] AIGuardAreaTargetingDelay` | `GuardAreaTargetingDelay` | Dasselbe im Area Guard |
| `[General] PlayerGuardAreaTargetingDelay` | `GuardAreaTargetingDelay` | Area Guard für einen menschlichen Besitzer |
| `[General] AIAttackMoveTargetingDelay` | `NormalTargetingDelay` | Dasselbe für einen KI-Angriffsbeweger |
| `[General] PlayerAttackMoveTargetingDelay` | `NormalTargetingDelay` | Dasselbe für einen menschlichen Angriffsbeweger |
| `[General] DistributeTargetingFrame` | `no` | Verteilt den ersten Scan eines neuen Technos über `45 + 0..=15` Frames |
| `[General] DistributeTargetingFrame.AIOnly` | `yes` | Verteilt nur für Technos in KI-Besitz |
| `[TechnoType] ...TargetingDelay` | ungesetzt | Der Wert des Typs, sonst `[General]` |
| `[TechnoType] DistributeTargetingFrame` | ungesetzt | Der Schalter des Typs, sonst `[General]` |

Ein ungesetzter Schlüssel ist nicht `0`: die `RandomRanged(0, 2)`-Ziehung des
Originals wird weiterhin addiert, `0` lässt also nur den Jitter übrig. Die
Reihenfolge ist Angriffsbewegung, dann Area Guard, dann alles andere; die Seite
kommt aus `HouseClass::IsControlledByHuman @ 0x0050B730`.

## Der ersetzte Pfad

`TechnoClass::Retaliate_And_Scan @ 0x00709820` zieht `RandomRanged(0, 2)` und
addiert in `0x0070982E..0x007098B6` `Rules+0xE08` (`NormalTargetingDelay`) oder
`Rules+0xE04` (`GuardAreaTargetingDelay`), dann armt es den Timer. Phobos'
Hook `TechnoClass_TargetAndEstimateDamage_TargetingDelay` bei `0x70982C` setzt
bei `0x70989C` fort und ersetzt den addierten Wert durch den ersten gesetzten
aus Typ-Schlüssel, `[General]`-Schlüssel und Originalwert
(`src/Ext/Techno/Hooks.Targeting.cpp:12`). Jitter und der Stempel auf `+0x4FC`
bleiben original.

Der Techno-Konstruktor armt den Timer eines neuen Technos auf 45 Frames
(`0x006F2C33`/`0x006F2C39`); Phobos' `TechnoClass_Init`-Hook (`0x006F42F7`)
setzt ihn neu. `TechnoExt::InitializeState` zieht `RandomRanged(0, 15)` und
setzt den Timer bei aktivem globalen oder Typ-Schalter und nicht-menschlichem
Besitzer unter `.AIOnly` auf `45 + RandomFactor`
(`src/Ext/Techno/Hooks.cpp:261`, `282-328`). Die Ziehung erfolgt für jedes
initialisierte Techno, ob genutzt oder nicht.

## Zuständigkeit in VERA20K

- `rules/targeting_delay.rs`: die sechs Schlüssel, der `[General]`-Block mit
  seinen zwei Schaltern und die Typ-Überschreibungen, gelesen als nullable Werte.
- `rules/ruleset/general.rs`: der gelesene Block und die Auswahl
  (`GeneralRules::targeting_delay`) mit dem Originalwert als Rückfall.
- `rules/object_type/reader.rs`: die TechnoType-Schlüssel und die Überschreibung.
- `sim/world/techno_ai/target_scan.rs`: `resolved_targeting_delay` ist der eine
  Auflöser für den laufenden Scan (`WorldScan::targeting_delay`) und den
  Planungsabschluss (`commit_empty_passive_scan`).
- `sim/world/world_spawn/construction.rs`: `install_techno_components` armt den
  ersten Timer über `distribute_targeting_frame_extra`, den Pfad von
  Laufzeit-Spawn und kartenautoriertem Spawn.
- `rules/ruleset/config_hash.rs`: der Digest-Teil `phobos-targeting-delay-v1`,
  nur bei gesetzten Schlüsseln, sodass ein Phobos-Spiel ohne sie seinen Digest
  behält.

## Restabweichungen

- Phobos zieht den Faktor `RandomRanged(0, 15)` für jedes Techno, das es
  initialisiert, unabhängig davon, ob `DistributeTargetingFrame` aktiv ist oder
  das Techno erfasst; VERA zieht ihn nur für ein Techno, das die Funktion
  tatsächlich verteilt — mit `DistributeTargetingFrame.AIOnly` also nur für
  KI-Einheiten. In jedem Spiel mit aktivem Phobos können spätere, unabhängige
  Ziehungen daher von Phobos abweichen; ohne Phobos behalten beide den
  ursprünglichen Zufallsstrom.
- Die Verteilung gilt für jede Techno-Kategorie des Konstruktionspfads,
  einschließlich Gebäuden, wie `TechnoClass_Init`.
- `DistributeTargetingFrame` entscheidet beim Spawn anhand des
  Menschlich-Flags; ein erobertes Techno behält seinen Timer, wie im Original.
