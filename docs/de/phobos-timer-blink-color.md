---
layout: default
title: "Optionale Phobos-Timer-Blinkfarbe"
lang: de
---

# Optionale Phobos-Timer-Blinkfarbe <a id="optional-phobos-timer-blink-colour"></a>

[English](../phobos-timer-blink-color.md) · [简体中文](../zh-CN/phobos-timer-blink-color.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Bauen Sie mit `--features phobos`, um die Farbe auszuwählen, in der ein Superwaffen-Timer blinkt, sobald der Countdown abgelaufen ist.

```ini
[AudioVisual]                  ; rulesmd.ini
TimerBlinkColorScheme=LightGrey ; a name from [Colors]
```

Der Wert ist ein `[Colors]`-Eintragsname, der wie `ColorScheme::FindIndex` ohne Berücksichtigung der Groß-/Kleinschreibung abgeglichen wird. Der Standardwert ist Laufzeitschema 5, der dritte in `[Colors]` aufgeführte Eintrag: Laufzeitschema `R` adressiert `[Colors]` Eintrag `R / 2`.

| Wert | Wirkung |
| --- | --- |
| ein Name in `[Colors]` | die blinkende Zeit wird in der Farbe dieses Eintrags gedruckt |
| abwesend, leer oder ein Name, über den kein Eintrag | verfügt die Wahl der vorherigen Ebene, sonst der dritte Eintrag |
| `none` oder `<none>` | Schema -1 (siehe Residuen) |

Jede Regelebene löst den Namen beim Lesen anhand der bisher geladenen `[Colors]`-Einträge auf, einschließlich der eigenen dieser Ebene. Eine spätere Ebene, die keinen Eintrag benennt, behält die frühere Auswahl bei.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/native_processing.rs`: Jeder Regeldurchlauf liest den Schlüssel, wo Phobos's `RulesExt::ExtData::LoadBeforeTypeData` dies tut (Hook `0x679A15`, nachdem `RulesClass::Process` den `[Colors]` dieses Durchgangs gelesen hat), über den gemeinsamen `ValueableIdx<ColorScheme>`-Leser (`IniSection::read_ares_color_scheme_index`, 2048-Byte-Puffer) und die `[Colors]`-Suche des Durchgangs.
- `rules/ruleset.rs`: `GeneralRules::timer_blink_color_scheme`, der Laufzeitschemaindex, den diese Durchgänge verlassen.
- `app/presentation/super_timers.rs`: `blink_rgb` gibt den Eintrag `R / 2` anstelle des nativen `BLINK_SCHEME` (`PrintTimerOnTactical_BlinkColor`, `0x6D4CD9`) aus.

## Reste <a id="residuals"></a>

- In VERA20K blinken nur die Superwaffen-Timerlinien, sodass der Szenario-Timer und die Blackout-Linien nie diese Farbe annehmen. Phobos beschreibt den Schlüssel so, dass er die Timer für „Superwaffen, Missionen usw.“ abdeckt, aber der nicht fest codierte Haken ersetzt die Farbe dort, wo das Spiel bereits blinkt.
- `none` speichert Schema -1, das Phobos dann als `ColorScheme::Array[-1]` liest, Speicher vor dem Array. VERA20K druckt stattdessen den nativen dritten Eintrag, wie es bei einem Eintrag nach dem 256. der Fall ist.
- Ein Build ohne diese Funktion behält den nativen dritten Eintrag bedingungslos bei.
- Die Farbe ist die Grundfarbe des Eintrags H,S,V bis `HSV_To_RGB`, genau wie `Fancy_Text_Print_Wide` den Text eines Hauses druckt. Die doppelten Laufzeitschemapaare teilen sich ein H, S, V, sodass jede Hälfte eines Eintrags dieselbe Farbe druckt.
