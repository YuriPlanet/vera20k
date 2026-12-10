---
layout: default
title: "Optionaler Phobos-Sturzanfallschaden"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionaler Phobos-Sturzanfallschaden

Diese Phobos-Funktion ist in jedem Build vorhanden und folgt dem Phobos-Schalter.
Sie ersetzt den festen C4-Treffer „aktuelles Health" beim Aufprall eines
Brückensturzes, sodass eine Einheit den Aufprall überleben, einen nach
`Strength=` skalierten Treffer nehmen oder im Wasser einen anderen Wert
verwenden kann.

```ini
[CombatDamage]
FallingDownDamage=1.0             ; Integer oder Prozentwert, Standard 1.0
FallingDownDamage.Water=           ; Integer oder Prozentwert, standardmäßig ungesetzt
FallingDownDamage.AllowEMP=true    ; Boolean, Standard true

[SOMETECHNO]                       ; TechnoType
FallingDownDamage=                 ; erbt [CombatDamage]
FallingDownDamage.Water=           ; erbt [CombatDamage], dann den eigenen FallingDownDamage
FallingDownDamage.AllowEMP=        ; erbt [CombatDamage]
```

`FallingDownDamage` ist zwischen 0 und einschließlich 1 ein Anteil von
`Strength=` des Typs. Ein negativer Wert ist ein Anteil des aktuellen Health;
ein Wert über 1 ist bereits ein absoluter Schadensbetrag. Der Aufprall wird
über die C4-Warhead mit `ignore_defenses=true` abgerechnet; bei einem
benutzerdefinierten Aufprall wird außerdem das sechste Empfängerargument als
`false` übergeben, wie bei Phobos, sodass Besatzung ohne Passagierkapazität
einen tödlichen Aufprall überleben kann.

Der Wasserwert gilt nur, wenn die Aufprallzelle kein Brückendeck ist und ihr
`LandType` `Water` oder `Beach` ist. Die Reihenfolge ist:
`FallingDownDamage.Water` des Typs, dann `[CombatDamage] FallingDownDamage.Water`,
dann der Landwert des Typs, dann der globale Landwert.
`FallingDownDamage.AllowEMP=no` lässt eine EMP-blockierte fallende Einheit ihr
aktuelles Health verlieren, also den ursprünglichen Tod; der Typenwert
überschreibt den globalen Wert.

Eine Aufprallzelle, die die Einheit nicht betreten kann (`IsClearToMove` mit
ignorierten Infanterie- und Fahrzeugeinheiten, dem `SpeedType` und
`MovementZone` des Typs sowie dem Brückendeck der Zelle), kostet immer das
aktuelle Health, noch vor der EMP-Prüfung. Ein berechneter Schaden von null
überspringt `ReceiveDamage`; bleibt die Einheit nach dem Aufprall am Leben,
wird `IsABomb` gelöscht und sie gilt nicht mehr als abgeworfene Bombe.

Ist der Phobos-Schalter aus, bleibt der ursprüngliche Aufprallschaden
unverändert: aktuelles Health über die C4-Warhead.

## Native Stellen

Phobos' `ObjectClass_Update_FallingDown_ToDead` bei `0x5F4021`
(`src/Ext/Techno/Hooks.cpp`) ersetzt den Aufprallabschnitt in der
Fall-Update-Routine von `ObjectClass::AI`. Die Typwerte werden in
`src/Ext/TechnoType/Body.cpp` gelesen, die `[CombatDamage]`-Werte in
`src/Ext/Rules/Body.cpp`; `Rules/Body.h` initialisiert die globalen Werte mit
1.0, `Nullable<double>{}` und true sowie die TechnoType-Werte mit null.

## Zuständigkeit in VERA20K

- `rules/combat_damage.rs` — die drei `[CombatDamage]`-Felder und Standards.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — die `Nullable`-Werte
  je TechnoType.
- `sim/movement/parachute_descent.rs` — der Aufprallzweig in `object_ai_fall`:
  Brücken-/Wassererkennung, Prüfung der nicht betretbaren Zelle, EMP-Gate,
  Anteilsauflösung und der benutzerdefinierte Schadensbetrag.
- `rules/ruleset/config_hash.rs` — bei aktivem Phobos gehen globale und
  Typwerte in die Mehrspieler-Regelprüfsumme ein.

## Restpunkte

- Phobos' temporäres `onParachuted`-Flag ist nicht modelliert. VERA wendet den
  Aufprallzweig nur auf seine erhaltenen `was_dropped_as_bomb`-Objekte an;
  eine gewöhnliche Fallschirmlandung nimmt auch den ursprünglichen
  Aufprall-C4 nicht.
- Die Darstellung nach einem überlebten Aufprall ist nicht portiert: Ein
  überlebender Infanterist behält seine aktuelle Sequenz und seinen
  Bereitschaftszustand, statt `Swim`/`Ready` zu spielen, `ShouldDeploy` zu
  löschen und seine Aufprallzelle zu zerstreuen; ein überlebender Unit-Aufprall
  ruft kein `UpdatePosition(PCPType::During)` auf. Der Aufprallzustand selbst
  (Health, Wasser-/EMP-Auswahl und `IsABomb`-Löschung) ist implementiert.
- Der benutzerdefinierte Anteil wird in binary64 berechnet und mit Rusts
  sättigender Float-zu-Integer-Konvertierung gegen null abgeschnitten. Phobos
  liest binary32 und verwendet einen nativen `static_cast<int>`; übliche
  Retail-Werte stimmen überein, außerhalb des Integer-Bereichs sättigt VERA,
  statt eine undefinierte native Konvertierung auszulösen.
