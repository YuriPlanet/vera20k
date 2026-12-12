---
layout: default
title: "Phobos DestroyAnim-Auswahl"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos DestroyAnim-Auswahl

Die `DestroyAnim=`-Liste einer zerstörten Einheit kann statt zufällig nach der
Körperrichtung gewählt werden; das Anim speichert außerdem den Besitzer, die
zerstörte Einheit als Invoker und die Körper-/Turmdrehung, die ein
`CreateUnit`-Anim erbt.

```ini
[General]
DestroyAnim.Random=        ; Boolean, Standard yes

[SOMEVEHICLE]
DestroyAnim=               ; Animationsliste
DestroyAnim.Random=        ; Boolean, Standard [General] DestroyAnim.Random
```

Die Schlüssel gelten nur mit eingeschaltetem Phobos; der Schlüssel selbst
schaltet Phobos für sein Spiel ein, `[General] Phobos=no` behält den
Originalpfad.

## Bedeutung der Werte

`DestroyAnim.Random=yes` zieht bei einer Liste mit mehr als einem Eintrag genau
ein `ScenarioClass::Random.RandomRanged(0, count - 1)`; eine Ein-Eintrag-Liste
zieht keins. Das Original nimmt immer `Random__Next() % count`, auch bei einem
Eintrag, daher ändert nur dieser Schalter den RNG-Strom.

`DestroyAnim.Random=no` wählt nach der Körperrichtung
(`PrimaryFacing.Current().GetDir()`, das `DirType`-Byte des Körpers):

- weniger als 8 Einträge: Index 0, unabhängig von der Richtung;
- 8 oder mehr Einträge mit ungerader Anzahl: der letzte Eintrag;
- 8 oder mehr Einträge mit gerader Anzahl:
  `floor((facing / 256.0) * (count - 1))`, sodass die Liste über die 256
  Richtungen verteilt ist; der letzte Eintrag wird nie gewählt, und Richtung 255
  erreicht höchstens Index `count - 2`.

Quelle ist `AnimTypeExt::ProcessDestroyAnims` in
`src/Ext/AnimType/Body.cpp` (Phobos develop, Zeilen 8-73), erreicht über
`UnitClass_TakeDamage_Destroy @ 0x00737F6D` und
`UnitClass_Destroy_DestroyAnim @ 0x00738807`. Der letztere Hook überspringt die
Originalauswahl `Next() % count` bei `0x0073881D`; der Hook kehrt nach der
gemeinsamen Zeigerarbeit des Konstruktors bei `0x0073887E` zurück.

## Besitzer, Invoker und CreateUnit-Fakten

`SetAnimOwnerHouseKind(pAnim, killer, victimOwner, true)` gibt einem normalen
`DestroyAnim` den Besitzer des Opfers. Ein Animtyp mit `CreateUnit=` verwendet
stattdessen seinen `CreateUnit.Owner`-Selektor (Standard `Victim`); diese
Portierung wendet außerdem `CreateUnit.RemapAnim` auf den gewählten Besitzer an,
außer bei einer bereits besiegten Seite. Ein `MakeInfantry=`-`DestroyAnim` ohne
`CreateUnit=` verwendet seinen `MakeInfantryOwner` (Standard `Victim`) und ist
remappbar; bei beiden gewinnt `CreateUnit.Owner`. Invoker des Anims ist die zerstörte
Einheit, der Invoker-Besitzer ist das Opfer. `FromDeathUnit` wird immer gesetzt.
Ein `CreateUnit=`-Anim speichert `DeathUnitFacing` nur mit
`CreateUnit.InheritFacings=yes`; `DeathUnitHasTurret` (und die 16-Bit-
`DeathUnitTurretFacing`) nur mit `CreateUnit.InheritTurretFacings=yes` und einer
Einheit mit Turm.

VERA20K erzeugt noch keine `CreateUnit=`-Einheiten; die Fakten liegen am Anim
bereit, damit die spätere Erzeugungskette sie verbraucht.
`CreateUnit.Owner`/`MakeInfantryOwner`-`Killer`/`Invoker` fällt derzeit auf das
Opfer zurück, weil der gemeinsame Einheiten-Todesproduzent die tödliche Seite
nicht mitführt.

## Wo VERA20K es besitzt

- `rules/phobos_globals.rs` — `[General] DestroyAnim.Random`, Standard yes.
- `rules/object_type.rs` und `rules/native_processing/` — die nullbare
  Typ-Lesung und ihre verarbeitete Kopie.
- `sim/combat/destruction_effects.rs` — Auswahl, Besitzer- und
  Invoker-Schreiben des Unit-`Death_Explosion`.
- `sim/anim_class/object.rs` und `sim/anim_class/lifecycle.rs` — Speicherung,
  Serialisierung und Zustandshash der Todesfakten.

## Restpunkte

- Nur der Einheiten-Todesproduzent nutzt diese Auswahl. Flugzeuge spielen kein
  `DestroyAnim`; Gebäude behalten ihren eigenen `DestructionEffects`-Pfad und
  ihre Palettenzuweisung.
- Der Typ-Schlüssel wird für jeden TechnoType gelesen (wie bei Phobos), aber
  außerhalb des Einheiten-Todeszweigs liest ihn niemand.
- Der Schadens-Hook bei `0x00737F6D` läuft vor `Destroy()`, daher zieht ein Typ
  mit `Explosion=` bei Phobos `DestroyAnim` vor der Explosion. VERA zieht in
  seinem einen Einheiten-Todesproduzenten `Explosion=` zuerst; bei beiden
  Schlüsseln und einer mehrteiligen zufälligen `DestroyAnim` kann deshalb ein
  anderer Anim gewählt und der Zufallsstrom anders verbraucht werden.
- `CreateUnit.Owner=Killer`/`Invoker` und die `CreateUnit`-Erzeugung selbst sind
  getrennte Arbeit; die gespeicherten Richtungs- und Turmfakten sind sonst
  vollständig.
- Bei ausgeschaltetem Phobos bleiben die vorhandene `DestroyAnim`-Listenlesung
  und der originale Zufallsstrom unverändert.
