---
layout: default
title: "Optionale Bewegungsgeschwindigkeit für Phobos"
lang: de
---

# Optionale Bewegungsgeschwindigkeit für Phobos

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Die Phobos-Schlüssel `[General] ProneSpeed.Crawls=` und `ProneSpeed.NoCrawls=` ersetzen die beiden hartcodierten Liegendgeschwindigkeitsmultiplikatoren in `InfantryClass::GetMovementSpeed` durch konfigurierbare; `[InfantryTypes] ProneSpeed=` überschreibt beide für einen Typ. Jeder Build liest die Schlüssel; ist der Phobos-Schalter aus (`[General] Phobos=no`, der Retail-Standard), antwortet `RuleSet::prone_speed_for` mit `None` und die ursprünglichen Ganzzahlzweige laufen unverändert.

```ini
[General]                     ; rulesmd.ini
Phobos=yes                    ; schaltet die Schlüssel frei
ProneSpeed.Crawls=            ; double, default 0.67
ProneSpeed.NoCrawls=          ; double, default 1.5

[INFANTRYTYPE]                ; an [InfantryTypes] entry
ProneSpeed=                   ; double, default: the [General] value Crawls= selects
```

Die globalen Schlüssel wählen den Multiplikator anhand des `Crawls=` Art-Flags des Typs aus; der InfantryType-Schlüssel überschreibt beide, sofern vorhanden. Jeder dieser Schlüssel ist eine Phobos-Eingabe und schaltet die Erweiterung für sich ein, während `[General] Phobos=no` sie unabhängig von den Schlüsseln ausgeschaltet hält.

## Gehtempo

Mit eingeschaltetem Phobos erreicht eine gehende Einheit jeden Punkt ihres Wegs mit ihrer eigenen Geschwindigkeit, ohne dass ein Schlüssel nötig ist. Das Original setzt sie dorthin, sobald sie bis auf 16 Leptonen heran ist (15 beim Mech-Locomotor). Das überspringt das Ende jeder Zelle und spart ein Bild. Gewöhnliche Infanterie (`Speed=4`) braucht deshalb geradeaus über offenes Gelände etwa 4 % länger. Einheiten, die mehr als 16 Leptonen je Bild zurücklegen, etwa Hunde und Terrordrohnen, behalten ihr Tempo ungefähr bei (`WalkLocomotionClass_ProcessMoving_SlowdownDistance`, Hook `0x0075BD70`; `MechLocomotionClass_ProcessMoving_SlowdownDistance`, Hook `0x005B11DD`).

## Native Seite

`InfantryClass::GetMovementSpeed @ 0x00521D80` liest das Prone-Byte (`InfantryClass+0x6DB`, `0x00521D8A`) und verzweigt dann auf das `Crawls=`-Byte des Typs (`Type+0xEBD`, `0x00521D9A`):

| Zweig | Retail-Arithmetik | Nativer Bereich |
| --- | --- | --- |
| `Crawls=yes` | `speed - speed / 3` | `0x00521DA4..0x00521DBB` |
| `Crawls=no` | `speed + speed / 2` | `0x00521DBC..0x00521DC3` |

Der `InfantryClass_CurrentSpeed_ProneSpeed`-Hook von Phobos (`0x00521D94`, sechs Bytes, `src/Ext/Techno/Hooks.cpp`) ersetzt den gelesenen Typ

```cpp
pTypeExt->ProneSpeed.Get(pType->Crawls ? RulesExt::Global()->ProneSpeed_Crawls
                                       : RulesExt::Global()->ProneSpeed_NoCrawls)
```

und gibt `static_cast<int>(static_cast<double>(currentSpeed) * multiplier)` über den gemeinsamen Epilog bei `0x00521DC5` zurück. Das Produkt ist ein einfaches IEEE-Doppel, das gegen Null gekürzt ist. Der Standardwert 1,5 entspricht bei jeder Geschwindigkeit dem Retail-`speed + speed / 2`, aber 0,67 ist **nicht** `speed - speed / 3`: Bei zehn Leptonen bewegt sich ein kriechender Mann 6 hier und 7 dort und bei einem Lepton 0 statt 1.

## Wo VERA20K es besitzt

- `rules/ruleset/general.rs` — `GeneralRules::prone_speed_crawls` / `prone_speed_no_crawls`, Standard 0,67 / 1,5, gelesen mit dem Phobos-Double-Reader.
- `rules/ruleset/country_side.rs` — `RuleSet::prone_speed_for`, das bei ausgeschaltetem Phobos `None` liefert und sonst zuerst den Typwert und dann den durch das Flag ausgewählten globalen Wert auflöst.
- `rules/object_type.rs` — `ObjectType::prone_speed`, nur für `[InfantryTypes]` Abschnitte lesbar, ebenso wie `InfantryTypeExt`.
- `sim/infantry.rs` — `apply_prone_speed` nimmt den aufgelösten Multiplikator; `None` behält die Retail-Ganzzahl Byte für Byte bei.
- `sim/movement/walk_step.rs` — wendet es dort an, wo der Fußschritt bezahlt wird; `sim/movement/movement_tick.rs` / `sim/movement/parallel_pass.rs` lösen es einmal pro liegendem Infanteristen aus demselben `is_prone_for_damage` Tor auf, das das Kriech-Byte verwendet.

## Kompatibilitätshinweise

- Der Multiplikator wird angewendet, wenn VERA20K einen Fußschritt auszahlt, nicht innerhalb eines einzelnen nativen `GetMovementSpeed` Ports; jeder Verbraucher, der nach der Schrittgeschwindigkeit eines liegenden Infanteristen fragt, sieht den konfigurierten Wert, aber ein Aufrufer, der die Geschwindigkeit des Typs liest, ohne zu gehen, sieht dies nicht.
- Nicht positive Geschwindigkeiten kehren unverändert zurück, wobei der bestehende Retail-Armschutz beibehalten wird; der Haken selbst würde sie vervielfachen.
- Geschwindigkeiten sind ganze Leptonen, wie es die native aktuelle Geschwindigkeit von `int` ist.
- Ein Spiel ohne Schalter liest die beiden globalen Werte trotzdem in `GeneralRules`; in Retail-Daten fehlt jeder solche Schlüssel, sodass nichts Phobos einschaltet.
