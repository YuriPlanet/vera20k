---
layout: default
title: "Anpassen, ob ein Flugzeug ein Frachtflugzeug ist"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Anpassen, ob ein Flugzeug ein Frachtflugzeug ist

Im Original entscheidet `AircraftClass` beim Betreten der Karte (`UnLimbo`) über
`IsALoaner` (`TechnoClass +0x3D4`, in VERA `MissionOnly`). Das Flag wird gesetzt,
wenn das Flugzeug nicht auswählbar ist, nicht landen kann oder die aktuelle
Primärwaffe `Camera=yes` hat; andernfalls bleibt es klar.

Phobos erlaubt es einem AircraftType, das Flag direkt zu setzen. Ohne den
Schlüssel bleibt die Originalentscheidung erhalten.

```ini
[AircraftType]                 ; rulesmd.ini oder Typdaten der Karte
IsALoaner=yes                  ; yes/no, für Originalverhalten weglassen
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[AircraftType] IsALoaner` | nicht gesetzt (Original) | Wert, den das Flugzeug bei UnLimbo in `IsALoaner` schreibt |

`IsALoaner=yes` setzt das Flag auch bei einem auswählbaren, landbaren Flugzeug
ohne Camera-Waffe. `IsALoaner=no` löscht es auch dann, wenn die
Originalbedingungen es setzen würden. Der Schlüssel wird nur aus
`[AircraftType]` gelesen; ein gleichnamiger Schlüssel an einem Bodentyp wird
ignoriert und aktiviert Phobos nicht. `[General] Phobos=no` erzwingt das
Originalverhalten.

Bei `0x4143A8` liest `AircraftClass::UnLimbo` `Selectable` an `Type +0x230`,
`Landable` an `Type +0xE0A` und prüft GetWeapon(0) sowie das `Camera`-Byte der
Waffe an `+0x147`. Der Zweig `0x4143EB` schreibt
`byte ptr [esi + 0x3D4] = 1`; `0x4143F2` überspringt diesen Schreibvorgang.
Phobos' Hook `AircraftClass_UnLimbo_CargoPlane` schreibt den vorgegebenen Wert
und springt nach `0x4143F2`, sodass der Rest von UnLimbo weiterläuft. In VERA
besitzt `GameEntity::retain_aircraft_unlimbo_control` dieselbe Entscheidung;
`MissionOnly::set` erhält auch die ausdrückliche Antwort `no`.
