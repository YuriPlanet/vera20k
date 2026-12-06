---
layout: default
title: "Phobos selbstheilende Gebäude"
lang: de
---

# Phobos selbstheilende Gebäude

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Merkmal ist in jedem Build enthalten. Ein Spiel verwendet es, wenn seine
Regeln, sein Modus oder seine Karte einen dieser Schlüssel enthält oder
`[General] Phobos=yes` Phobos einschaltet; mit ausgeschaltetem Phobos heilen die
ursprünglichen Krankenhaus- und Maschinenfabrik-Zähler genau wie in gamemd. Die
Schlüssel begrenzen und teilen diese Zähler, wählen den Arm eines TechnoType und
die für ihn gezeichneten Pips.

```ini
[General]                                  ; rulesmd.ini
InfantryGainSelfHealCap=                   ; Integer, unset = kein Limit
UnitsGainSelfHealCap=                      ; Integer, unset = kein Limit
GainSelfHealAllowMultiplayPassive=true     ; Boolean, Standard true
GainSelfHealFromPlayerControl=false        ; Boolean, Standard false
GainSelfHealFromAllies=false               ; Boolean, Standard false

[AudioVisual]                              ; rulesmd.ini
Pips.SelfHeal.Infantry=13,20               ; PIPS.SHP-Frames, Infanterie-/Unit-Arm
Pips.SelfHeal.Units=13,20                  ; PIPS.SHP-Frames, Infanterie-/Unit-Arm
Pips.SelfHeal.Buildings=13,20              ; PIPS.SHP-Frames, Infanterie-/Unit-Arm
Pips.SelfHeal.Infantry.Offset=25,-35       ; Pixel, Standard 25,-35
Pips.SelfHeal.Units.Offset=33,-32          ; Pixel, Standard 33,-32
Pips.SelfHeal.Buildings.Offset=15,10       ; Pixel, Standard 15,10

[SOMETECHNO]                               ; ein TechnoType
SelfHealGainType=                          ; noheal|infantry|units, nullable
```

Die Limits sind nullable: Fehlt der Schlüssel, bleibt die ursprüngliche
unbegrenzte Summe; ein gesetzter Wert wird als `max(value, 1)` verwendet, sodass
`0` und negative Werte noch einen Schritt erlauben. Das Limit wird nach jedem
beitragenden Gebäude geprüft, entsprechend dem frühen Ausstieg von Phobos; es
ändert nicht, welche Gebäude registriert sind, sondern nur, wie viel der
Empfänger erhält.

## Zähler und Teilen

Die ursprünglichen Zähler sind `HouseClass+0x164`
(`InfantryGainSelfHeal`) und `+0x168` (`UnitsGainSelfHeal`). Ein Gebäude addiert
beim Aufstellen seinen ganzzahligen Schlüsselwert, daher tragen zwei
Krankenhäuser mit `InfantryGainSelfHeal=2` vier bei, nicht zwei. Phobos summiert
den Zähler des Empfängerhauses und, wenn ein Teilen-Schalter es zulässt, die
Zähler anderer Häuser. Häuser werden in der nativen Registrierungsreihenfolge
besucht.

- `GainSelfHealAllowMultiplayPassive` prüft das **Empfängerhaus**. Bei false
  heilt ein `MultiplayPassive=yes`-Besitzer weder noch zeichnet er einen Pip.
  Ein passives Haus kann weiterhin ein Gebäude für einen nicht-passiven
  Besitzer beitragen, wenn ein Teilen-Schalter es zulässt.
- `GainSelfHealFromPlayerControl` gilt nur im Feldzug. Es lässt Gebäude aller
  Häuser mit `PlayerControl=yes` oder `IsHumanPlayer` zwischen diesen Häusern
  teilen.
- `GainSelfHealFromAllies` lässt einen verbündeten Beitragenden zu. Geprüft
  wird `contributor.IsAlliedWith(owner)`, nicht umgekehrt. Im Feldzug werden
  Häuser mit `PlayerControl=yes` oder `IsHumanPlayer` aus diesem Arm
  ausgeschlossen; im Mehrspieler nicht.

Die beiden Schalter sind unabhängig. Mit beiden an teilt ein
spielergesteuertes Feldzug-Haus über den ersten und ein verbündetes
Nicht-Spieler-Haus über den zweiten; ein von beiden aufgenommenes Haus zählt
einmal.

## `SelfHealGainType`

Ein ungesetzter Schlüssel behält den ursprünglichen Klassenstandard:

| Typ | Arm |
| --- | --- |
| Infanterie | `infantry` |
| Fahrzeug mit `Organic=yes` | `infantry` |
| anderes Fahrzeug | `units` |
| Flugzeug | keiner |
| Gebäude | keiner |

Ein expliziter Wert gewinnt: `infantry` und `units` wählen den jeweiligen
Hauszähler, `noheal` lehnt beide ab. Ein expliziter Arm erreicht auch Klassen,
deren Standard keiner ist, einschließlich Flugzeug und Gebäude. Wie Phobos'
`Nullable` setzen `<default>`, `none` und `<none>` den Typüberschreib zurück;
ein leerer Wert behält den aktuellen, weil Phobos' INI-Leser ihn nie sieht.

Der periodische Puls verwendet weiterhin `SelfHealInfantryFrames` /
`SelfHealUnitFrames` und `SelfHealInfantryAmount` / `SelfHealUnitAmount`,
multipliziert mit den gezählten Beitragenden und begrenzt auf die fehlende
Gesundheit. Phobos' Hook (`TechnoClass_AI_SelfHealGain`, `0x6FA793`, springt
über den Originalcode bis `0x6FA941`) ersetzt beide ursprünglichen Arme durch
diesen einen Puls; VERA macht dasselbe, wenn `RuleSet::phobos()` an ist.

## Pips

Der Selbstheilungs-Pip wird gezeichnet, wenn der Empfänger oder ein
zugelassenes beitragendes Haus einen **positiven** Zähler hat (Phobos'
`hasSelfHeal`), nicht wenn die vorzeichenbehaftete Summe größer als null ist.
Ein negativer Beitragender kann daher einen positiven Empfänger oder
Verbündeten nicht verbergen. Die Pip-Prüfung wendet das Limit **nicht** an:
Ein begrenzter Empfänger mit einem beitragenden Gebäude zeigt den Pip weiterhin.
Zuerst gilt die Passive-Prüfung.

`Pips.SelfHeal.Infantry`, `.Units` und `.Buildings` enthalten je ein Frame-Paar:
X ist der Infanterie-Arm, Y der Fahrzeug-Arm. `Pips.SelfHeal.*.Offset` ist der
Pixel-Basisoffset. Infanterie nutzt das Infantry-Paar und den Infantry-Offset;
Unit und Flugzeug nutzen das Units-Paar und den Units-Offset (ein Flugzeug mit
explizitem `infantry` nutzt den X-Frame des Units-Paars mit dem Units-Offset).
Eine bewegte Einheit addiert ihren `PixelSelectionBracketDelta` zum Y-Offset,
wie die Gesundheitsleiste.

Ein Gebäude nutzt das Buildings-Paar und den Buildings-Offset mit Phobos'
Fundament-/Höhentherm:

```text
x = offset.X + 60/2 * foundationHeight
y = offset.Y - 30/2 * foundationHeight - ArtHeight * 30/2
```

relativ zur projizierten Fundamentkante, wobei `foundationHeight` die
Zellenhöhe des Fundaments und `ArtHeight` die wirksame Art-`Height=` ist. Ein
beschädigter Empfänger dunkelt den Pip in den Frames 0 bis 5 seiner
Armperiode ab (`CurrentFrame % period <= 5`), sonst gilt der normale
Zeichenzustand.

## Native Stellen

- `Ext/Techno/Body.Update.cpp`, `TechnoExt::ApplyGainedSelfHeal`, ist der
  Heilungskörper: Armwahl, Limit, Beitragenden-Suche, Gesundheitsgrenze und der
  `ToggleDamagedAnims(false)`-Abschluss (`BuildingClass::ToggleDamagedAnims`,
  `0x00451EE0`).
- `Ext/Techno/Body.Visuals.cpp`, `TechnoExt::DrawSelfHealPips`, wählt Frame-Paar,
  Offsets und den Destination-Halving-Selektor.
- `Ext/Techno/Hooks.cpp:146` hakt `0x6FA793` und setzt bei `0x6FA941` fort,
  wodurch beide ursprünglichen `TechnoClass::AI_Update`-Arme ersetzt werden.
- `Misc/Hooks.BugFixes.cpp:500` hakt `0x6FA781`, den ursprünglichen
  `SelfHealing=yes`-Abschluss pro Objekt, und ruft `Mark(Change)` sowie
  `ToggleDamagedAnims(false)` für ein Gebäude auf, das ihn erreicht; es gibt
  keine Vorher-beschädigt-Prüfung.
- `Ext/Techno/Hooks.Pips.cpp`, `TechnoClass_DrawPips_SelfHealGain`, hakt
  `0x70A4FB` und setzt bei `0x70A6C0` fort; der Pip wird vor den
  ursprünglichen Pips gezeichnet.
- `Ext/Rules/Body.cpp` und `Ext/Rules/Body.h` lesen die `[General]`- und
  `[AudioVisual]`-Schlüssel samt Standardwerten.
- `Ext/TechnoType/Body.cpp` liest `SelfHealGainType`; `Utilities/TemplateDef.h`
  implementiert dessen `Nullable`- und `noheal|infantry|units`-Parser.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs` — die fünf `[General]`-Werte, sechs Pip-Werte sowie
  Standardwerte und Phobos-Leser.
- `rules/object_type.rs` und `rules/object_type/reader.rs` — die
  `SelfHealGainType`-Enum, ihr Nullable-Parser und das gespeicherte Typfeld.
- `rules/object_type/queries.rs` — `self_heal_gain_type()`, das den expliziten
  Wert oder den Klassen-/`Organic`-Standard auflöst.
- `sim/self_heal.rs` — `gain_arm`, die gemeinsame Beitragenden-Suche, die
  Positiv-Prüfung pro Haus für den Pip, die Passive-Prüfung,
  Feldzug-/Verbündeten-Teilen und das Limit.
- `sim/world/techno_ai/common_body.rs` — der Phobos-Puls, der ursprüngliche
  Zwei-Arm-Fallback und beide Gebäude-Art-Rückgabepfade.
- `sim/particles/spawn.rs` — `self_heal_tail_applies`, gemeinsam genutzt vom
  Rauchabschluss und vom Gebäude-Art-Abschluss.
- `sim/building_art.rs` — `set_building_damage_state(..., false, ...)`, der
  explizite `0x00451EE0`-Arm.
- `app/presentation/ui_overlays.rs` — Phobos-Pip-Frame, Offset, Blink-Selektor
  und die Fundament-/Höhenposition des Gebäudes.
- `rules/ruleset/config_hash.rs` — Limits, Teilen-Schalter und per-Typ
  `SelfHealGainType` im Phobos-Regeldigest.

## Gebäude-Art-Abschluss

Der Heilungsabschluss beendet den Schadensrauch über den bestehenden
VERA-Zuständigen. Zwei Phobos-Gebäude-Art-Abschlüsse teilen diese
Gesundheits-/Höhenprüfung:

- `TechnoExt::ApplyGainedSelfHeal` schaltet nur ein Gebäude um, das vor dem Puls
  beschädigt war und nun `Health% > ConditionYellow` oder
  `GetHeight() < -10` erreicht.
- Der Bugfix-Hook `0x6FA781` schaltet jedes ursprüngliche
  `SelfHealing=yes`-Gebäude um, das den Abschluss pro Objekt erreicht; er hat
  keine Vorher-beschädigt-Prüfung, wie der Hook.

VERA ruft nach beiden Pulsen `set_building_damage_state(..., false, ...)` auf dem
`0x00451EE0`-Zuständigen auf; dadurch wird ein belegter Beschädigungsarm auch
dann durch die normale Animation ersetzt, wenn der Höhenarm die Gesundheitsanzeige
im beschädigten Bereich lässt. Der Renderer liest `building_art` in jedem Frame,
daher braucht das native `Mark(Change)` keine eigene VERA-Operation. Der frühere
`ApplyGainedSelfHeal`-Rest ist geschlossen, und der ursprüngliche
`SelfHealing=yes`-Pfad ist ebenfalls abgedeckt.
