---
layout: default
title: "Optionale Bewegungsgeschwindigkeit für Phobos"
lang: de
---

# Optionale Bewegungsgeschwindigkeit für Phobos <a id="optional-phobos-prone-movement-speed"></a>

[English](../phobos-prone-speed.md) · [简体中文](../zh-CN/phobos-prone-speed.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um die beiden fest codierten Liegendgeschwindigkeitsmultiplikatoren in `InfantryClass::GetMovementSpeed` durch konfigurierbare zu ersetzen.

```ini
[General]                     ; rulesmd.ini
ProneSpeed.Crawls=            ; double, default 0.67
ProneSpeed.NoCrawls=          ; double, default 1.5

[INFANTRYTYPE]                ; an [InfantryTypes] entry
ProneSpeed=                   ; double, default: the [General] value Crawls= selects
```

Die globalen Schlüssel wählen den Multiplikator anhand des `Crawls=` Art-Flags des Typs aus; Der InfantryType-Schlüssel überschreibt beide, sofern vorhanden.

## Native Seite <a id="native-site"></a>

`InfantryClass::GetMovementSpeed @ 0x00521D80` liest das Prone-Byte (`InfantryClass+0x6DB`, `0x00521D8A`) und verzweigt dann auf das `Crawls=`-Byte des Typs (`Type+0xEBD`, `0x00521D9A`):

| Zweig | Einzelhandelsarithmetik | Nativer Bereich |
| --- | --- | --- |
| `Crawls=yes` | `speed - speed / 3` | `0x00521DA4..0x00521DBB` |
| `Crawls=no` | `speed + speed / 2` | `0x00521DBC..0x00521DC3` |

Der `InfantryClass_CurrentSpeed_ProneSpeed`-Hook von Phobos (`0x00521D94`, sechs Bytes, `src/Ext/Techno/Hooks.cpp`) ersetzt den gelesenen Typ

```cpp
pTypeExt->ProneSpeed.Get(pType->Crawls ? RulesExt::Global()->ProneSpeed_Crawls
                                       : RulesExt::Global()->ProneSpeed_NoCrawls)
```

und gibt `static_cast<int>(static_cast<double>(currentSpeed) * multiplier)` über den gemeinsamen Epilog bei `0x00521DC5` zurück. Das Produkt ist ein einfaches IEEE-Doppel, das gegen Null gekürzt ist. Der Standardwert von 1,5 entspricht bei jeder Geschwindigkeit dem Einzelhandelswert `speed + speed / 2`, aber 0,67 ist **nicht** `speed - speed / 3`: Bei zehn Leptonen bewegt sich ein kriechender Mann 6 hier und 7 da, und bei einem Lepton 0 statt 1.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` – `GeneralRules::prone_speed_crawls` / `prone_speed_no_crawls` und `RuleSet::prone_speed_for`, wodurch zuerst der Typwert und dann der durch das Flag ausgewählte globale Wert aufgelöst wird.
- `rules/object_type.rs` — `ObjectType::prone_speed`, nur für `[InfantryTypes]`-Abschnitte lesbar, ebenso wie `InfantryTypeExt`.
- `sim/infantry.rs` – `apply_prone_speed` nimmt den aufgelösten Multiplikator; `None` behält die Einzelhandels-Ganzzahl Byte für Byte bei.
- `sim/movement/walk_step.rs` – wendet es dort an, wo der Fußschritt bezahlt wird, und `sim/movement/movement_tick.rs` löst es einmal pro liegendem Infanteristen aus demselben `is_prone_for_damage` Tor auf, das das Kriech-Byte verwendet.

## Reste <a id="residuals"></a>

- Der Multiplikator wird angewendet, wenn VERA20K einen Fußschritt auszahlt, nicht innerhalb eines einzelnen nativen `GetMovementSpeed` Ports; Jeder Verbraucher, der nach der Schrittgeschwindigkeit eines liegenden Infanteristen fragt, sieht den konfigurierten Wert, aber ein Anrufer, der die Geschwindigkeit des Typs liest, ohne zu gehen, sieht dies nicht.
- Nicht positive Geschwindigkeiten kehren unverändert zurück, wobei der bestehende Einzelhandelsarmschutz beibehalten wird; der Haken selbst würde sie vervielfachen.
- Geschwindigkeiten sind ganze Leptonen, wie es die native `int` aktuelle Geschwindigkeit ist.
