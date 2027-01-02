---
layout: default
title: "Optionale Phobos-Timer-Blinkfarbe"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Timer-Blinkfarbe

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Erweiterung ist in jedem Build enthalten und wird aus den Spieldaten über den Phobos-Schalter aktiviert. Sie wählt die Farbe, in der ein Superwaffen-Timer nach dem Ende seines Countdowns blinkt.

Wenn sich die konfigurierte Farbe vom nativen dritten Eintrag unterscheidet, verwendet VERA sie auch für den Szenario-Timer und die Blackout-Countdowns. gamemd übergibt diesen beiden Zeilen keinen Blinkzustand, und Phobos' `PrintTimerOnTactical_BlinkColor`-Hook ersetzt nur die Farbe eines bereits vorhandenen Blinks; Retail-Daten und Phobos lassen sie daher statisch. Das ist eine VERA-Erweiterung: Mit Retail-Daten, `none`, dem nativen dritten Eintrag oder ausgeschaltetem Phobos-Schalter bleiben beide Zeilen statisch, genau wie gamemd sie zeichnet.

```ini
[AudioVisual]                  ; rulesmd.ini
TimerBlinkColorScheme=LightGrey ; a name from [Colors]
```

Der Wert ist ein `[Colors]`-Eintragsname, der wie `ColorScheme::FindIndex` ohne Berücksichtigung der Groß-/Kleinschreibung abgeglichen wird. Der Standardwert ist Laufzeitschema 5, der dritte in `[Colors]` aufgeführte Eintrag: Laufzeitschema `R` adressiert `[Colors]` Eintrag `R / 2`.

| Wert | Wirkung |
| --- | --- |
| ein Name in `[Colors]` | die blinkende Zeit wird in der Farbe dieses Eintrags gedruckt |
| abwesend, leer oder ein Name, über den kein Eintrag | verfügt die Wahl der vorherigen Ebene, sonst der dritte Eintrag |
| `none` or `<none>` | Schema -1 (siehe Residuen) |

Jede Regelebene löst den Namen beim Lesen anhand der bisher geladenen `[Colors]`-Einträge auf, einschließlich der eigenen dieser Ebene. Eine spätere Ebene, die keinen Eintrag benennt, behält die frühere Auswahl bei.

## Wo VERA20K es besitzt

- `rules/native_processing.rs`: Jeder Regeldurchlauf liest den Schlüssel, wo Phobos's `RulesExt::ExtData::LoadBeforeTypeData` dies tut (Hook `0x679A15`, nachdem `RulesClass::Process` den `[Colors]` dieses Durchgangs gelesen hat), über den gemeinsamen `ValueableIdx<ColorScheme>`-Leser (`IniSection::read_ares_color_scheme_index`, 2048-Byte-Puffer) und die `[Colors]`-Suche des Durchgangs. Der Lesezugriff läuft in `phobos_switch::phobos_read`, sodass ein Schlüssel in einer Ebene selbst eine Phobos-Eingabe ist.
- `rules/ruleset.rs`: `GeneralRules::timer_blink_color_scheme`, der Laufzeitschemaindex, den diese Durchgänge verlassen.
- `app/presentation/super_timers.rs`: `blink_rgb` gibt den Eintrag `R / 2` anstelle des nativen `BLINK_SCHEME` (`PrintTimerOnTactical_BlinkColor`, `0x6D4CD9`) aus, wenn `RuleSet::phobos()` sagt, dass Phobos spielt. `TimerBlinkKey` gibt dem Szenario-Timer und jedem Blackout-Timer einen eigenen Blink, und `step_countdown` startet ihn beim ersten `00:00`-Bild.

## Kompatibilitätshinweise

- `none` speichert Schema -1, das Phobos dann als `ColorScheme::Array[-1]` liest, Speicher vor dem Array. VERA20K druckt stattdessen den nativen dritten Eintrag, wie es bei einem Eintrag nach dem 256. der Fall ist.
- Ist der Phobos-Schalter aus, behält jeder Build bedingungslos den nativen dritten Eintrag. Retail-Daten enthalten kein `TimerBlinkColorScheme=`; ein Retail-Spiel druckt daher weiterhin den nativen Eintrag.
- Die Farbe ist die Grundfarbe des Eintrags H,S,V bis `HSV_To_RGB`, genau wie `Fancy_Text_Print_Wide` den Text eines Hauses druckt. Die doppelten Laufzeitschemapaare teilen sich ein H, S, V, sodass jede Hälfte eines Eintrags dieselbe Farbe druckt.
