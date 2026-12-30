---
layout: default
title: "Ein BuildingType als Fahrzeug behandeln"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Ein BuildingType als Fahrzeug behandeln

Im Original liefert die `BuildingTypeClass`-Virtualmethode an Vtable `+0x80`
(über `0x00457620` zu `BuildingTypeClass__Is1x1WithUndeploy @ 0x00465D40`,
YRpp `IsVehicle`, in VERA `is_1x1_with_undeploy`) nur dann true, wenn der Typ
`UndeploysInto` besitzt und sein Foundation 1x1 ist. Phobos erlaubt einem
BuildingType, diese Antwort direkt zu wählen.

```ini
[BuildingType]                 ; rulesmd.ini oder Typdaten der Karte
ConsideredVehicle=yes          ; yes/no, für Originalverhalten weglassen
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[BuildingType] ConsideredVehicle` | nicht gesetzt (Original) | Antwort der nativen `IsVehicle`-Virtualmethode |

`ConsideredVehicle=yes` lässt auch einen Typ ohne 1x1-Foundation oder ohne
`UndeploysInto` als Fahrzeug zählen. `ConsideredVehicle=no` nimmt einem
ursprünglichen 1x1-`UndeploysInto`-Typ diese Eigenschaft. Der Schlüssel wird
nur aus `[BuildingType]` gelesen; ein gleichnamiger Schlüssel an einem
VehicleType wird ignoriert und aktiviert Phobos nicht. `[General] Phobos=no`
erzwingt die Originalantwort.

Diese Antwort speist jede native `IsVehicle`-Verwendung: Angriffswarnungen
für die Basis, Bandauswahl, Einheitenzählung und Zielklassifizierung. Phobos
löscht außerdem das Announce-Argument von `BuildingClass::ChangeOwner`, wenn
die Virtualmethode true liefert (`BuildingClass_SetOwningHouse_Wrapper`,
Vtable `0x7E4290`); die Eroberung eines so behandelten Gebäudes erzeugt daher
weder eine Radaranfrage noch ein Eroberungs-EVA-Ereignis.

Bei `0x00465D40` überschreibt Phobos `BuildingTypeClass_IsVehicle` mit einem
Sechs-Byte-Hook und gibt den vorgegebenen Wert vor den ursprünglichen
`UndeploysInto`- (`+0x408`) und Foundation-Prüfungen zurück. In VERA besitzt
`is_1x1_with_undeploy` diese Antwort; `ConsideredVehicle` wird nur für
`ObjectCategory::Building` und bei aktivem Phobos-Schalter gelesen.

## Ein Gebäude wechselt den Besitzer

Derselbe Wrapper behebt drei Fehler an eroberten Gebäuden. Dafür gibt es keinen
Schlüssel: Alles gilt, sobald Phobos an ist.

- Bei einem Gebäude mit `Powered=yes` laufen die Animationen weiter. Das Original
  hält sie bei der Übergabe an und setzt sie erst fort, wenn der Strom aus- und
  wieder angeht; eine eroberte Radarschüssel oder ein Psi-Sensor steht also
  still. Phobos beendet den Besitzerwechsel mit `0x004549B0`: Hat der neue
  Besitzer Strom für das Gebäude, laufen sie an, sonst halten sie an. Auch ein
  Gebäude mit `PoweredSpecial=yes` durchläuft das.
- Derselbe Aufruf zählt ein erobertes Roboterkontrollzentrum (`PowersUnit=`)
  sofort für den neuen Besitzer, wenn er Strom dafür hat. Seine abgeschalteten
  Roboterpanzer laufen wieder an, und EVA meldet es. Das Original zählt das
  Zentrum erst, wenn der Strom aus- und wieder angeht.
- Ein Gebäude, das im Aufbau erobert wird, spielt seinen Aufbau zu Ende. Das
  Original eröffnet es sofort. Phobos lässt den Eröffnungsaufruf bei
  `0x00448CEF` aus und verwirft die vom Besitzerwechsel eingereihte Mission und
  den eingereihten Gebäudezustand (`0x0044939F`).

VERA20K hält alles in `sim/world/sim_house_ownership.rs`.
