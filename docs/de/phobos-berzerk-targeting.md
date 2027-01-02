# Berzerk-Zielauswahl

`[CombatDamage] BerzerkTargeting=` beschränkt, welche Häuser ein Einheit im Berzerk-Zustand angreifen darf. Der Wert ist eine `AffectedHouse`-Liste (`owner`/`self`, `allies`/`ally`, `enemies`/`enemy`, `neutral`, `team`, `others`, `all`, `none` oder eine kommagetrennte Kombination), Standard `all`.

```ini
[CombatDamage]
BerzerkTargeting=enemies   ; eine Berzerk-Einheit greift nur feindliche Häuser an
```

Phobos liest den Schlüssel in `Ext/Rules/Body.cpp:420` (`Valueable<AffectedHouse>`, Konstruktor `Ext/Rules/Body.h:846`). Nur eine Berzerk-Einheit, die auf ein Techno-Ziel schießt, prüft ihn; Zellen und Geländeobjekte umgehen den Zweig. Bei ausgeschaltetem Phobos-Schalter oder mit dem Standard `all` bleibt das Verhalten wie im Original.

`CanTargetHouse` antwortet `owner` für dasselbe Haus, `neutral` für ein `MultiplayPassive`-Ziel mit diesem Flag und sonst `allies` oder `enemies` gemäß Allianzgraph; `all` lässt jedes Haus zu.

## Zuständigkeit in VERA20K

- `rules::phobos_globals::PhobosGlobals::berzerk_targeting`, gelesen aus `[CombatDamage]` über `phobos_shields::read_affected_house`.
- `sim::combat::fire_error::FireFacts::berzerk_targeting` und `FireQuery::can_target_berzerk_house`: Der Berzerk-Zweig fragt nach den ursprünglichen Prüfungen auf ungültige Ziele und liefert `Illegal`, wenn das Zielhaus nicht zugelassen ist.
- `sim::combat::fire_error_world` führt den Globalwert in `FirerPart` und beantwortet die Frage über `sim::combat::can_target_house` mit Absender- und Zielhaus, Haustabelle und Allianzgraph.
- Bei aktivem Phobos und einem Wert ungleich `all` geht er als `phobos-berzerk-targeting-v1` in den Regeln-Digest ein.

## Native Evidenz

`Ext/Techno/Hooks.Firing.cpp:370-371` im `pTargetTechno`-Block:

```cpp
if (pThis->Berzerk && !EnumFunctions::CanTargetHouse(
        RulesExt::Global()->BerzerkTargeting, pThis->Owner, pTargetTechno->Owner))
    return CannotFire;
```
