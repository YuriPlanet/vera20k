---
layout: default
title: "Optionales Phobos: Sekundärfeuer-Sequenzen nur an Land"
lang: de
---

# Optionales Phobos: Sekundärfeuer-Sequenzen nur an Land

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Yuri's Revenge lässt einen schwimmenden Infanteristen seine `SecondaryFire`- und `SecondaryProne`-Sequenzen auf dem Wasser abspielen. Die Wasser-Umleitung von `InfantryClass::Do_Action` (`0x0051D7DE..0x0051D83D`) lässt die Aktionsdatensätze 40 und 41 außerhalb ihrer Tabelle, sodass der Mann über dem Wasser die Landsequenz spielt. Phobos' `InfantryClass_DoAction_Water`-Hook (`0x51D7E0`, fünf Bytes) leitet beide Datensätze stattdessen auf `WetAttack` (Datensatz 22, `0x51D82F`) um und bietet einen Schlüssel, um das ursprüngliche Verhalten zu behalten.

```ini
[General]
SecondaryFireSequenceLandOnly=true ; boolesch, Standard true

[SOMEINFANTRY]                      ; die Image-Sektion in art.ini
SecondaryFireSequenceLandOnly=      ; boolesch, Standard aus [General]
```

Der Hook läuft nur im Wasser-Zweig von `Do_Action`: ein Typ mit `MovementZone=AmphibiousDestroyer` auf einer Water- oder Beach-Zelle (`2` oder `6`, nicht auf einer Brücke). Die übrigen Zeilen des Zweigs behalten ihre Ziele: `Ready` und `Prone` gehen auf `Tread` (16), `Walk` und `Crawl` auf `Swim` (17), `Attack` und `FireProne` auf `WetAttack` (22), `Idle1..4` auf 18..21. `SecondaryFireSequenceLandOnly` nimmt die Datensätze 40 und 41 in das `WetAttack`-Ziel auf; `false` lässt sie im `other`-Zweig, also im Verhalten von Yuri's Revenge. Der Schuss selbst bleibt unverändert — Waffe, Feuerrate und Abschussbild kommen weiterhin aus der Waffe und der Art des Typs —, aber die Sequenz, die ihn trägt, ist nun `WetAttack`, deren Bilder und Verzögerungen den Schuss takten.

Der Image-Schlüssel der Infanterie ist nullable. Fehlt er, gilt `[General]`; ist er vorhanden, gewinnt er, und ein späterer Regeldurchlauf ohne ihn im Image-Abschnitt behält den zuvor gelesenen Wert, wie `InfantryTypeClass::ReadINI` (`0x005246A1..0x0052472D`) diesen Abschnitt bei jedem erreichten Durchlauf liest. Gelesen wird er nur für `[InfantryTypes]`-Sektionen; ein Schlüssel auf einem Fahrzeug- oder Gebäude-Image ändert nichts.

Die Erweiterung schaltet sich wie jeder Phobos-Eingang über ihre Schlüssel ein ([der Phobos-Schalter](phobos.md#the-phobos-switch)); `[General] Phobos=no` gewinnt weiterhin, und ohne beide Schlüssel und ohne `[General] Phobos=` spielt ein Spiel über dem Wasser die Landsequenzen des Originals.

## Wo VERA20K es besitzt

- `rules/object_type.rs` — `InfantryArt` liest `SecondaryFireSequenceLandOnly` bei jedem erreichten Durchlauf aus dem Image-Abschnitt; `project_infantry_art` kopiert ihn auf den Typ (`ObjectType::secondary_fire_sequence_land_only`).
- `rules/ruleset/general.rs` — `[General] SecondaryFireSequenceLandOnly`, Standard true.
- `rules/ruleset/country_side.rs` — `secondary_fire_sequence_land_only_for` löst unter dem Phobos-Schalter und nur für Infanterietypen den Image-Wert und dann `[General]` auf.
- `sim/movement/infantry_action.rs` — `remap_water_action` hält die Wasser-Tabelle samt dem Phobos-Paar; `infantry_do_action` ruft sie für einen wassergebundenen `AmphibiousDestroyer` auf.
- `rules/ruleset/config_hash.rs` — der Schlüssel geht in den Mehrspieler-Regel-Digest ein, wenn er die Auflösung ändert, weil er bestimmt, welche Sequenz den Schuss taktet.

`[General] OnlyUseLandSequences` ist der frühe Ausstieg desselben Hooks: Ist er aktiv, behält `Do_Action` auch über dem Wasser jeden angeforderten Datensatz, sodass `Walk`, `Crawl`, `Attack` und `FireProne` ihre Landsequenzen behalten, statt die Wasser-Umleitung zu nehmen. VERA20K implementiert ihn in `remap_water_action`; der ART-Schlüssel je Typ ist auf [der Seite für Infanterie-/Fahrzeugerweiterungen](phobos-infantry-vehicle-extensions.md) dokumentiert.
