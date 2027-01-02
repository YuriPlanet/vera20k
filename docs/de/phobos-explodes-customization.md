---
layout: default
title: "Benutzerdefiniertes Explosionsverhalten"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional: Benutzerdefiniertes Explosionsverhalten (Phobos)

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im
Zweifel gilt das englische Original.*

Jeder VERA20K-Build enthält diese Erweiterung. Sie wirkt, wenn das Spiel als
Phobos-Spiel läuft (`RuleSet::phobos()`): `[General] Phobos=yes` schaltet sie
ein, ebenso die beiden Schlüssel selbst.

```ini
[General]
Explodes.KillPassengers=true      ; Boolean, Standard true
Explodes.DuringBuildup=true       ; Boolean, Standard true

[SOMETECHNO]                      ; TechnoType
Explodes.KillPassengers=          ; erbt von [General]

[SOMEBUILDING]                    ; BuildingType
Explodes.DuringBuildup=           ; erbt von [General]
```

`Explodes.KillPassengers=false` lässt die Passagiere am Leben, wenn ein Objekt
mit `Explodes=yes` zerstört wird: Die eingebettete KillPassengers-Schleife im
Todeszweig wird übersprungen, die Todeswaffe des Typs feuert weiterhin. Ein
Transport, der Passagiere aussteigen lassen kann, folgt dem normalen
Ausstiegspfad eines sterbenden Fahrzeugs; die Passagiere verlassen das Wrack
unter den üblichen Zell- und Unlimbo-Prüfungen. Der Schlüssel ändert weder
Typen mit `Explodes=no` noch Abstürze oder andere Aufrufer von
KillPassengers.

`Explodes.DuringBuildup=false` gilt für ein Gebäude, dessen aktuelle Mission
`Construction` oder `Selling` ist. Der Todeszweig behandelt es wie
`Explodes=no`: KillPassengers und `Fire_Death_Weapon` werden übersprungen.
Maßgeblich ist die aktuelle Mission beim tödlichen Treffer, nicht der Zustand
der `Buildup`-Animation. Ein fertig gebautes und nicht verkauftes Gebäude
behält das normale `Explodes=`-Verhalten.

Beide Schlüssel erben von `[General]`, dessen Standard true ist; der Wert des
Typs überschreibt den globalen. Bei ausgeschaltetem Phobos-Schalter lesen die
beiden Zugriffsfunktionen die Schlüssel nicht, und der unveränderte
Standard-Tod läuft.

Mit aktivem Phobos detoniert eine Todeswaffe außerdem am Ort ihres Besitzers
(`0x0070D77F`): Die Animation richtet sich nach dem Gelände dort, ein ins Wasser
stürzendes Flugzeug nutzt also `SplashList=` des Gefechtskopfs, und Splitter
starten von dort. Das Original bewegt das Geschoss der Todeswaffe nie vom
Kartenursprung weg und liest dort Gelände und Startpunkt der Splitter.

Ein zerstörtes Gebäude mit `TargetCoordOffset=` (in den Originalregeln die drei
Werften) explodiert an diesem Punkt, an dem auch Schüsse es treffen, statt in
seiner Mitte. Schiffe dort nehmen den Schaden.

## Native Stellen

Phobos `TechnoClass_ReceiveDamage_Explodes` bei `0x702603`
(`src/Ext/Techno/Hooks.ReceiveDamage.cpp`) springt für den Passagierschlüssel
zu `SkipKillingPassengers` `0x702669` und für ein im Bau oder Verkauf
befindliches Gebäude zu `SkipExploding` `0x702672`. Der zweite Sprung
überspringt auch `Fire_Death_Weapon`. Trümmer entstehen vor `0x702603`, und
`BuildingClass::DestructionEffects` liest `Explodes=` getrennt; beides bleibt
wie in Phobos.

Die Typwerte sind `TechnoTypeExt::Explodes_KillPassengers` und
`BuildingTypeExt::Explodes_DuringBuildup` (`Nullable<bool>`, gelesen in
`src/Ext/TechnoType/Body.cpp` und `src/Ext/BuildingType/Body.cpp`). Die globalen
Werte sind `RulesExt::Explodes_KillPassengers` und
`RulesExt::Explodes_DuringBuildup`, gelesen in `src/Ext/Rules/Body.cpp` und in
`src/Ext/Rules/Body.h` mit true initialisiert.

Mit aktivem Phobos wird eine bereits verlorene Einheit beim Fallen oder Sinken
nicht noch einmal zerstört (`0x005F53AA`, `0x004D7431`). Im Original löst jeder
weitere Treffer auf ein fallendes Wrack oder ein sinkendes Schiff den Tod erneut
aus, mit Explosion, Trümmern, Klängen und Todeswaffe.

## Zuständigkeit in VERA20K

- `rules/ruleset/general.rs` — die beiden `[General]`-Felder, Standard true.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — die nullbaren Werte
  pro Typ.
- `rules/object_type/queries.rs` — der wirksame Wert: Typwert, sonst global,
  und true bei ausgeschaltetem Phobos.
- `sim/combat/death_plan.rs` — die `Construction`/`Selling`-Sperre für das
  `Explodes`-Bit des Todeszweigs.
- `sim/combat/receiver_death.rs` — die KillPassengers-Sperre vor der
  Todeswaffe.
- `rules/ruleset/config_hash.rs` — globale und typbezogene Werte gehen in den
  Mehrspieler-Regelhash ein, solange Phobos läuft und ein Wert vom Standard
  abweicht.

## Kompatibilitätshinweise

- `Explodes.KillPassengers` sperrt nur die eingebettete Passagierschleife des
  Todeszweigs (`0x00702603..0x00702667`). `ObjectClass::UnInit`, ein Absturz
  und eine zu hoch fliegende Einheit behalten ihre eigenen
  KillPassengers-Aufrufer.
- `Explodes.DuringBuildup` sperrt denselben Todeszweig; die Trümmer darüber
  sowie die Zerstörungsanimationen und die Todeszündschnur des Gebäudes bleiben
  erhalten, wie in Phobos.
- Von einem nicht explodierenden Transport freigegebene Passagiere durchlaufen
  weiterhin die normalen `Can_Enter_Cell`- und Unlimbo-Prüfungen; ein
  verweigerter Ausstieg tötet sie.
