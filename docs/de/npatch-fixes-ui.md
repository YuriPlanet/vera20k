---
layout: default
title: "NPatch-Korrekturen: Oberfläche und Szenario"
lang: de
---

# NPatch-Korrekturen: Oberfläche und Szenario

Teil der NPExt-Fehlerbehebungs-Ketten; siehe [NPatch-Funktionen und NPExt-Korrekturen](npatch-features.md).

## UI, Darstellung, Audio und Szenariolebensdauer

- #2931 (NPExt-Eintrag 79): Szenariowechsel löschen das Bildschirmwackeln. Nativ ist der Versatz die `+4`/`+8` der globalen Map (`0x0087F7E8`), die nur abklingt, während Kampfeingaben laufen (`0x004F4BB0`), sodass ein Abbruch mitten im Wackeln das nächste Spiel mit übrig gebliebener Kamerabewegung startete.
- #2932 (NPExt-Einträge 82-83): Die Anfangs-Veteranenlisten eines Landes gelten für jede trainierbare Kategorie in der Seitenleiste, und ein Marinentyp übernimmt nie das vom Spion gewährte Veteranenflag der Kriegsfabrik (nur die Anfangs-Veteranen seines Landes).
- #2940 (NPExt-Eintrag 89): Eine bloße Superwaffen-Auswahl wird durch eine Kontrollgruppentaste oder durch die Reparieren-/Verkaufen-Umschalter abgebrochen, passend zu den Modi, die diese Display-Setzer bereits löschen (`0x004AC660`, `0x004AC8C0`, `0x00731205`).
- #2941 (NPExt-Eintrag 95): Ein Tastenloslassen löscht den Zustand der gehaltenen Taste, auch wenn das Pause-Gate die Kante ablehnt, sodass eine gehaltene Scrolltaste die Kamera nach einer Pause oder einem Fokusverlust nicht weiterbewegen kann.
- #2970 (NPExt-Eintrag 73): Ein Gebäude, das die Selling-Mission beginnt, gibt seine Gattling-`Report=`-Schleife sofort frei, statt auf die Limbo-Freigabe der Stufe 2 zu warten (`0x006F6C6B`), sodass eine verkaufte Gatling-Kanone still ist.
- #2979 (NPExt-Eintrag 28): Die Warp-Sprosse der Aktionsbestimmung fängt auch einen noch einwarpenden Akteur über einem Entitätsziel ab. Native beschränkt den Einwarp-Zweig auf Cell-Ziele, sodass ein Chrono-Legionär vor dem Auftauchen zur reinen Waffenreichweiten-Alternative der Angriffssprosse durchfiel und einen Erzwingungs-Angriffscursor über Verbündeten zeigte. Die Sprosse antwortet auf jedes Objektziel während des Einwarpens, Feinde eingeschlossen.
- #2980 (NPExt-Eintrag 45): Der T-Typauswahl-Seedsatz vergrößert nicht mehr den `DeploysInto`/`UndeploysInto`-Gegentyp (`TypeSelect__BuildSeedTypeIDs @ 0x00732D10`, Type+0x404/+0x408), sodass T mit ausgewähltem MCV nur MCVs sammelt, statt auch die Konstruktionswerft zu nehmen, und umgekehrt. Ein Ares-Build folgt `TypeSelectUseDeploy=`.
- #2984 (NPExt-Eintrag 70): Der Klang zum Entfernen der Gedankenkontrolle spielt nur für die beiden Beteiligten — den (ehemaligen) Kontrolleur und den Besitzer, zu dem die Einheit zurückkehrt. Native gab ein schlichtes positionelles VocAt ohne Hausfilter aus, sodass jeder Spieler es hörte.
- #2964 (NPExt-Eintrag 15): Ein `Spawned=yes`-Flugzeug ist nicht auswählbar. Stocks `ObjectClass::CanBeSelected` (0x005F6C30) liest nur `Selectable=`, und seine `TechnoClass::IsControllable`-Ablehnung (0x00700C40) ließ den Typ per Ziehrahmen auswählbar; NPExts ext173-Hook (`0x5F6C5C -> 0xC2D1DB`, `WhatAmI==2`, `[type+0xD54]`) schließt das. Nur NPExt-Builds ändern sich; NPSE 2.0 behält das ursprüngliche Verhalten.
