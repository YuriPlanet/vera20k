---
layout: default
title: "Kettenschaden an Mauern"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Kettenschaden an Mauern

Erreicht eine Mauer die vorletzte Schadensstufe, gibt das Originalspiel den vier
verbundenen Mauern einen festen Schaden von 200. Phobos macht diesen Wert zu einer
Regel, sodass eine Mod den Kettenschaden stärker oder schwächer als den Treffer
auf die Mauer selbst machen kann.

```ini
[CombatDamage]
AdjacentWallDamage=200          ; Ganzzahl, Standard 200
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[CombatDamage] AdjacentWallDamage` | `200` | Schaden, den eine Mauer in der vorletzten Schadensstufe an jede der vier verbundenen Nachbarzellen weitergibt |

`0` verhindert, dass eine Mauer ihre Nachbarn beschädigt, `200` ist das
ursprüngliche Verhalten, und ein Wert bis zur `Strength` eines Nachbarn muss
weiterhin dessen eigene Schadensprobe bestehen, sodass ein kleiner Wert selten
greift.

## Der ersetzte Pfad

`CellClass::DestroyOverlay @ 0x00480CB0` schreibt die nächste Schadensstufe der
Mauer und läuft in der vorletzten Stufe (`DamageLevels - 1`, nur wenn
`DamageLevels` über 2 liegt) bei `0x00480E31..0x00480EAE` die vier
Himmelsrichtungen ab. Jeder Nachbar desselben Overlay-Typs in unversehrter Stufe
erhält die Konstante, die bei `0x00480EA8` auf den Stapel gelegt wird — die
Literalzahl `200`. Der Phobos-Hook `CellClass_DestroyOverlay_AdjacentWallDamage`
ersetzt diesen Push, setzt bei `0x00480EB4` fort und übergibt
`RulesExt::Global()->AdjacentWallDamage` (`Ext/Cell/Hooks.cpp:5`). Die `Strength`
des Nachbarn, seine Schadensprobe und sein Zerstörungspfad bleiben nativ.

Die Kette läuft nur in den vier Himmelsrichtungen, nur für denselben
Overlay-Typ und vor der eigenen Zerstörungsprüfung der Mauer. Eine Mauer, die
durch diesen Treffer fällt, beschädigt ihre Nachbarn also weiterhin zuerst, wie
im Original.

## Zuständigkeit in VERA20K

- `rules/combat_damage.rs`: das Feld, gelesen aus `[CombatDamage]` mit dem
  Phobos-Reader, sodass der Schlüssel Phobos für die Szene aktiviert.
- `rules/ruleset/lookup.rs`: `RuleSet::adjacent_wall_damage()` liefert die
  nativen 200, solange Phobos aus ist; Retail-Daten spielen damit wie das
  Original.
- `sim/overlay_grid.rs`: der Lauf über die Himmelsrichtungen in
  `damage_wall_recursive` nimmt den Wert als Parameter statt der nativen
  Konstante.
- `sim/combat/combat_aoe.rs`, `sim/world/sim_combat_commit.rs` und
  `sim/world/sim_navigation_rebuild.rs`: die drei Produktionsaufrufer.

Solange Phobos an ist, gehört der Wert zur Mehrspieler-Regelprüfsumme; ein Raum
mit abweichenden Werten wird daher abgelehnt, statt mit unterschiedlichen Regeln
zu starten.

## Verhaltenshinweise

- Die Kette hängt weiterhin an den `DamageLevels` der Mauer. Ein Mauertyp mit
  `DamageLevels` von 2 oder weniger erreicht die vorletzte Stufe nie und löst
  deshalb keine Kette aus, unabhängig vom Wert; das ist die native Prüfung.
- Frame und Konnektivität des Nachbarn berechnet der native Aufräumpfad neu,
  nicht dieser Schlüssel.
- Dass eine Einheit eine Mauer nicht weiter beschießt, die durch die Zerstörung
  eines Nachbarn verschwindet, regelt dieselbe Korrektur wie unter
  [Fehler des Originalspiels beheben](original-bug-fixes.md), die auch mit
  Phobos gilt; dieser Schlüssel ändert nur den Schaden eines überlebenden
  Nachbarn.

## Tore

Mit Phobos verbindet sich eine Mauer jedes Typs auch mit einem Tor aus
`[AI] EWGates=` oder `NSGates=`: am West- oder Ostende eines Gebäudes aus
`EWGates=`, am Nord- oder Südende eines aus `NSGates=`. Das Original verbindet
Sandsäcke (`GASAND`) und die alliierte Mauer mit den Toren aus `GDIGateOne=` und
`GDIGateTwo=`, die sowjetische Mauer mit denen aus `NodGateOne=` und
`NodGateTwo=`, und kein anderes Paar. Eine verbundene Mauer zeigt das verbundene
Bild. Beschädigte Sandsäcke, alliierte und sowjetische Mauern am Tor fallen
außerdem nicht mehr allein deshalb, weil ihre anderen Nachbarn fehlen.

Das Platzieren eines gelisteten Tors aktualisiert die Mauern an seinen Enden. Das
Entfernen tut es wie in Phobos nur, wenn auch einer der vier Schlüssel
`GateOne=` und `GateTwo=` das Tor nennt. Sonst behalten sie ihr Bild, bis etwas
anderes sie aktualisiert.

In Yuris Rache nennen beide Listen ein Platzhaltergebäude, dessen eigene Karten
spielen also wie bisher. Alarmstufe Rot 2 listet seine vier Tore auf, die auch
diese vier Schlüssel nennen. Neu sind dort die alliierte Mauer oder Sandsäcke an
einem sowjetischen Tor, die sowjetische Mauer an einem alliierten Tor und die
übrigen Mauertypen, etwa die Zäune der Karten, an jedem Tor.

Die Hooks sind `0x00480552` (die Nachbarprüfung), `0x00441053` und `0x004410E1`
(das Platzieren). VERA20K hält sie in `sim/cell_kernel.rs` und
`sim/world/world_spawn/wall_unlimbo.rs`.
