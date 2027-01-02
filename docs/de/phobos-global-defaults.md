---
layout: default
title: "Phobos: globale Standardwerte für einige Vanilla-/Ares-Schlüssel"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos: globale Standardwerte für einige Vanilla-/Ares-Schlüssel

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Fünf Schlüssel, die sonst an jedem Objekt stehen müssten, erhalten einen globalen Standardwert, sodass ein Mod den Wert einmal setzen kann:

```ini
[General]
DefaultToGuardArea=false      ; boolescher Wert

[CombatDamage]
Warhead.PreventScatter=false  ; boolescher Wert

[AudioVisual]
Anim.ShouldUseCellDrawer=true ; boolescher Wert
LeptonMindControlOffset=70    ; Ganzzahl, in Leptons
MindControlRingOffset=140     ; Ganzzahl, in Leptons
```

Jeder globale Wert ist der Konstruktorwert, von dem ein Typ ausgeht. Ein Typ (oder Sprengkopf), der seinen eigenen Schlüssel schreibt, behält diesen Wert; nur ein Typ ohne eigenen Schlüssel übernimmt den globalen Wert. Text, den der Leser des Schlüssels nicht verwerten kann, ist seine Antwort: `ReadInt` macht einen leeren oder nicht numerischen Offset zu null, während Ares' boolescher Schlüssel den globalen Wert behält. Die Standardwerte sind 70 und 140 Leptons sowie `false` – die Werte, von denen die Original-Engine und Ares ohnehin ausgehen; ein Mod ohne diese Schlüssel spielt also genau wie zuvor.

`[CombatDamage] Warhead.PreventScatter=` ist der Standardwert hinter Ares' `[Warhead] PreventScatter=`: Ein Sprengkopf ohne eigenen Schlüssel lässt das getroffene Objekt nicht mehr ausweichen. Wie Ares' Schlüssel zählt er nur, solange Ares läuft, denn Phobos ersetzt den Ares-Ausweichaufruf.

`[AudioVisual] LeptonMindControlOffset=` ist der Standardwert hinter Ares' typweisem `LeptonMindControlOffset=`: die Höhe in Leptons, die auf die Z-Koordinate des kontrollierten Opfers für den Beginn der Mind-Control-Linie addiert wird. Der eigene Schlüssel eines Typs gewinnt.

`[AudioVisual] MindControlRingOffset=` ist der Standardwert hinter dem originalen typweisen `MindControlRingOffset=`: die Höhe des Mind-Control-Rings, der an der Position des Opfers gezeichnet wird. Der typweise Schlüssel wird von gamemd gelesen und gewinnt daher unabhängig davon, ob Ares läuft.

`[General] DefaultToGuardArea=` ist der Konstruktorwert für das `DefaultToGuardArea=` jedes TechnoType; ein Typ mit eigenem Schlüssel behält seinen Wert. `[AudioVisual] Anim.ShouldUseCellDrawer=` ist der Konstruktorwert für das ART-`ShouldUseCellDrawer=` jedes AnimType; ein ART-Abschnitt mit gültigem booleschem Wert behält ihn, während ein fehlender, leerer oder ungültiger Schlüssel den Startwert behält (natives `ReadBool` liefert sein Standardargument). Beide Standardwerte entsprechen dem Startwert der Original-Engine (`false` und `true`).

Alle fünf Schlüssel sind Phobos-Schlüssel: Ein Mod, der nur einen davon setzt, spielt Phobos ([der Phobos-Schalter](phobos.md#the-phobos-switch)). Bei ausgeschaltetem Phobos oder der Starteinstellung **Off** behält jeder Typ seinen eigenen Wert oder den originalen Konstruktorwert (70, 140, `false`, `false` und `true`), während ein typweises Ares-`PreventScatter=` und das originale `MindControlRingOffset=` weiterhin gelten.

Quelle: Phobos deklariert die drei Werte als `RulesExt`-Felder in `src/Ext/Rules/Body.h` (`Warhead_PreventScatter` Zeile 553, `LeptonMindControlOffset` und `MindControlRingOffset` Zeilen 443-444) und liest sie in `src/Ext/Rules/Body.cpp` (`[CombatDamage]` Zeile 659, `[AudioVisual]` Zeilen 101-102). Die beiden Offsets erreichen jeden Typ über `DEFINE_HOOK(0x711835, TechnoTypeClass_CTOR, 0x5)` in `src/Ext/TechnoType/Body.cpp` (Zeilen 1945-1956), das sie in den neuen Typ schreibt, bevor dessen eigene INI gelesen wird; die typweisen Lesungen (`0x00714570`, `0x00714350`) überschreiben sie danach. `Warhead.PreventScatter` wirkt über `AresPreventScatter_Override` in `src/Misc/Hooks.Ares.cpp` (Zeile 417), das den Ares-Ausweichaufruf von `TechnoClass_ReceiveDamage` bei Ares `+0x4ADE0` und `+0x4BA40` ersetzt und `Scatter` nur aufruft, wenn weder der nullbare Wert des Sprengkopfs noch der globale Wert das Ausweichen verhindert.

## Wo VERA20K es besitzt

- `rules/combat_damage.rs` — `phobos_warhead_prevent_scatter`, der `[CombatDamage]`-Wert, über den Phobos-Schalter gelesen, Standard `false`.
- `rules/ruleset/general.rs` — `phobos_lepton_mind_control_offset`, `phobos_mind_control_ring_offset`, `phobos_default_to_guard_area` und `phobos_anim_should_use_cell_drawer`.
- `rules/ares_warhead.rs` — `AresWarheadRules::seed_prevent_scatter`, die einzige Operation, die den globalen Wert auf die Kampfregeln eines Sprengkopfs anwendet.
- `rules/art_data.rs` — `apply_phobos_anim_cell_drawer_default` setzt den Wert für jeden AnimType, dessen ART-`ShouldUseCellDrawer=` kein gültiges boolesches Urteil liefert.
- `rules/ruleset/loading.rs` — `apply_phobos_global_defaults` läuft einmal, nachdem der Phobos-Schalter entschieden ist: Es schreibt jeden globalen Wert in die TechnoTypes, AnimTypes und Sprengköpfe, deren eigener Abschnitt den Schlüssel nicht nennt, und nur solange Phobos läuft. Der reservierte Sprengkopf für ein unbekanntes `RadSiteWarhead=` erhält ebenfalls `Warhead.PreventScatter=`.
- `sim/capture_manager.rs` — die Start-Z der Kontrolllinie und die Ringhöhe lesen die beiden Typfelder.

## Spielstandkompatibilität

Ein Spielstand, der vor diesem Port geschrieben wurde, behält die damalige Regel-INI; beim Laden werden daher jetzt die Schlüssel angewendet, die ein Mod bereits gesetzt hatte. Das Spielstandformat selbst ändert sich nicht.
