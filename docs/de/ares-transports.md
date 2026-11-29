---
layout: default
title: "Optionale Ares-Transporte, Nutzlasten und Umbauten"
lang: de
---

# Optionale Ares-Transporte, Nutzlasten und Umbauten <a id="optional-ares-transports-payloads-and-conversions"></a>

[English](../ares-transports.md) · [简体中文](../zh-CN/ares-transports.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Jeder Build führt diese Erweiterungen aus, wenn das Spiel Ares ([Ares](ares.md)) spielt; Bei anderen Spielen ist das nicht der Fall.

```ini
[APC]
Passengers=5
InitialPayload.Types=E1,ENGINEER
InitialPayload.Nums=4,1

[DEPLOYER]
IsSimpleDeployer=yes
Convert.Deploy=DEPLOYED
```

## Portiert <a id="ported"></a>

- `InitialPayload.Types` (TechnoTypeExt +0x104, ValueableVector<TechnoTypeClass*> 1000EDD0, nur suchen) und `InitialPayload.Nums` (+0x110, ValueableVector<int> 1000ED00), gelesen nach `Operator` (`rules/ares_techno_type.rs`). Ein Objekt erstellt seine Nutzlast einmal, `TechnoExt::ExtData::CreateInitialPayload` 10043C10 (`sim/ares_transports.rs`):
  - FootClass::Unlimbo schafft es für eine Einheit oder ein Flugzeug (FootClass_Put_InitialPayload 100491B0, Hook 0x4D718C, `world/lifecycle.rs`), BuildingClass::Place hinter der freien Einheit für ein Gebäude (BuildingClass_Place_InitialPayload 10048EB0, Hook 0x446EE2, `building_art.rs`).
  - PayloadCreated (TechnoExt +0x9E) ist der Status pro Objekt (`InitialPayloadState`, gespeichert, gehasht, solange ausstehend). TechnoClass_Init_1 (1004A530, Hook 0x6F407D) legt es für ein Objekt fest, das innerhalb des A8E7AC-Bereichs nach Frame 0 (`world/world_spawn/construction.rs`) erstellt wurde.
  - Freie Slots, die Anzahl pro Eintrag (letzte Zählung wird wiederholt, 1 ohne, signierte Obergrenze), der Gebäudetyp/Flugzeugtyp-Übersprung und die Bauregel nur für Infanterie folgen der DLL. Eine Garnison fügt Besatzer hinzu und erneuert ihre Bedrohung; ein Absorber markiert die absorbierte Infanterie; ein anderes Gebäude hört HALLO und führt es dann mit AbortMotion durch CargoClass; Ein Fußtransporter legt den Standort des Fahrers fest, erstellt einen OpenTopped-Fahrer (SetInOpenTransport 0x710470, der seinen Befehle auf Guard zurücksetzt), dann Transporter und AddPassenger mit deaktiviertem VoicesEnabled (kein EnterTransportSound; ein Gunner-Transporter nimmt seinen Schützen mit).
- `Convert.Deploy` (+0x60C): UnitClass_Mi_Unload_SimpleDeployer 1004C070 (Hook 0x73DE90) konvertiert einen bereitgestellten einfachen Deployer an Ort und Stelle (ConvertToType 10043650, `Simulation::convert_techno_type`) und löscht Deployed; Das Entladen jedes einfachen Deployers wartet dann (Rückgabe 1 bei 0x73E5B1), während sich sein Bewegungsapparat bewegt (`sim/unit_simple_deploy.rs`).
- Räumung des Krankenhauses/der Waffenkammer: `BuildingExt::KickOutHospitalArmory` 10012920 hat einen Besitzer (`Simulation::ares_kick_out_hospital_armory`), aufgerufen von Mission_Unload (100145B0, Hook 0x44D8A1, früher portiert), jedem Sell_Back (10016970, Hook 0x447113, `production/production_sell.rs`) und ChangeOwner, bevor der Besitzer wechselt (100163B0, Hook 0x448277, `world/mod.rs`). Die Prismen- und Bombenteile der letzten beiden gehören zu [ares-prism-forwarding.md](ares-prism-forwarding.md).

- Carryall trägt die Standard-Carryall-Kette (`sim/aircraft/carryall.rs`): `Carryall.Allowed` (TechnoTypeExt +0x2F8, Nullable<bool>) und `Carryall.SizeLimit` (+0x2FC, Nullable<int>), lesen Sie nach `ClonedAs`, entscheiden Sie über `TechnoTypeExt::ExtData::CarryallCanLift` 1003D9E0 (`Simulation::ares_carryall_can_lift`): kein Parasit auf der Einheit, es ist `Carryall.Allowed` sonst weder `Organic=` noch `NonVehicle=` und sein `Size=` innerhalb einer festgelegten, nicht negativen Grenze. Eine abgelehnte Einheit behält die Basisaktion (AircraftClass_GetActionOnObject_CanTote 10048A60, Hook 0x417D75) und wird ohne Funkaustausch angeflogen (AircraftClass_Mi_MoveCarryall_CanTote 10048B00, Hook 0x416E37).
- Der 3.0 hakt sich an `Carryall_Unload` 0x416AF0: Die Ladung kommt mit der Rückseite ihres Typs `ROT=`/`TurretROT=` (mit Blick auf 10048920, 0x416C3A) auf den Turm des Carryalls zu, läuft bei ihrer Ankunft an und schaltet sich aus, wenn sie deaktiviert wird (UpdateCargo 10048A10, 0x416C94), verliert ihren Transporter und übernimmt die Wache und schließt sich wieder seinem Team an (Guard 100489D0, 0x416CF4); Ein verweigerter Abwurf zerstört den Carryall (DestroyCargo 100488C0, 0x416C4D). Ein per Fallschirm abgeworfener Passagier verliert Transporter und IsOnCarryall (Paradrop_Carryall 10048B80, 0x415DF6).
- Flugzeugpassagiere über dem Standard-CAN_LOAD-Arm (`aircraft_can_enter_radio`, `sim/radio/receive.rs`): Ein fahrerloser Transport antwortet mit 0 (QueryEnterAsPassenger_KillDriver 10048CF0, 0x41946B) und einer, dessen `Passengers.Allowed`/`.Disallowed` den Absender NEGATORY ablehnt (SpecificPassengers 10048D10, 0x41949F). Ein Passagier, den das Flugzeug entlädt, verliert seinen Transporter (Mi_Unload_Blocked 10048B30, 0x415544, dessen Weigerungsarm VERAs Entladen bereits übernimmt).

Tests: `sim::ares_transports::tests` (Transport- und Garnisonsnutzlast, Eroberung und Verkauf von Waffenkammern), `sim::unit_simple_deploy::tests::ares_simple_deployer_converts_to_its_convert_deploy_type`, `sim::aircraft::carryall::tests::ares_carryall_keys_gate_the_tote`, `sim::radio::receive::tests::ares_aircraft_transport_refuses_a_disallowed_passenger` und der Lesetest in `rules::ares_techno_type`.

## Haken und Schlüssel übrig <a id="hooks-and-keys-left"></a>

| Haken | Ares.dll | Name | Disposition |
|---|---|---|---|
| `457DB7` | `10016FD0` | BuildingClass_CanBeOccupied_SpecificAssaulters | portiert: `passenger::can_dock_occupier_garrison`s Angriffsarm fragt auch nach dem Gebäudetyp `Assaulter.Level` (nicht negativ, höchstens nach dem Infanterietyp); der Schaftarm und der Angriff sind in [dormant-stock-rules.md](dormant-stock-rules.md#assaulters) |
| `728EF0` | `10047DD0` | TunnelLocomotionClass_ILocomotion_Process_Dig | portiert ([ares-subterranean.md](ares-subterranean.md)) |
| `7292CF` | `10047DF0` | TunnelLocomotionClass_sub_7291F0_Dig | portiert ([ares-subterranean.md](ares-subterranean.md)) |
| `7293DA` | `10047E20` | TunnelLocomotionClass_sub_729370_Dig | portiert: sitzt in ProcessDiggingIn (0x00729370), das nichts aufruft ([ares-subterranean.md](ares-subterranean.md)) |
| `7297C4` | `10047E40` | TunnelLocomotionClass_sub_729580_Dig | portiert ([ares-subterranean.md](ares-subterranean.md)) |
| `7299A9` | `10047E60` | TunnelLocomotionClass_sub_7298F0_Dig | portiert ([ares-subterranean.md](ares-subterranean.md)) |

Die Carryall- und Flugzeugpassagierhaken sind in [ares-techno-hooks.md](ares-techno-hooks.md) aufgeführt.

Rückstände innerhalb der portierten Mechanismen:
- CreateInitialPayload schreibt den TechnoExt des Bewohners `GarrisonedIn`, den VERA nicht behält (siehe `sim/ares_garrison.rs`); Das UpdatePlacement (Redraw) des besetzten Gebäudes ist eine Präsentation.
- DestroyCargo beschädigt nur den Carryall; Sein Tod tötet die Fracht, die es zurück in den Laderaum gelegt hat, sodass die Fracht keinen eigenen Empfänger erhält (den REST am `ares_destroy_refused_carryall`).
- Convert.Deploy durchläuft den gemeinsamen Konvertierungseigentümer, der die Passagierkapazität nicht aktualisiert, und den anderen Nur-Bau-Status (sein RESIDUAL in `game_entity/type_conversion.rs`).
