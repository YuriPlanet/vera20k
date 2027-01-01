---
layout: default
title: "Optionales Phobos-FiringForceScatter für Flugzeuge"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos-FiringForceScatter für Flugzeuge

Nach der ersten Salve eines Flugzeugs erhalten die dafür infrage kommenden
Bodeneinheiten auf dem Zielfeld den Befehl, sich zu zerstreuen. Das gilt auch
für Folgeschüsse und Schüsse im Tiefflug. Mit Phobos lässt sich dieses
Verhalten für einzelne Flugzeugtypen oder für alle Flugzeuge abschalten.
Standardmäßig bleibt es aktiviert.

```ini
[General]                              ; rulesmd.ini
AircraftFiringForceScatter=yes         ; Standard für Flugzeuge ohne eigenen Schlüssel

[AircraftType]                         ; rulesmd.ini oder die Typdaten der Karte
FiringForceScatter=no                  ; dieses Flugzeug streut die Zelle nicht mehr
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[General] AircraftFiringForceScatter` | `yes` | Standard für jeden AircraftType ohne eigenen Schlüssel |
| `[AircraftType] FiringForceScatter` | Wert aus `[General]` | `no` überspringt das erzwungene Streuen der Zelle nach den Schüssen dieses Flugzeugs |

Der eigene Wert eines AircraftType gewinnt gegen den globalen Wert; fehlt der
Schlüssel, erbt der Typ den globalen. Der Schlüssel wird nur aus
`[AircraftType]` gelesen; dieselbe Schreibweise bei einem Bodentyp wird
ignoriert und schaltet Phobos nicht ein. `[General] Phobos=no` hält das
Originalverhalten, auch wenn beide Schlüssel `no` verlangen.

Die Angriffsmission ruft `CellClass::Scatter_Objects @ 0x00481670` auf der
getroffenen Zelle nach dem Burst in State 4, nach dem Folgeschuss in State 5
und nach jedem Schuss der Strafe- und letzten Bomben-States auf, stets mit der
`Location` des Flugzeugs als Quelle und gesetztem force-Flag. Phobos patcht sechs Stellen um diese Aufrufe
(`0x0041847E`, `0x004186DD`, `0x0041882C`, `0x0041893B`, `0x00418A4A`,
`0x00418B46`) mit `AircraftClass_MissionAttack_ScatterCell1/2`; sie kehren
hinter die Aufrufe zurück, wenn
`AircraftTypeExt::FiringForceScatter.Get(RulesExt::Global()->
AircraftFiringForceScatter)` false ist. VERA liest dieselbe Kette aus Typ und
Global in `rules::phobos_firing_force_scatter`; bei false lässt
der Angriff in `combat::aircraft_release` die Zelle unberührt.

Der Schalter steuert nur das Streuen, das ein Flugzeugangriff auf seiner
Zielzelle erzwingt. Streuen durch Schaden, Platzierung, Gebäudeverkauf oder
andere Quellen bleibt unverändert; der Angriff feuert weiterhin, verbraucht
Munition und läuft durch dieselben Missionszustände.

## Welche Einheiten der Zelle ausweichen

Ein Flugzeugangriff, ein langsamer Schuss eines Infanteristen (etwa eine
Granate) und ein überrollendes Fahrzeug vor der Einfahrt bitten eine Zelle um
das Ausweichen, ohne es zu erzwingen. Im Original bewegt eine einzige
Elite-Einheit dann alle in der Zelle. Mit Phobos entscheidet jede Einheit für
sich (`CellClass_ScatterContent_Scatter`, Hook `0x00481778`): Wer auf seinem
Rang die Fähigkeit `SCATTER` hat, weicht aus; die übrigen Einheiten eines
menschlichen Spielers nur mit `[CombatDamage] PlayerScatter=yes`, die eines
Computers nur, wenn dessen IQ `[IQ] Scatter=` erreicht. Auch eine
Elite-Einheit ohne `SCATTER` bleibt stehen. Aufrufe, die es erzwingen, etwa
das Räumen einer Fabrikausfahrt, bewegen weiterhin jede Einheit.
