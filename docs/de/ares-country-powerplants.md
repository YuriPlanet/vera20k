---
layout: default
title: "KI-Kraftwerke im Ares-Land"
lang: de
---

# KI-Kraftwerke im Ares-Land

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Ares ersetzt die Art und Weise, wie ein Computerhaus das Kraftwerk auswählt, das es in seinen Basisplan einfügt, wenn ihm der Strom ausgeht, und `[Country] AI.PowerPlants=` listet die Kandidaten dieses Hauses auf. Jeder Build tut dies in einem Spiel, das `ares.mix` ([Ares](ares.md)) ausliefert; Andere Spiele behalten die Originalauswahl.

| Schlüssel | Auflösung |
| --- | --- |
| `AI.PowerPlants=` | `HouseTypeExt::GetPowerplants @ 0x1001BD20` antwortet mit der Liste des Landes, solange sie nicht leer ist, sonst mit den `[General]`-Kraftwerken der Seite: Seite 0 `GDIPowerPlant=`, Seite 1 `NodRegularPower=`, dann `NodAdvancedPower=`, Seite 2 `ThirdPowerPlant=`, keine für eine spätere Seite. Der gemeinsame Länderleser `0x1001C5D0` liest sie in jedem Durchlauf (`0x1001C60C`), direkt nach der einmaligen `ParentCountry=`-Kopie (`0x1001BDC0`), sodass die eigene Liste eines Kindes die geerbte ersetzt und eine Karte sie setzen kann. |

Der Verbraucher ist der Power-Splice von `AI_Choose_Building`: Die installierte DLL patcht sechs Bytes bei `0x4FE782` (Rumpf `0x1001DDC0`) für jedes Haus, einschließlich des Original-Side-Index-Zweigs. Der Ersatz behält die Kandidaten, die Ares CanBuild (`0x10021B00`) mit 1 beantwortet und deren Voraussetzungen das Haus besitzt (`0x10021CA0`), zieht `Randomizer(0, count-1)` einmal auf Szenario+`0x218` und verbindet diesen Eintrag; bei einem Überlebenden nimmt die Auslosung nichts aus dem Stream. Wenn keiner überlebt, wird der erste Kandidat gespleißt und „Fall back to the first one“ protokolliert. Die Auswahl verschiebt den RNG-Stream des Simulators, sodass die Liste den Status-Hash unter `ares-country-powerplants-v1` eingibt.

Bei den Retail-Daten legt kein Land den Schlüssel fest, also verbindet ein sowjetisches Computerhaus, das ein Battle Lab besitzt (NANRCTs `Prerequisite=NATECH,NACNST`), nach dem Zufallsprinzip einen Kernreaktor oder einen Tesla-Reaktor, während Original Gamemd immer NAPOWR verbindet.

## Verbraucher

- `sim::ai_base_building::power_plant_to_splice`: Nach den Original-Short-Power-Gates (`0x4FE74D..0x4FE77C`) fragt es `RuleSet::ares_power_plants` nach den Kandidaten und filtert sie durch `production::can_build` und `production::owns_prerequisites`, dann zieht es oder fällt wie oben zurück.

## Reste

- Ein Haus ohne Kandidaten (eine Seite nach 2 oder nicht gesetzte `[General]` Pflanzen) ist von Natur aus ein schwerwiegender Fehler (`0x1001DEF6`); VERA verbindet nichts.
- Die Debug-Protokollzeile des Fallbacks wird nicht geschrieben.
