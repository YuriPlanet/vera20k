---
layout: default
title: "Überlastungslogik anpassen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Überlastungslogik anpassen

Das unveränderte gamemd legt die Ladeschwellen eines `Overpowerable=`-Gebäudes fest: Zwei gehaltene Tesla-Lader umgehen die Abschaltung bei fehlendem Strom, drei schalten auf die Sekundärwaffe um, und ein Lader genügt bei vollem Hausstrom und einem online befindlichen Gebäude. Phobos ersetzt diese Zählungen durch Ladeschichten und lässt einen BuildingType beide Schwellen einstellen.

```ini
[BuildingType]                 ; rulesmd.ini oder Typdaten der Karte
Overpower.KeepOnline=2         ; Schichten, die ohne Strom online halten
Overpower.ChargeWeapon=1       ; Schichten, die auf die Sekundärwaffe schalten

[Warhead]                      ; Sprengkopf der Sekundärwaffe
ElectricAssaultLevel=1         ; von diesem Sprengkopf beigesteuerte Schichten
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `[BuildingType] Overpower.KeepOnline` | 2 | Ladeschichten, die die Stromsperre umgehen; negativ umgeht nie |
| `[BuildingType] Overpower.ChargeWeapon` | 1 | Ladeschichten, die auf die Sekundärwaffe schalten; negativ schaltet nie |
| `[Warhead] ElectricAssaultLevel` | 1 | Schichten des aktuellen Sekundärwaffen-Sprengkopfs jedes gehaltenen Laders |

Ein Lader addiert `ElectricAssaultLevel` des Sprengkopfs seiner aktuellen Sekundärwaffe (`GetWeapon(1)`), nicht eine Schicht pro Infanterist. Das Gebäude schaltet, wenn die Summe `Overpower.KeepOnline + Overpower.ChargeWeapon` erreicht, oder bei vollem Hausstrom, online befindlichem Gebäude und einer Summe von mindestens `Overpower.ChargeWeapon`. `Overpower.ChargeWeapon < 0` unterdrückt das Umschalten vollständig; `Overpower.KeepOnline < 0` lässt das Gebäude unabhängig von seinen Ladern an der Stromsperre scheitern. Ares' `Battery.KeepOnline` behält Vorrang, sodass ein batteriegestützter Typ die Sperre wie bisher umgeht.

Der AI-Durchlauf entfernt einen gehaltenen Lader, dessen Sekundärwaffe fehlt, keinen Sprengkopf hat oder `ElectricAssault=no` trägt; der Stromsperren-Durchlauf liest wie Phobos' Hooks bei `0x4555E4`/`0x45563B` den Level jedes vorhandenen Sekundärwaffen-Sprengkopfs. In VERA besitzt `BuildingCharge::charge_levels` die erste Summe und `operational_charge_levels` die zweite; `tesla_charging::sample_tesla_charge` und `power_system::is_operational_for_output` verbrauchen sie. Der AI-Latch-Hook ist `BuildingClass_AI_UpdateOverpower` bei `0x4400F9`.

`[General] Phobos=no` behält die unveränderten Zählungen und ignoriert die Schlüssel. Ohne `Phobos=`-Hauptschalter aktivieren die Schlüssel selbst Phobos. Retail-Daten ohne diese Schlüssel spielen sich weiterhin genau wie gamemd.
