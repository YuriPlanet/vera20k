---
layout: default
title: "Fabrikbeschränkungen und der MultipleFactory-Bonus"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Fabrikbeschränkungen und der MultipleFactory-Bonus

Phobos erlaubt es einem Gebäude, nicht am `[General] MultipleFactory=`
Geschwindigkeitsbonus teilzunehmen, und einer Industrieanlage, ihren
Kostenrabatt nur auf einige Techno-Typen anzuwenden und die Zahl der
anrechnenden Anlagen eines Typs zu begrenzen.

```ini
[BUILDING]                         ; BuildingType, rulesmd.ini
ExcludeFromMultipleFactoryBonus=false   ; Boolean, Standard false

[PLANT]                            ; BuildingType, rulesmd.ini
FactoryPlant.AllowTypes=MTNK,Grizzly  ; TechnoType-Liste; leer erlaubt alle
FactoryPlant.DisallowTypes=HTNK       ; TechnoType-Liste; leer schließt nichts aus
FactoryPlant.MaxCount=-1              ; Ganzzahl, Standard -1 (unbegrenzt)
```

`ExcludeFromMultipleFactoryBonus` lässt das Gebäude aus der Zahl heraus, die
`MultipleFactory=` durchläuft. Überall sonst zählt es weiter: EVAs
Geldhinweis und die rohen Kategorie-Zähler der House bleiben erhalten. Der
Schlüssel wirkt nur bei einem `Factory=`-Gebäude; bei anderen Typen wird
diese Zahl nie gelesen.

Ein `FactoryPlant`-Typ mit einer nichtleeren `AllowTypes`- oder
`DisallowTypes`-Liste wird zur beschränkten Anlage. Er kommt nicht in das
gewöhnliche House+140-Produkt. Stattdessen durchläuft jeder bepreiste
Techno-Typ die beschränkte Liste: Ein nichtleeres `AllowTypes` muss das Ziel
enthalten, ein Treffer in `DisallowTypes` schließt es aus, und `MaxCount`
begrenzt, wie viele Gebäude desselben Typs für dieses Ziel zählen.
`MaxCount=0` deaktiviert den Typ, ein negativer Wert ist unbegrenzt. Der
Ares-`FactoryPlant.Multiplier` fließt weiterhin in das Ergebnis ein. Ein
Gebäude mit einer der Listen wird auch dann registriert, wenn
`FactoryPlant=` no ist: Phobos prüft nur die Listen und liest dann direkt die
Kostenbonusfelder des Gebäudes.

Beide Schlüssel sind Rules-Schlüssel, keine ART-Schlüssel. Ihr Vorhandensein
wählt Phobos, wenn das Spiel den Schalter auf Auto lässt; `[General]
Phobos=no` hält das Originalverhalten.

## Native Stellen

- Phobos `HouseClass_ExcludeFromMultipleFactoryBonus` bei `0x4FF9C9` und
  `0x4FFA99` (`src/Ext/House/Hooks.cpp:542-559`) aktualisiert die
  `Num*_NonMFB`-Zähler der House aus
  `BuildingTypeExt::ExcludeFromMultipleFactoryBonus`, wenn ein Gebäude eine
  House betritt oder verlässt.
- Phobos `HouseClass_GetFactoryCount` bei `0x500910`
  (`Hooks.cpp:561-573`, Skip `0x50095D`) liefert
  `HouseExt::GetFactoryCountWithoutNonMFB`, das den passenden
  `Num*_NonMFB`-Wert abzieht und bei null abschneidet
  (`src/Ext/House/Body.cpp:515-558`). VERA liest dieses Ergebnis nur in
  `factory::time_to_build_inputs` (`factory_world.rs`); die rohen Zähler
  bleiben für EVA.
- Phobos `BuildingClass_Unlimbo_FactoryPlant` bei `0x441501`
  (`src/Ext/Building/Hooks.cpp:433-450`, Skip `0x441553`) legt ein Gebäude
  mit einer der Ziellisten in `HouseExt::RestrictedFactoryPlants` statt in die
  gewöhnliche House+140-Liste.
- Phobos `BuildingClass_Captured_FactoryPlant1/2` bei `0x448A31` und
  `0x449149` (`Hooks.cpp:452-495`) entfernen es aus der alten House und
  fügen es der neuen hinzu.
- Phobos `TechnoTypeClass_CostOf_FactoryPlant` bei `0x711F39` und
  `TechnoTypeClass_RefundAmount_FactoryPlant` bei `0x711FDF`
  (`src/Ext/TechnoType/Hooks.cpp:98-124`) multiplizieren den
  FactoryPlant-Faktor auf dem Stack mit
  `HouseExt::GetRestrictedFactoryPlantMult`, bevor die native Kosten- bzw.
  Erstattungsformel ihn liest.
- `GetRestrictedFactoryPlantMult` (`src/Ext/House/Body.cpp:560-609`)
  durchläuft die beschränkte Liste der Reihe nach, wendet
  `FactoryPlant.MaxCount` je `ArrayIndex` an, prüft
  `AllowTypes`/`DisallowTypes`, multipliziert den passenden `*CostBonus` und
  liefert `1.0 - (1.0 - mult) * TechnoTypeExt::FactoryPlant_Multiplier`.
- VERA hält die Regeln in `ObjectType` (`exclude_from_multiple_factory_bonus`,
  `factory_plant_allow_types`, `factory_plant_disallow_types`,
  `factory_plant_max_count`), die Liste in
  `HouseBaseState::restricted_plants` und den Zielfaktor in
  `HouseCostFactors::restricted_factory_plant`. `Simulation::cost_of`,
  `type_refund`, die Kosten der Kill-Erfahrung und die Erstattungspfade
  rufen `HouseState::cost_factors_for(object)` auf, sodass derselbe Faktor
  jeden Produktionspreis erreicht.

## Restpunkte

- `FactoryPlant.MaxCount` zählt nur die beschränkte Liste. Unbeschränkte
  Anlagen behalten ihr gewöhnliches House+140-Produkt und werden von diesem
  Schlüssel nicht begrenzt.
- Phobos speichert `FactoryPlant_Multiplier` als `float`; VERAs Ares-Feld ist
  binary64 und wird in der Endformel auf binary32 verengt. Werte, die dabei
  niedrige Bits verlieren, können um eine f32-ULP von Phobos abweichen.
- Ein `FactoryPlant.AllowTypes`- oder `DisallowTypes`-Eintrag, der keinen
  registrierten Techno-Typ nennt, trifft nie zu und lässt die Anlage für
  dieses Ziel wirkungslos.
- Das Kostengewicht der RA2-KI-Basisverteidigung und die
  Force-Value-Buchhaltung der House bepreisen weiterhin mit dem
  House-weiten Faktor, der vor dem Zieltyp erfasst wurde. Eine beschränkte
  Anlage ändert damit Spielerpreise, Erstattungen und Kill-Erfahrung, aber
  nicht diese beiden KI-Zählungen.
