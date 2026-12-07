---
layout: default
title: "NPatch-Korrekturen: Bewegung und Kontrolle"
lang: de
---

# NPatch-Korrekturen: Bewegung und Kontrolle

Teil der NPExt-Fehlerbehebungs-Ketten; siehe [NPatch-Funktionen und NPExt-Korrekturen](npatch-features.md).

## Bewegung, Absturz, Ausstieg, Garnison und Lebenszyklus

- #2934 (NPExt-Eintrag 4): Das Ende der `MakeInfantry=`-Animation (`AnimClass::AI @ 0x00423AC0`, abgelehnter-Unlimbo-Zweig `0x00424B23`) gibt die fehlgeschlagene Erzeugung frei, statt sie im Limbo zu lassen. Nativ allokierte ein Genetischer Mutator über einer besetzten Zelle bei jedem abgeschlossenen Frame einen neuen Rohling und zerstörte den abgelehnten nie — unbegrenztes Objektwachstum, solange die Zelle blockiert blieb. Die Animation setzt ihre Stufe weiterhin zurück und versucht es erneut.
- #2956 (NPExt-Eintrag 19, Teile 1–3): Eine vom Magnetron gehobene Einheit bewegt sich nicht selbst — gehaltene Fortbewegung spielt keine Bewegungsklänge, fliegt mit ihrer gewöhnlichen `Speed=` statt der höheren `JumpjetSpeed=` des Typs, und ein Abwurf spielt weder die Absturzstimme noch den Absturzklang. Native ließ den eigenen Fuß-Bewegungsklang-Schwanz des Opfers über die gehaltene Jumpjet-Route laufen (`FootClass::AI @ 0x004DA530`), dessen Überspringen auch die Main-RNG-Ziehung dieses Schwanzes fallen ließ (`0x004DAACB`), kopierte den Jumpjet-Block bei `0x54AD5C` und setzte die Absturzverriegelung der Abwurfkante (`0x004DEBD3..0x004DEC5F`). Die Behauptung des Änderungsprotokolls über den Tod gehaltener Flugzeuge ist falsch: Native nimmt die Flugzeug-Todesexplosion (`0x0041661F`), dann `Crash` (`0x00416694`) und den Jumpjet-Abwurf (`0x0054AF33..0x0054AF60`), und VERA fällt bereits so.
- #2967 (NPExt-Eintrag 52): Eine manuelle Garnisonsfreigabe ohne Ringausgang ist unter NPatch ein No-op statt `KillOccupants(NULL)` (`SellBuilding @ 0x004580A9`, Kein-Ausgang-Zweig `0x00458180..0x00458190`), sodass eine eingemauerte Garnison nicht mehr ohne Abschussaufzeichnung verschwindet.
- #2983 (NPExt-Eintrag 69): Die Wasser-`DoAction`-Neuzuordnung (`InfantryClass::Do_Action @ 0x0051D6F0`) bildet Down wie Walk/Stop auf Tread ab, sodass Tanya oder ein SEAL, der befiehlt, sich auf Wasser hinzulegen, die Tread-Pose verwendet statt der nativen Schwimm-/Steh-Inkonsistenz.

## Eroberung, Gedankenkontrolle, Heben und Vergeltung

- #2939 (NPExt-Eintrag 81): Eine C4-Sprengung, ein tödliches erzwungenes Paket bei der aktuellen Gesundheit des Gebäudes (`BuildingClass::Update`), löst weiterhin den NotifyUnderAttack-Alarm des Besitzers vor dem Todesnachspiel aus. Nativer nichttödlicher Trefferantwortblock lief für dieses Paket nie.
- #2977 (NPExt-Eintrag 42): Ein KI-Opfer, das bereits ein Angriffsziel hält, überschreibt seine Mission nicht mehr für jeden akzeptierten Treffer (`ShouldRetaliate`s Zweig für bestehende Ziele, `0x0070884A`). Native wandte diesen Zweig nur auf ein menschliches Haus an, sodass konzentriertes Feuer jeden KI-Verteidiger auf den neuesten Angreifer richtete. Die vom Bericht beschriebene Ladeschleife von Gefechtsfestung/Prismaturm ist dieselbe Neuausrichtung; sie hat keine separate Laufzeitreproduktion.
- #2943 (NPExt-Eintrag 13): Der Absturz eines Helikopters mit `BalloonHover=no` nimmt den DeathWeapon-Zweig, nicht nur den `BalloonHover=yes`-Zweig (Absturzende von `FootClass`); ein abstürzender Helikopter feuert jetzt seine Todeswaffe, ob er ballonartig schwebt oder fällt.
- #2959 (NPExt-Eintrag 58): Wenn der Besitzer eines Kalmars besiegt wird und der Fresser stirbt, wird der `ParalysisTimer` des Wirts zusammen mit der fallengelassenen `Parasite.Victim`-Verknüpfung gelöscht. Native löschte nur die Verknüpfung (`0x004D998C..0x004D99A4`) und ließ das Schiff für immer gelähmt.
- #2962 (NPExt-Eintrag 74, Teile 1 und 2): Stop auf einem hebenden Magnetron gibt das Heben frei (`0x004C75F8`-Schwanz), und eine Welle, die abklingt — bei einem Zielwechsel oder am Ende ihrer Verfolgung —, gibt das Opfer frei, das sie noch hält. Nativer IDLE-Event löschte nur Funk, Ziel und Zielobjekt, sodass der Strahl endete, während das Opfer weiterflog.
- #2973 (NPExt-Eintrag 30): Das Erobern eines Gebäudes löscht jedes Angriffsziel anderer Entitäten, das es noch benennt (Missionsschwanz von `ChangeOwner`, `0x00448CEF`), und eine C4-Platzierung wird abgelehnt, wenn das Ziel bereits mit dem Platzierenden verbündet ist, sodass Tanya oder Boris die Eroberung nicht sprengen können.
- #2974 (NPExt-Eintrag 62): Die Kontrollverknüpfung eines garnisonierten Psychikers folgt der äußersten Transporthülle statt seiner veralteten gespeicherten Position; der Ursprung nutzt die `TechnoClass+0x11C`-Kette.
- #2975 (NPExt-Eintrag 63): Das Auswählen einer Gefechtsfestung oder eines Transporters legt die Kontrollverknüpfungen der darin fahrenden Psychiker offen, über `CaptureManagerClass::DrawLinks`.
- #2976 (NPExt-Eintrag 64): Ein Kontrollring, dessen Besitzer getarnt ist, wird nicht gezeichnet, bis der Besitzer sich enttarnt; die Animation und ihr Zustand bleiben unberührt.
- #2969 (NPExt-Eintrag 68): Die Ingenieur-Eroberung eines gedankenkontrollierten Gebäudes löst die Verknüpfung des alten Kontrolleurs. Natives `TechnoClass::ChangeOwner` löscht nur den ursprünglichen Besitzer +2E0, sodass der `CaptureManager`-Knoten, der +2C0-Kontrolleur, der Ring und der +2CC-Hauskontrolleur überlebten und das Gebäude weiter gegen das Limit des Kontrolleurs zählte. Unter NPatch ruft die gewöhnliche Strukturübergabe zuerst `FreeUnit` auf dem alten Kontrolleur auf und löscht dann +2CC mit dem +2E0-Schreibvorgang; eine Gedankenkontroll-Freigabe behält ihre eigene Reihenfolge.
