---
layout: default
title: "Optionale Ares-Promotion-Sounds pro Typ"
lang: de
---

# Optionale Ares-Promotion-Sounds pro Typ <a id="optional-ares-per-type-promotion-sounds"></a>

[English](../ares-promotion-sounds.md) · [简体中文](../zh-CN/ares-promotion-sounds.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, lässt jeder Build einen TechnoType den Sound auswählen, den er für Veteranen- oder Elite-Spiele hochstuft.

```ini
[HERO]                         ; rulesmd.ini TechnoType section
Promote.VeteranSound=HeroVet   ; SoundDialogList name, or `none` to silence
Promote.EliteSound=HeroElite
```

Eine nicht festgelegte Außerkraftsetzung behält den globalen Promotion-Cue bei; Ein explizites `none` bringt den Hinweis für diesen Typ zum Schweigen, während der Rest der Aktion/EVA-Versand beibehalten wird. Andere Spiele ignorieren beide Tags und spielen immer den globalen Hinweis.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs`: Beide Schlüssel lesen pro Regelschicht über den gemeinsam genutzten, nullfähigen Festkatalogleser, sodass die effektive Bindung den Schichtverlauf beibehält und sich der Konfigurationsidentität des Regelsatzes anschließt. Nativ: TypeExt `LoadFromINI 1003F0C5/1003F0DB` Wiederverwendung von `NullableIdx<Voc> 1000E9D0` (2048-Byte-Lesen, Suche im festen Katalog, unbekannte Beibehaltung).
- `sim/world/techno_ai.rs`: Das Promotion-Event löst den effektiven Sound beim Entfernen aus der Warteschlange durch den bestehenden Promotion-Eigentümer auf.
