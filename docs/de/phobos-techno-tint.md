---
layout: default
title: "Benutzerdefinierte TechnoType-Tönung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Benutzerdefinierte TechnoType-Tönung

Ein TechnoType kann von Beginn an eine eigene Farbtönung und Lichtintensitäts-
anpassung tragen, ohne auf Schild, Eiserner Vorhang, Kraftfeldschild oder
AttachEffect zu warten.

```ini
[TechnoType]                         ; rulesmd.ini oder die Typdaten der Karte
Tint.Color=255,128,64                ; R,G,B; 0..255 pro Kanal, Standard 0,0,0
Tint.Intensity=0.5                   ; 0.0 ist normale Beleuchtung, Standard 0.0
Tint.VisibleToHouses=owner,team      ; Standard all
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `Tint.Color` | `0,0,0` | RGB-Farbe, per ODER in das Tönungswort eingetragen; fehlender, leerer oder ungültiger Text behält die aktuelle Farbe |
| `Tint.Intensity` | `0.0` | Lichtintensitätskorrektur in Tausendsteln, addiert; fehlender oder ungültiger Text behält den aktuellen Wert |
| `Tint.VisibleToHouses` | `all` | Hausgruppen, die die Tönung sehen: `none`, `owner`/`self`, `allies`/`ally`, `team`, `enemies`/`enemy` oder `all`; fehlender oder unbekannter Text behält die aktuelle Maske |

Eine nicht schwarze Farbe oder eine von null verschiedene Intensität aktiviert
die Tönung; `Tint.Color=0,0,0` mit `Tint.Intensity=0.0` lässt die Einheit
ungetönt. Die Typ-Tönung wird zuerst in denselben Kanal wie AttachEffect- und
Schildtönung gefaltet: Farbwörter werden per ODER verknüpft, Intensitäten
addiert. `team` umfasst den Besitzer und seine Verbündeten; `self` ist ein
Alias für `owner`, `ally` für `allies`.

Phobos hält `TintTypeClass` am TechnoType und ruft `LoadFromINIFile` in jedem
erreichten Rules-Durchlauf auf. Jeder `Valueable`-Lesezugriff behält den
aktuellen Wert bei fehlendem, leerem oder ungültigem Text; ein ungültiger
Eintrag einer späteren Schicht bewahrt daher den Wert aus einer früheren
Schicht, während ein gültiger Eintrag nur sein eigenes Feld ersetzt.

Die drei Schlüssel gehören zu Phobos: Jeder einzelne aktiviert Phobos, wenn
`[General] Phobos=` fehlt; `Phobos=no` oder die Phobos-Einstellung des
Startprogramms halten das Originalverhalten, auch wenn die Werte weiterhin
gelesen werden. Es wird kein Zustand pro Objekt gespeichert; die Typwerte werden
beim Zeichnen gelesen und folgen damit derselben Lebensdauer wie andere
TechnoType-Eigenschaften.

Die Tönung erreicht jeden Techno-Draw, der Phobos' benutzerdefinierte Tönung
liest (`GetTintColor` ODERt `GetCustomTintColor` ein, und
`ApplyCustomTintValues` addiert die Intensität), einschließlich Gebäude-,
Infanterie-, Fahrzeug- und Flugzeugkörper. Über Phobos
`AnimClass_Draw_TintColor` (`0x00423420`) übernehmen die Slot-Animation eines
Gebäudes und die Deployment-Animation (`DeployAnim`) einer Einheit die
benutzerdefinierte Tönung ihres Besitzers; andere Animationen, darunter
AttachEffect- und Fallschirm-Animationen, übernehmen die benutzerdefinierte
Tönung des Besitzers in Phobos nicht.

Phobos liest sie in `TintTypeClass::LoadFromINIFile`
(`src/New/Type/Affiliated/TintTypeClass.cpp`) und wendet die Typfarbe zuerst in
`TechnoExt::UpdateTintValues` an (`TechnoType/Body.cpp`,
`Techno/Body.Update.cpp`). VERA speichert sie in
`rules::object_type::PhobosTechnoTint`, liest sie im
`rules::object_type::reader` über die aufgezeichnete Durchlaufhistorie von
`IniSection` (jeder erreichte Schichtwert wird in Reihenfolge angewendet, daher
behält ungültiger späterer Text den Wert der früheren Schicht) und faltet sie
über `app::presentation::lighting::techno_type_tint` und `custom_tint`.