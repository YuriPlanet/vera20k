---
layout: default
title: "Eigentümerwechsel der Funkverbindung eines Gebäudes"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Eigentümerwechsel der Funkverbindung eines Gebäudes

Im Original sendet der Funkkontakt-Block von `BuildingClass::ChangeOwner`
(`0x00448559..0x004486C8`) jedem verbundenen Objekt `NEED_TO_MOVE` (`0x13`).
Antwortet es mit `ROGER` (`1`) und hat das Gebäude `WeaponsFactory=yes` oder
steht das Objekt an seiner Dockkoordinate, wechselt es mit dem Gebäude den
Eigentümer; andere Kontakte erhalten `RUN_AWAY` (`0x17`) und `OVER_OUT` (`3`).
Das umfasst Flugzeuge auf einem Luftstützpunkt, ein noch in der Kriegsfabrik
stehendes Produkt, ein Fahrzeug auf einer Reparaturwerft, ein Schiff im
Hafen und eine Einheit in einem Gebäude mit `Armory=yes`.

Phobos ergänzt einen globalen Schalter und eine typweise Übersteuerung:

```ini
[General]
BuildingRadioLink.SyncOwner=true  ; Boolean, Standard true

[BuildingType]
BuildingRadioLink.SyncOwner=      ; Boolean, Standard aus [General]
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[General] BuildingRadioLink.SyncOwner` | `true` | Ob ein Gebäude beim Eigentümerwechsel seine Funkkontakte mitnimmt |
| `[BuildingType] BuildingRadioLink.SyncOwner` | erbt `[General]` | Übersteuerung je Gebäudetyp |

`true` behält das originale Mitnehmen. Bei `false` springt der Hook bei
`0x4485DB` nach einer `ROGER`-Antwort zu `0x4486C8`: Dieser Kontakt wird
weder mitgenommen noch weggeschickt, und die Schleife fährt mit dem nächsten
Kontakt fort. Kontakte ohne `ROGER`-Antwort sowie Nicht-`Foot`-Objekte werden
über den nativen Null-Ziel-Pfad (`0x4485AA` → `0x65A970`) weggeschickt; dieser
löst auf den ersten Kontakt-Slot auf und kann bei mehreren Kontakten auch einen
zuvor übersprungenen Kontakt treffen. Das Gebäude wechselt danach allein den
Eigentümer.

Bekannte Nebenwirkungen bei `false`, wie in Phobos: Ändert sich während der
Schiffsreparatur der Hafeneigentümer, kann die Reparaturanimation
weiterlaufen; das reparierte Schiff kann in den `enter`-Zustand wechseln,
während ein Fahrzeug auf einer Reparaturwerft in `sleep` bleibt. Diese
Zustände räumt normalerweise der übersprungene Originalblock auf.

Der BuildingType-Schlüssel wird nur aus einem Gebäudeabschnitt gelesen; ein
gleichnamiger Schlüssel an einem anderen Typ wird ignoriert und aktiviert
Phobos nicht. `<default>` und `none` löschen die typweise Übersteuerung.
`[General] Phobos=no` und die Phobos-Einstellung des Spielers erzwingen das
Originalverhalten.

Native Hook: `BuildingClass_SetOwiningHouse_SyncLinkedOwner` `0x4485DB`
(`SkipGameCode 0x4486C8`).
