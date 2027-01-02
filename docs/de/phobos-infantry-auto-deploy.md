---
layout: default
title: "Optionales Phobos InfantryAutoDeploy"
lang: de
---

# Optionales Phobos InfantryAutoDeploy

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Erweiterung ist in jedem Build enthalten und wird aus den Spieldaten über den Phobos-Schalter aktiviert. Sie lässt computergesteuerte GI-ähnliche Infanterie bei einem Angriff den Einsatz ausführen, wie in Alarmstufe Rot 2. Mit Retail-Regeln, in denen keiner der Schlüssel gesetzt ist, bleibt der automatische Wiedereintritt nach dem Fußkörper wie in Yuri's Revenge tot; der Zweig selbst bedient weiterhin den eingesetzten Doing-27..30-Eintrag.

```ini
[General]
InfantryAutoDeploy=false  ; boolean, default no

[SOMEINFANTRY]            ; InfantryType
InfantryAutoDeploy=       ; boolean, defaults to [General]
```

`InfantryClass::Approach_Target @ 0x00522340` teilt sich auf das aktuelle Doing auf: 27..30 nehmen den entfalteten Zweig bei `0x00522378`, jeder andere Wert führt den Fußkörper bei `0x0052236E` aus und kehrt bei `0x00522373` zurück. Bei dieser Rückkehr befand sich früher die Einsatzprüfung von RA2, weshalb die KI-Infanterie „Yuri's Revenge“ den Einsatz einstellte. Der Haken `InfantryClass_ApproachTarget_InfantryAutoDeploy` ersetzt ihn durch einen Sprung zurück in `0x00522378`, sodass der nicht eingesetzte Mann den Zweig bei `0x00522434` laufen lässt, sobald der Fußkörper fertig ist.

Dieser Zweig hält die Tore des nativen Codes unverändert: ein Computerhaus (`0x00522378..0x00522386`), `Deployer=`/`DeployFire=`, eine Nicht-`AreaFire=`-Waffe im `DeployFireWeapon=`-Slot, ein CanFireAt in Reichweite damit und das Null-No-Move-Argument des Aufrufers. Eine sich bewegende Locomotor wird angehalten (`ILocomotion+0x48`, deren eigener `+0x54C` Rückruf zuerst ausgeführt wird), die Infanterie `+0x6E4` bis zum Einsatz ist scharf und ein Szenario `RandomRanged(0, 2)` wird gezeichnet und verworfen (`0x0052249C..0x005224C1`); ein gestoppter fordert ungezwungenes `Do_Action(27)` an. CanFireAt antwortet mit „true“ für ein Null-Target (`0x006F77BB`), sodass ein Mann, dessen Fuß-Rumpf gerade das Ziel erreicht hat, auch das Reach-Gate passiert.

Quelle: `src/Ext/Infantry/Hooks.cpp`, `src/Ext/InfantryType/Body.cpp` und `src/Ext/Rules/Body.cpp` (von TaranDahl).

## Wo VERA20K es besitzt

- `rules/ruleset.rs` — `[General] InfantryAutoDeploy`, über `phobos_read` gelesen, damit der Schlüssel den Schalter öffnet, und `RuleSet::infantry_auto_deploy_for`, das zusätzlich den Schalter verlangt.
- `rules/object_type.rs` – der Schlüssel pro Typ, nur für `InfantryTypes` und nur über `phobos_read` lesbar.
- `sim/movement/foot_approach.rs` – `approach_target` gibt `approach_infantry_deploy_arm` ein, den einen Port von `0x00522378..0x005224C6`, den der Retail-Doing-Eintrag 27..30 ebenfalls verwendet, nach dem Fußkörper, wenn der Schlüssel als wahr aufgelöst wird.

## Kompatibilitätshinweise

- Die Bereitstellungsanforderung selbst gehört dem vorhandenen `Do_Action(27)`-Eigentümer. Der Zweig entscheidet nur, wann er fragt.
- Tests der Retail-Regeln treiben den Einsatz eines stillen Computer-GI und den beweglichen Zweig (Stop, Pending Deploy, ein RandomRanged(0,2)-Zug) voran.
- `Get_MissionControl` bei `0x005224A8` liefert nur einen Zeiger, den der Zweig verwirft, hat also keinen Port.
