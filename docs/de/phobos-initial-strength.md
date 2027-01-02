---
layout: default
title: "Optionales Phobos-Startleben und Klon-Leben"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionales Phobos-Startleben und Klon-Leben

Ein TechnoType kann mit weniger als seinem vollen `Strength` starten, und
Infanterie, die ein Gebäude mit `Cloning=yes` verlässt, kann mit einem zufälligen
Prozentsatz des `Strength` ihres Typs starten. Beide Schlüssel wirken nur, wenn das
Spiel Phobos ausführt (`rules.phobos()`).

```ini
[TechnoType]                           ; rulesmd.ini oder die Typdaten der Karte
InitialStrength=35                      ; Standard Strength; nach jedem erreichten Pass auf 1..Strength begrenzt

[BuildingType]
InitialStrength.Cloning=0.5             ; ein Prozentsatz, Standard 1.0
InitialStrength.Cloning=0.5, 1.0        ; oder ein Bereich, für jede austretende Infanterie gezogen
```

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `InitialStrength` | `Strength` | Startleben jedes aus diesem TechnoType konstruierten Objekts, nach jedem erreichten Rules-Pass auf `1..=Strength` begrenzt |
| `InitialStrength.Cloning` | `1.0` | Prozentsatz (oder Zwei-Werte-Bereich) des Infanterie-`Strength` als Startleben von Infanterie, die ein Gebäude mit `Cloning=yes` verlässt |

## Verhalten

`InitialStrength` ersetzt das Startleben in allen vier Techno-Konstruktoren und
entspricht Phobos `Ext/Techno/Hooks.cpp:354-378`. Nach jedem erreichten Rules-Pass
begrenzt der Leser den Wert mit dem dann gültigen `Strength` über
`Math::clamp(value, 1, Strength)` (`Body.cpp:807-809`). Da der begrenzte Wert
erhalten bleibt, behält ein späterer Pass, der nur `Strength` erhöht und
`InitialStrength` nicht nennt, den früher begrenzten Wert; ein späterer Pass, der
`Strength` senkt, begrenzt erneut. Ein später von der Karte gesetzter
Lebensprozentsatz überschreibt ihn beim Laden weiterhin. Das geschätzte Leben
startet mit demselben Wert wie das tatsächliche Leben.

`InitialStrength.Cloning` wird nur in Gebäudeabschnitten gelesen (`Body.cpp:669`).
Verlässt ein Gebäude mit `Cloning=yes` ein `InfantryClass`-Produkt bei
`BuildingClass::ExitObject` (`0x443C81`), berechnet der Haken den Prozentsatz:
ein Einzelwert oder ein Bereich, dessen unterer Wert größer oder gleich dem oberen
ist, nutzt den unteren Wert ohne RNG-Zug; sonst werden beide Prozentsätze auf
Hundertstel gekürzt (`static_cast<int>(value * 100)`), eine inklusive Ganzzahl
gezogen und das Ergebnis durch `100.0` geteilt. Danach gilt
`clamp(static_cast<int>(Strength * percentage), 1, Strength)` für tatsächliches und
geschätztes Leben (`Ext/Building/Hooks.cpp:87-104`,
`Utilities/GeneralUtils.cpp:66-72`). Der Haken gilt für jede `InfantryClass`, die
ein Gebäude mit `Cloning=yes` verlässt, auch für das Hauptprodukt, wenn das Gebäude
selbst eine Infanteriefabrik ist; austretende Fahrzeuge und Gebäude behalten ihr
normales Leben. Der Zug erfolgt vor den späteren RNG-Nutzern des Exit-Vorgangs.

Phobos' Parser für `InitialStrength.Cloning` nutzt `PartialVector2D<double>`: bis
zu zwei kommagetrennte Werte, Abbruch beim ersten ungültigen Token. Ein einzelner
Token ab 128 Bytes passt nicht in den 0x80-Byte-Puffer von `sscanf_s("%[^,]")` und
beendet den Scan ebenfalls. Bei einem Einzelwert bleibt der alte hohe Slot außer
Gebrauch (`values = 1`). Prozent-Token (etwa `50%`) laufen durch Phobos'
`f32`-Prozentumrechnung und können daher wie bei Phobos von der exakten
Dezimalzahl abweichen.

## Wo VERA20K es besitzt

- `rules/object_type.rs` und `rules/object_type/reader.rs`: die Felder
  `TechnoTypeExt::InitialStrength` und `BuildingTypeExt::InitialStrength_Cloning`,
  gelesen über `phobos_read`; letzteres nur für Gebäudeabschnitte.
- `rules/phobos_initial_strength.rs`, `rules/native_processing/pass_techno.rs`
  und `rules/native_processing/processed_type.rs`: der je Pass erhaltene
  `Strength`/`InitialStrength`-Zustand mit erneuter Begrenzung nach jedem
  erreichten Pass.
- `rules/ruleset/loading.rs`: projiziert das erhaltene `InitialStrength` je Pass
  auf `ObjectType`.
- `rules/ini_value.rs`: `PartialDoublePair` und
  `read_phobos_partial_double_pair` bilden Phobos' Zwei-Werte-Parser und seine
  `is_single`-Regel (`values < 2 || low >= high`) nach, samt 128-Byte-Token-Grenze.
- `sim/world/world_spawn/construction.rs` und `sim/world/world_spawn.rs`: der
  Besitzer des Startlebens für Laufzeit- und Kartenkonstruktion.
- `sim/production/production_queue.rs`:
  `apply_phobos_cloned_initial_strength` läuft im `exit_produced_object` am Punkt
  `0x443C81`, vor der Exit-Buchführung und späteren RNG-Zügen.
- `rules/ruleset/config_hash.rs`: vom Standard abweichende `InitialStrength`- und
  `InitialStrength.Cloning`-Werte gehen in die Mehrspieler-Prüfsumme ein; Werte
  mit Standardverhalten lassen die frühere Prüfsumme unverändert.

## Kompatibilitätshinweise

- Phobos castet nach der Multiplikation per C++ von `double` nach `int`. VERA
  nutzt dieselbe `f64`-Arithmetik und Rust' kürzenden, sättigenden Cast: normale
  INI-Prozentsätze sind identisch, extreme benutzerdefinierte Werte werden
  begrenzt statt natives undefiniertes Verhalten auszulösen.
- Nur der native `0x443C81`-Pfad für Infanterie beim Verlassen eines Gebäudes ist
  angebunden; Fahrzeuge, die ein Gebäude mit `Cloning=yes` verlassen, werden nicht
  umgeschrieben, passend zu Phobos' `InfantryClass`-Cast.
- Phobos liest Prozent-Token mit dem CRT-`strtod`, der auch `nan`, `inf` und
  Hexadezimal-Fließkommazahlen akzeptiert; VERAs Dezimalparser lehnt diese ab und
  behält den bisherigen Wert, statt sie in den nativen undefinierten
  `double`-zu-`int`-Cast zu geben.