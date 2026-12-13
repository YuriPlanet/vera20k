---
layout: default
title: "CurleyShuffle je Flugzeugtyp"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---
# CurleyShuffle je Flugzeugtyp

Im Original entscheidet das globale `[General] CurleyShuffle`, ob ein Flugzeug
zwischen den Angriffspässen seine Position ändert. Phobos erlaubt jedem Eintrag
in `[AircraftTypes]`, diese Antwort zu überschreiben; Flugzeuge ohne den
Schlüssel erben den globalen Wert.

```ini
[General]
CurleyShuffle=yes          ; rulesmd.ini, globaler Rückfallwert für jeden Typ

[AircraftType]
CurleyShuffle=no           ; dieser Typ wechselt die Position nicht
```

| Schlüssel | Vorgabe | Wirkung |
| --- | --- | --- |
| `[General] CurleyShuffle` | `false` | Originalverhalten und Rückfallwert für jeden AircraftType |
| `[AircraftType] CurleyShuffle` | Wert aus `[General]` | `yes`/`no` überschreibt die globale Antwort für dieses Flugzeug |

Der Typ-Schlüssel wird nur aus `[AircraftTypes]` gelesen; derselbe Name in einem
VehicleType- oder InfantryType-Abschnitt wird ignoriert und schaltet Phobos
nicht ein. Ein fehlender Schlüssel oder ein Nullable-Löschtoken (`<default>`,
`none`, `<none>`) erbt den globalen Wert. Bei `[General] Phobos=no` bleibt die
globale Antwort auch dann maßgeblich, wenn ein Typ den Schlüssel trägt.

Phobos setzt an den vier globalen Lesestellen von
`AircraftClass::Mission_Attack @ 0x00417FE0` – `0x4183C3`, `0x418671`,
`0x418733` und `0x418782` – Hooks, die
`AircraftTypeExt::CurleyShuffle.Get(RulesClass::Instance->CurleyShuffle)`
lesen. VERA löst dieselbe Kette „Typ vor Global" in
`rules::phobos_aircraft_curley_shuffle` auf und reicht die eine Antwort über
`StrikeFacts::curley_shuffle` an alle Zustandsäste weiter.
