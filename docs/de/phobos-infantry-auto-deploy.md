---
layout: default
title: "Optionales Phobos InfantryAutoDeploy"
lang: de
---

# Optionales Phobos InfantryAutoDeploy <a id="optional-phobos-infantryautodeploy"></a>

[English](../phobos-infantry-auto-deploy.md) · [简体中文](../zh-CN/phobos-infantry-auto-deploy.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um computergesteuerte GI-ähnliche Infanterie bei einem Angriff einzusetzen, wie sie es in Alarmstufe Rot 2 getan haben.

```ini
[General]
InfantryAutoDeploy=false  ; boolean, default no

[SOMEINFANTRY]            ; InfantryType
InfantryAutoDeploy=       ; boolean, defaults to [General]
```

`InfantryClass::Approach_Target @ 0x00522340` teilt sich auf das aktuelle Doing auf: 27..30 Nimm den entfalteten Arm bei `0x00522378`, jeder andere Wert führt den Fußkörper bei `0x0052236E` aus und kehrt bei `0x00522373` zurück. Bei dieser Rückkehr befand sich früher die Einsatzprüfung von RA2, weshalb die KI-Infanterie „Yuri's Revenge“ den Einsatz einstellte. Der Haken `InfantryClass_ApproachTarget_InfantryAutoDeploy` ersetzt ihn durch einen Sprung zurück in `0x00522378`, sodass der nicht eingesetzte Mann den Arm bei `0x00522434` laufen lässt, sobald der Fußkörper fertig ist.

Dieser Arm hält die Tore des Eingeborenen unverändert: ein Computerhaus (`0x00522378..0x00522386`), `Deployer=`/`DeployFire=`, eine Nicht-`AreaFire=`-Waffe im `DeployFireWeapon=`-Slot, ein CanFireAt in Reichweite damit und das Null-No-Move-Argument des Anrufers. Eine sich bewegende Lokomotive wird angehalten (`ILocomotion+0x48`, deren eigener `+0x54C` Callback zuerst ausgeführt wird), die Infanterie `+0x6E4` bis zum Einsatz ist bewaffnet und ein Szenario `RandomRanged(0, 2)` wird gezeichnet und verworfen (`0x0052249C..0x005224C1`); Ein gestoppter fordert ungezwungen `Do_Action(27)` an. CanFireAt antwortet mit „true“ für ein Null-Ziel (`0x006F77BB`), sodass ein Mann, dessen „Target the Foot“-Körper gerade das Ziel erreicht hat, auch das Reichweitentor passiert.

Quelle: `src/Ext/Infantry/Hooks.cpp`, `src/Ext/InfantryType/Body.cpp` und `src/Ext/Rules/Body.cpp` (von TaranDahl).

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ruleset.rs` — `[General] InfantryAutoDeploy` und `RuleSet::infantry_auto_deploy_for`.
- `rules/object_type.rs` – der Schlüssel pro Typ, nur für `InfantryTypes` lesbar.
- `sim/movement/foot_approach.rs` – `approach_target` gibt `approach_infantry_deploy_arm` ein, den einen Port von `0x00522378..0x005224C6`, den der Retail-Doing-27..30-Eintrag ebenfalls verwendet, nach dem Fußkörper, wenn der Schlüssel als wahr aufgelöst wird.

## Reste <a id="residuals"></a>

- Die Bereitstellungsanforderung selbst gehört dem vorhandenen `Do_Action(27)`-Eigentümer. Der Arm entscheidet nur, wann er fragt.
- Ein Test der Einzelhandelsregeln treibt den Einsatz eines stillen Computer-GI voran; Der bewegliche Arm (Stop, Pending Deploy, RandomRanged) folgt den genannten Anweisungen ohne Test.
- `Get_MissionControl` bei `0x005224A8` liefert nur einen Zeiger, den der Arm verwirft, hat also keinen Port.
