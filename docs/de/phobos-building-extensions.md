---
layout: default
title: "Phobos-Gebäudeerweiterungen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos-Gebäudeerweiterungen

Jeder Build, auch der Release-Build, enthält diese Phobos-Gebäuderegeln. Findet die Regelverarbeitung einen Phobos-eigenen Schlüssel darunter, aktiviert sie Phobos für das Spiel; `SpyEffect.Custom` ist ein gemeinsamer Ares-Schlüssel und wirkt nur, wenn Phobos bereits aktiv ist. Retail-Daten enthalten keinen davon; Retail-Partien laufen daher wie im Original.

```ini
[RULES]                            ; BuildingType
Adjacent.Allowed=                  ; Liste der Baubereichsgeber; leer erlaubt alle
Adjacent.Disallowed=               ; Liste der zu ignorierenden Baubereichsgeber
Adjacent.Disallowed.Prohibit=no    ; Platzierung in der Nähe eines Disallowed-Gebäudes verbieten
Adjacent.Disallowed.ProhibitDistance=0 ; Zellen; >0 überschreibt Adjacent= für Prohibit
NoBuildAreaOnBuildup=false         ; Geber stellt während des Baus keinen Baubereich bereit
IsDestroyableObstacle=false        ; Destroyer-Bewegungszonen behandeln es wie eine Mauer
EngineerRepairAmount=0             ; 0 = vollständig, >0 Trefferpunkte, <0 Prozent
BuildingRepairedSound=             ; Sound-Eintrag; Rückfall auf [AudioVisual]
PowersUp.Owner=owner               ; none|owner/self|allies/ally|team|enemies/enemy|all
PowersUp.Buildings=                ; Liste der Gebäudetypen, auf die der Aufsatz passt
SpyEffect.Custom=yes               ; aktiviert die Ares/Phobos-Infiltrationslogik
SpyEffect.VictimSuperWeapon=       ; Superwaffe des Opfers am infiltrierten Gebäude
SpyEffect.InfiltratorSuperWeapon=  ; Superwaffe des Spions am infiltrierten Gebäude

[INFANTRY]                         ; InfantryType
EngineerRepairAmount=0             ; 0 = vollständig, >0 Trefferpunkte, <0 Prozent
```

`Adjacent.Allowed` filtert, welche Gebäudetypen als Baubereichsgeber für den platzierten Typ dienen dürfen. `Adjacent.Disallowed` schließt Geber aus (nur desselben Besitzers); mit `Adjacent.Disallowed.Prohibit=yes` verweigert ein passender Geber die Platzierung vollständig. Ist `Adjacent.Disallowed.ProhibitDistance` positiv, wird zuerst mit dieser Entfernung auf verbotene Geber geprüft und danach der normale `Adjacent=`-Ring verwendet. Ein Geber mit `NoBuildAreaOnBuildup=yes` stellt während seiner Bauphase keinen Baubereich bereit.

`IsDestroyableObstacle=yes` macht das Gebäude zu einem mauerartigen Hindernis: Einheiten, die keine Mauern überqueren können, kommen nicht hindurch; Bewegungszonen wie `AmphibiousDestroyer` und `InfantryDestroyer` dürfen durchplanen. Hat die Einheit keine Waffe, die dem Hindernis Schaden zufügen kann, bleibt sie wie bei einer Originalmauer stecken, statt herumzuplanen.

Die Ingenieursreparatur verwendet das kleinere Ergebnis aus Gebäude- und Ingenieur-`EngineerRepairAmount`. Ein positiver Wert repariert höchstens diese Trefferpunkte, ein negativer höchstens diesen Prozentsatz der maximalen Stärke, 0 stellt volle Gesundheit her. `BuildingRepairedSound` überschreibt den globalen Reparatursound für dieses Gebäude; `<none>` schaltet den Reparatursound dieses Gebäudes ausdrücklich stumm.

`PowersUp.Buildings` nimmt eine Liste von Trägergebäudetypen an (das alte `PowersUpBuilding` bleibt gültig); `PowersUp.Owner` steuert, auf welchen Besitzern der Aufsatz installiert werden darf. Bei der Installation wird das Limbo-Aufsatzgebäude verbraucht und sein Typ am Träger hinterlegt; Effekte auf der Trägerseite rechnen mit dem Besitzer des Trägers. Wie in Phobos wird eine Voraussetzung, die nur auf `PowersUp.Buildings` beruht, der Ares-Voraussetzungsprüfung nicht zuverlässig angeboten; verwende stattdessen ein per LimboDelivery geliefertes virtuelles Gebäude.

Wenn Phobos aktiv ist und `SpyEffect.Custom=yes` gilt, löst eine Infiltration sofort `SpyEffect.VictimSuperWeapon` für den Gebäudebesitzer und `SpyEffect.InfiltratorSuperWeapon` für den Spionbesitzer in der Gebäudemitte aus; die Aufladezeiten beider Superwaffen bleiben erhalten. Phobos liest `SpyEffect.Custom` selbst, daher funktioniert die Auslösung mit und ohne aktives Ares: Mit aktivem Ares ersetzt die benutzerdefinierte Ares-Infiltrationslogik die ursprünglichen YR-Spionageeffekte; ohne aktives Ares laufen die ursprünglichen YR-Spionageeffekte weiter und die beiden Superwaffen werden zusätzlich ausgelöst.

## VERA20K-Zuständigkeiten

- `rules/object_type.rs`, `rules/object_type/reader.rs`, `rules/object_type/queries.rs`: Typschlüssel und Soundbindung.
- `rules/building_upgrade.rs`: `PowersUp.Owner` und `PowersUp.Buildings`.
- `sim/production/production_placement.rs`: Nachbarschaft, Verbotsdistanz und Bauphasen-Filter.
- `sim/production/production_repair.rs`: begrenzte Ingenieursreparatur und Gebäudereparatursound.
- `sim/building_upgrades.rs`: Mehrfachträger und Besitzerbeziehungen bei der Installation.
- `map/resolved_terrain.rs`, `map/resolved_terrain/mutation.rs`, `sim/world/lifecycle/placement.rs`: Zonenklassifikation, Pfadveröffentlichung und Zonenreparatur für zerstörbare Hindernisse.
- `sim/superweapon/fire.rs`, `sim/world/world_orders.rs`: Superwaffenstart bei Spionageinfiltration.
- `app/presentation/build_perimeter.rs`, `sim/production/production_placement.rs`: gefilterter Baubereichsumriss.
- `rules/ruleset/loading.rs`, `rules/ruleset/config_hash/later_parts.rs`: Aufräumen bei deaktiviertem Phobos und Digest-Teil `phobos-building-extensions-v1`.
