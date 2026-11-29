---
layout: default
title: "Optionaler Ares-Sprengkopf, Techno- und KI-Reste"
lang: de
---

# Optionaler Ares-Sprengkopf, Techno- und KI-Reste <a id="optional-ares-warhead-techno-and-ai-residuals"></a>

[English](../ares-warhead-residuals.md) · [简体中文](../zh-CN/ares-warhead-residuals.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build führt diese aus, wenn das Spiel Ares spielt ([Ares](ares.md)); Andere Spiele behalten ihr Verhalten. Dies sind die kleinen Mechanismen, die die Phase-1-Übergabe zwischen den Ketten hinterlassen hat.

```ini
[General]
TeamRetaliate=yes          ; a formed AI team takes its attacker as its focus
CanMakeStuffUp=yes         ; April fools: Rules redrawn, infantry panic
[GAPILL]                   ; BuildingType
AIInnerBase=yes            ; the AI places it with the inner-base key
EVA.Lost=EVA_StructureSold ; spoken when the player's building dies
[E1]                       ; TechnoType
EVA.Lost=none              ; a Foot loss stays silent (default EVA_UnitLost)
DontScore=yes              ; ... as does any DontScore/Insignificant type
```

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `sim/game_entity/emp.rs`: `ares_cell_spread_items`, der eine Port von getCellSpreadItems (`10076660`) mit includeInAir, die applyIronCurtain (`10052890`), applyAttachedEffect (`10052700`) und CreateEMPulse (`10062240`) alle übergeben: die Zellenlisten, dann jedes FootClass-Objekt, dessen Location innerhalb von `CellSpread * 256` liegt und dessen GetHeight über 0 liegt; Der abschließende GetCoords-Test halbiert die Distanz eines Flugzeugs in der Luft.
- `sim/powered_by.rs`: EnableEMPEffect2 (`10062980`) nimmt einen Fuß aus seinem Team (`leave_team`, `0x006EA870`), wählt ein ausgewähltes Opfer nach Deaktivieren erneut aus und führt updateSpawnManager (`10063070`) und SuspendWork des Slave-Managers aus; DisableEMPEffect2 (`10062650`) führt updateSpawnManager und ResumeWork aus. updateSpawnManager-Tasten auf dem EMP-Zähler (Techno+0x504), sodass eine PoweredBy-Deaktivierung allein die Spawn-Timer fortsetzt und nicht pausiert, wie in Ares. TechnoExt::Destroy (`10044300`) ist `ares_techno_destroy`.
- `sim/team_script_vm/team_ai.rs`: TeamClass_AttackedBy_Retaliate (`1003A180`, Haken `0x6EB432`) ersetzt den toten Schwanz von `TeamClass::Took_Damage @ 0x006EB380`. IsCloseEnoughToAttackCoords (vt+0x3B0, `0x006F7930`) ist CanFireAt der Zelle in den GetCoords des Zentrums mit der Wahl von SelectWeapon (`techno_can_fire_at_target`).
- `sim/ai_base_site.rs`: HouseClass_FindPlaceToBuild_Evaluate (`10023860`, Hook `0x506306`): `AIInnerBase.Get(CloakGenerator)` wählt den inneren Basisschlüssel aus (`0x00506329..0x0050640D`, `SiteKey::InnerBase`): den Sqrt_Approx-Abstand des Zellzentrums von der Basis- oder Startzellenkoordinate.
- `sim/combat/techno_death.rs`: FootClass_Destroyed (`10049080`, Hook `0x4D98C0`) in `death_announcement_event`: DontScore, Insignificant und Spawned sind stumm, die Zeile ist `EVA.Lost` des Typs (ein nie an den EVA-Katalog gebundener Regelsatz nimmt `EVA_UnitLost` von Initialize an), und es wird abgespielt, unabhängig davon, ob das Radarereignis zugelassen ist oder nicht (`app/match_runtime/sound_dispatch.rs`). BuildingClass_Destroyed_UnitLost (`10013F10`, Hook `0x44D760`) leitet `building_death_announcement`, den einen Port von `BuildingClass::Death_Announcement @ 0x0044D760`, den die temporäre Löschung und unter Ares BuildingClass_ReceiveDamage_Destroyed (`10014520`, Hook `0x44266B`, nach DestructionEffects) aufruft.
- `sim/ares_make_stuff_up.rs`: CanMakeStuffUp. ValidateThings (`100677B0`, Hook `0x687C16`) läuft ab `finalize_scenario_post_map` nach dem Secret Lab-Durchlauf in jedem Modus: seine 25 bis 28 Regelzüge plus die zehn Züge des „Gremlins“-Shuffle des Protokolls, in der DLL-Befehl, gespeichert als `AresMadeUpRules` (gespeichert mit der Simulation und in ihrem Status-Hash). LogicClass_Update_1000 (`100680F0`, Hook `0x55AFB3`) leitet die Logik des Master-Frames: Bei jedem 90. Frame zieht jede stehende InfantryClass-Reihe `RandomRanged(0, 99)` (unter 8 Panic `0x00521C10`, unter 12 UnPanic `0x00521C40`), und ein Fallschirmspringer über 415 Leptonen lässt seinen Baldachin fallen und fällt als Bombe mit FallRate 0.
- `sim/game_entity/emp.rs`: Die EMP-Lieferung (`10062320`) nimmt jetzt Fly- und Jumpjet-Opfer und Spawner auf; enableEMPEffect (`10062B40`) führt updateSpawnManager mit dem Feuerwerfer aus, sodass der Raketenkill live ist ([ares-emp.md](ares-emp.md)).

## Haken <a id="hooks"></a>

| Haken | Ares.dll | Name | Disposition |
|---|---|---|---|
| (Helfer) | `10076660` | Helfer::Alex::getCellSpreadItems | portiert: der In-Air-FootClass-Pass und die Halbdistanz |
| (Helfer) | `10062980` | EMPulse::EnableEMPEffect2 | portiert: Team-, Neuauswahl-, Spawn- und Slave-Updates |
| (Helfer) | `10062650` | EMPulse::DisableEMPEffect2 | portiert: Spawn- und Slave-Updates; Seine Fußwiederherstellung ist der Besitzer des EMP-Schwanzes |
| (Helfer) | `10063070` | EMPulse::updateSpawnManager | portiert |
| `6EB432` | `1003A180` | TeamClass_AttackedBy_Retaliate | portiert |
| `506306` | `10023860` | HouseClass_FindPlaceToBuild_Evaluate | portiert (ein Spiel ohne Ares behält den normalen Schlüssel für `CloakGenerator=`) |
| `4D98C0` | `10049080` | FootClass_Destroyed | portiert |
| `44D760` | `10013F10` | BuildingClass_Destroyed_UnitLost | portiert |
| `44266B` | `10014520` | BuildingClass_ReceiveDamage_Destroyed | portiert |
| `51E748` | `10049710` | InfantryClass_GetActionOnObject_NoSelfGuardArea | portiert: `Simulation::infantry_healer_guards_itself` |
| `687C16` | `100677B0` | CanMakeStuffUps Regeln für die Randomisierung | portiert: Werte zeichnen und speichern; Verbraucher Rest, unten |
| `55AFB3` | `100680F0` | LogicClass_Update_1000 | portiert |
| `6FFEC0` | `10056D30` | TechnoClass_GetActionOnObject_IvanBombsA | portiert: `Simulation::bomb_detonate_action`, vor den Berserker- und Warp-Ausgängen gefragt ([ares-ivan-bomb-abductor.md](ares-ivan-bomb-abductor.md)) |

## Reste <a id="residuals"></a>

- Regelleser von `CanMakeStuffUp`: `AresMadeUpRules` beantwortet jeden Wert, den die DLL geschrieben hat (VeteranRatio, BuildSpeed, BuildupTime, RefundPercent, GrowthRate, Stray, FlightLevel, beide Fallraten, die drei Besatzungen, HoverHeight, WindDirection, MaximumQueuedObjects, MaxWaypointPathLength, CruiseHeight, vier Farben, PoseDir, DeployDir, Gravity, IvanTimedDelay, PlayerAutoCrush, PlayerReturnFire, PlayerScatter), aber die ~110 Rust-Leseseiten, viele in kostenlosen Funktionen ohne die Simulation, lesen immer noch die verfassten Regeln. Auslöser: `CanMakeStuffUp=yes`, gesetzt durch keine Einzelhandels-INI. Wirkung: Die erstellten Werte bleiben in Kraft; Die Auslosungen, ihre Befehl und der Infanteriepass stimmen mit der DLL überein.
- EMP: Zaunneuberechnung eines LaserFencePost ([ares-emp.md](ares-emp.md)); Alle Foot Mover, Tunnel und ein gelandeter Flugzeug-Fly-Spin sind inbegriffen, und jedes EMP-anfällige Gebäude ist abgedeckt.
