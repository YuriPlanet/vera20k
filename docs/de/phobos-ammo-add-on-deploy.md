---
layout: default
title: "Munition beim Entfalten und Einfalten eines SimpleDeployer-Fahrzeugs"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Munition beim Entfalten und Einfalten eines SimpleDeployer-Fahrzeugs

Jeder VERA20K-Build enthält diese Phobos-Funktion. Regeln, Modus oder Karte schalten den Phobos-Schalter über diesen Schlüssel oder über `[General] Phobos=yes` ein; mit Originaldaten bleibt er aus und die Munition eines SimpleDeployers bleibt unverändert.

Originale Einheiten mit `IsSimpleDeployer=yes` behalten ihre Munition beim Entfalten und Einfalten. Ein Fahrzeugtyp kann eine vorzeichenbehaftete Änderung vorgeben, die beide abgeschlossenen Übergänge anwenden. Das Ergebnis bleibt zwischen 0 und der Höchstmenge des Typs; entfaltet sich das Fahrzeug zugleich über Ares `Convert.Deploy`, gilt `Ammo=` des Zieltyps als Obergrenze.

```ini
[VehicleTypes]
0=MCV
[MCV]
IsSimpleDeployer=yes
Ammo=5                     ; Höchstmenge
Ammo.AddOnDeploy=2         ; Ganzzahl, Standard 0
```

- `[VehicleType] Ammo.AddOnDeploy=` (Ganzzahl, Standard 0): die vorzeichenbehaftete Munitionsänderung, wenn ein Entfalten oder Einfalten abgeschlossen ist. Derselbe Wert wird bei beiden Übergängen addiert, denn Phobos' Einfalt-Hook ruft denselben Helfer ohne Vorzeichenumkehr auf. Der Wert 0 ändert nichts.
- Die Menge wird auf `0..=Ammo=` begrenzt, mit vorzeichenbehafteter Arithmetik. Ein positiver Wert kann daher auch beim Einfalten auffüllen.
- Nur ein Fahrzeugtyp liest den Schlüssel. Phobos speichert ihn in `UnitTypeExt`; ein Infanterie-, Flugzeug- oder Gebäudetyp mit demselben Schlüssel wird ignoriert, und der ignorierte Schlüssel schaltet den Phobos-Schalter nicht ein.
- Mit `[General] Phobos=no` oder dem Optionsschalter **Off** bleibt der Schlüssel im Typ erhalten, wirkt aber nicht. `yes` oder ein Schlüssel an einem Fahrzeugtyp schaltet ihn ein.
- Ein abgeschlossenes Entfalten oder Einfalten, dessen Menge sich tatsächlich ändert, startet die native `StartReloading`-Uhr (`0x006FB080`). Ein auf den alten Wert begrenzter No-Op startet sie nicht. Die Munitions-Pips lesen den Live-Wert, daher ist keine eigene Neuzeichnen-Markierung nötig.
- Ares `Convert.Deploy` liefert die Obergrenze nur beim Entfalten und nur, solange Ares die Umwandlung ausführen kann. `Ammo=` des Zieltyps gilt nur, wenn es nichtnegativ ist; ein negativer Wert fällt für diese Begrenzung auf den aktuellen Typ zurück, entsprechend Phobos' `maxAmmoOverride >= 0`-Prüfung. Die Änderung wird vor der Umwandlung angewendet, sodass eine danach scheiternde Umwandlung die Änderung behält, wie bei Phobos. Die eigene Kapazitätsübertragung der Umwandlung läuft danach weiter; ein Zieltyp mit `Ammo=-1` endet daher beim nativen Wert für unbegrenzte Munition. VERA20K bildet Phobos' `Mark(MarkType::Change)` nicht separat nach, weil die Darstellung den Munitionseigner direkt liest.
- Ein **aktueller** Typ mit `Ammo=-1` ist die originale Darstellung unbegrenzter Munition. Phobos' `std::clamp(0, -1)` hat einen undefinierten Bereich; VERA20K legt ihn als Obergrenze 0 fest, sodass die Menge auf 0 landet statt zu umlaufen. Das ist ein dokumentierter Rest, kein Originaldatenpfad.

## Native Stellen

- Schlüssel und Standard: Phobos `src/Ext/UnitType/Body.cpp` liest `Ammo.AddOnDeploy` in `UnitTypeExt::Ammo_AddOnDeploy`; `src/Ext/UnitType/Body.h` gibt den Standard 0 vor.
- Änderung: Phobos `UnitExt::HandleOnDeployAmmoChange` (`src/Ext/Unit/Body.cpp`) kehrt bei 0 zurück; sonst nimmt es `Ammo=` des optionalen Zieltyps oder des aktuellen Typs, berechnet `original + add`, begrenzt auf `0..=maxAmmo` und ruft `StartReloading()` sowie `Mark(MarkType::Change)` nur bei geänderter Menge auf.
- Entfalten: `DEFINE_HOOK(0x739AC0, UnitClass_SimpleDeployer_Deploy, 0x6)` in `src/Ext/Unit/Hooks.SimpleDeployer.cpp` (Rücksprung `0x739CC3`). Nachdem `UnitClass::Deployed` true geworden ist, löst es `Ammo=` des Ares-`Convert.Deploy`-Typs auf, ruft den Änderungshelfer und spielt danach `DeploySound`.
- Einfalten: `DEFINE_HOOK(0x739CD0, UnitClass_SimpleDeployer_Undeploy, 0x6)` (Rücksprung `0x739EBD`). Nachdem `Deployed` false geworden ist, ruft es denselben Helfer mit `Ammo=` des aktuellen Typs als Obergrenze und spielt danach `UndeploySound`.
- VERA20K wendet die Änderung nach dem `Deployed`-Schreiben des abgeschlossenen Übergangs und vor dem Entfalt-/Einfalt-Sound an, damit eine folgende Umwandlung die geänderte Menge sieht.
- Quellen: `src/Ext/UnitType/Body.cpp`, `src/Ext/UnitType/Body.h`, `src/Ext/Unit/Body.cpp` und `src/Ext/Unit/Hooks.SimpleDeployer.cpp`.

## Zuständigkeit in VERA20K

- `rules/object_type.rs`: `ObjectType::ammo_add_on_deploy`, Konstruktorstandard 0.
- `rules/object_type/reader.rs`: der fahrzeugtypspezifische `phobos_read` von `Ammo.AddOnDeploy`.
- `rules/ruleset/country_side.rs`: `ammo_add_on_deploy_for` verlangt sowohl `phobos()` als auch einen Fahrzeugtyp.
- `sim/ammo.rs`: `TechnoAmmo::change_for_deploy` addiert sättigend und begrenzt auf `0..=maximum`; `max` bleibt für das spätere Ares `change_type_capacity`.
- `sim/unit_simple_deploy.rs`: `update_unit_simple_deploy` vermerkt den abgeschlossenen Übergang; `apply_deploy_ammo_change` löst die Obergrenze auf, wendet die Änderung an und startet bei echter Änderung `StartReloading`.
- `rules/ruleset/config_hash.rs`: `phobos-ammo-add-on-deploy-v1`, nur bei eingeschaltetem Phobos und mindestens einem Fahrzeugtyp mit einem ungleich null gesetzten Wert.
