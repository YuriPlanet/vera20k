---
layout: default
title: "Optionale Phobos-Laser-Z-Anpassung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Laser-Z-Anpassung

Laser und andere linienförmige Waffeneffekte werden in einer festen Tiefe
relativ zur feuernden Einheit gezeichnet. Phobos fügt einen konfigurierbaren
Z-Versatz für Laserwaffen hinzu, global oder je Waffe, um die Linie im
Tiefenpuffer zu verschieben, ohne ihre gezeichneten Bildschirmkoordinaten zu
ändern.

```ini
[AudioVisual]                       ; rulesmd.ini
LaserZAdjust=40                     ; Leptons, Standard für Waffen ohne Schlüssel

[WeaponType]                        ; rulesmd.ini oder die Typdaten der Karte
LaserZAdjust=-20                    ; eigener Z-Versatz dieser Waffe
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[AudioVisual] LaserZAdjust` | `0` | Z-Versatz in Leptons für jede Waffe ohne eigenen Schlüssel |
| `[WeaponType] LaserZAdjust` | Wert aus `[AudioVisual]` | Z-Versatz in Leptons für den Laser dieser Waffe |

Der eigene Wert einer Waffe gewinnt gegen den globalen; fehlt der Schlüssel,
erbt die Waffe den globalen. `[General] Phobos=no` ignoriert beide Schlüssel.
Der Versatz ist rein visuell und geht nicht in den Mehrspieler-Regel-Digest ein.

Der Lichtsäulen-Strahl des Prismaturms (`support_beam`, der zwischen
verbundenen Prismaturms weitergereichte Strahl) liest den Schlüssel nie; nur
gewöhnliche feuernde Laser und andere linienförmige Waffeneffekte nutzen ihn.
VERA addiert den Versatz auf die Z-Anpassung der Linie und hält ihn aus der
Endpunktberechnung heraus; selbst ein sehr großer oder negativer Wert
verschiebt daher nur die Tiefe und nie die Koordinaten oder Endpunkte des
Lasers (im ursprünglichen Phobos-Zeichenweg gab es bei `0x4BD096` einen Fehler,
bei dem große Werte auch die Koordinaten verschoben).

Phobos patcht `0x6FD3FD` (`Misc/Hooks.LaserDraw.cpp:56-62`), um
`WeaponTypeExt::LaserZAdjust.Get(RulesExt::Global()->LaserZAdjust)` auf
`SpawnLaser`'s ZAdjust zu addieren. VERA liest dieselbe Kette aus Typ und
Global in `rules::weapon_type::WeaponType::laser_z_adjust` und addiert sie in
`sim::combat::laser::create_with_options`.