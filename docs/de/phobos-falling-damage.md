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
aktuelle Health, noch vor der EMP-Prüfung. Dieser Absturz und der EMP-Tod
kehren vor der Aufprall-Nachbereitung zurück und lassen `IsABomb` gesetzt,
wie bei Phobos. Ein berechneter Schaden von null überspringt `ReceiveDamage`;
bleibt die Einheit nach dem Aufprall am Leben, wird `IsABomb` gelöscht und
sie gilt nicht mehr als abgeworfene Bombe.

Ein überlebender Infanterist löscht außerdem `ShouldDeploy`, spielt im Wasser
`Swim` oder an Land `Ready`, sofern seine aktuelle Sequenz nicht bereits die
von Phobos geprüfte ist, und zerstreut sich von der Aufprallzelle, sofern er
nicht das Ende der Zelleninhalt-Liste ist. Ein überlebender Unit-Aufprall ruft
`UnitClass::UpdatePosition(PCPType::During)` auf, Reason 1, die den
MCV-Aufbauversuch der Reasons 0 und 2 auslässt
(`UnitClass::Per_Cell_Process @ 0x00739EC0`).

Phobos setzt außerdem `OnParachuted`, wenn eine Typänderung ein Objekt in der
Luft mit einem Locomotor zurücklässt, der weder Fly noch Hover noch Jumpjet
ist. Geprüft wird der Locomotor des neuen Typs: Ein Jumpjet, der zu einem
Bodentyp wird, stürzt, und ein Bodentyp, der zum Jumpjet wird, fliegt weiter.
Für ein Objekt, das weiterhin `IsABomb` ist, verbraucht der
nächste freie Aufprall dieses Flag und überspringt den benutzerdefinierten
Anteilsschaden, sodass das umgewandelte Objekt ohne Sturzschaden landet; eine
nicht betretbare Aufprallzelle tötet weiterhin durch den Absturz.

Ist der Phobos-Schalter aus, bleibt der ursprüngliche Aufprallschaden
unverändert: aktuelles Health über die C4-Warhead.

## Die äußere Spur einer hohen Brücke

Eine Randspur jeder hohen Brücke gehört nur zum Bauwerk: Niemand kann sie
befahren. Mit Phobos lehnt die Passierbarkeitsprüfung ihre Fahrbahn ab
(`CellClass_IsClearToMove_BridgeEdges`, Hook `0x4834E5`). Einheiten auf der
Brücke wählen sie beim Ausweichen nicht mehr, und ein Objekt, das auf sie
fällt, zerschellt wie auf jeder anderen Landezelle, die es nicht betreten kann.
Das gilt auch für eine fliegende Einheit, die darüber in einen Bodentyp
umgewandelt wird.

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
  Anteilsauflösung, der benutzerdefinierte Schadensbetrag und die
  Nachbereitung für überlebende Infanterie und Units.
- `sim/object_fall.rs`, `sim/game_entity.rs` — das temporäre
  `OnParachuted`-Flag und der Start des freien Falls.
- `sim/game_entity/type_conversion.rs` — der Luft-Typänderungszweig, der einen
  freien Fall startet und `OnParachuted` setzt.
- `sim/movement/per_cell.rs` — Reason 1 (`During`) für
  `UpdatePosition` des überlebenden Units.
- `rules/ruleset/config_hash.rs` — bei aktivem Phobos gehen globale und
  Typwerte in die Mehrspieler-Regelprüfsumme ein.

## Kompatibilitätshinweise

- Der benutzerdefinierte Anteil wird in binary64 berechnet und mit Rusts
  sättigender Float-zu-Integer-Konvertierung gegen null abgeschnitten. Phobos
  liest binary32 und verwendet einen nativen `static_cast<int>`; übliche
  Retail-Werte stimmen überein, außerhalb des Integer-Bereichs sättigt VERA,
  statt eine undefinierte native Konvertierung auszulösen.
