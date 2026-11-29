---
layout: default
title: "Optionale Ares TechnoType-Kampf- und Bewegungstasten"
lang: de
---

# Optionale Ares TechnoType-Kampf- und Bewegungstasten <a id="optional-ares-technotype-combat-and-movement-keys"></a>

[English](../ares-techno-types.md) · [简体中文](../zh-CN/ares-techno-types.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, spielt jeder Build die folgenden Tasten. Andere Spiele ignorieren sie und behalten die standardmäßigen Raketen-, Nachlade-, Zerkleinerungs-, Ziel-, Rauch- und Absturzpfade bei.

```ini
[MyRocket]                       ; rulesmd.ini AircraftType
Missile.Custom=yes               ; fly by the Missile.* block below
Missile.PauseFrames=0            ; the RocketStruct keys, all 0 by default
Missile.TiltFrames=60
Missile.PitchInitial=0.21        ; quarter turns
Missile.PitchFinal=0.5
Missile.TurnRate=0.05
Missile.RaiseRate=1              ; read as a float, truncated
Missile.Acceleration=0.4
Missile.Altitude=768
Missile.Damage=300
Missile.EliteDamage=400
Missile.BodyLength=256
Missile.LazyCurve=yes
Missile.Warhead=MyWH             ; else null: no explosion
Missile.EliteWarhead=MyEliteWH
Missile.Weapon=MyBlast           ; detonate this weapon instead of the warhead
Missile.EliteWeapon=MyEliteBlast
Missile.TakeOffAnim=V3TAKOFF     ; every AircraftType; none puffs nothing
Missile.TrailerAnim=V3TRAIL
Missile.TrailerSeparation=3      ; frames between trailer puffs

[MyTank]                         ; TechnoType
ReloadAmount=1                   ; rounds per Reload
EmptyReloadAmount=               ; rounds when empty, else ReloadAmount
NoAmmoAmount=0                   ; at or below this Ammo ...
NoAmmoWeapon=-1                  ; ... fire this weapon index
Gattling.Cycle=no                ; at the cap, restart at stage 0
CrushDamage=0                    ; what crushing this type costs the crusher
CrushDamage.Rookie=              ; .Veteran, .Elite by the victim's rank
CrushDamage.Warhead=             ; else [CombatDamage] C4Warhead
OmniCrusher.Aggressive=yes       ; no: no OmniCrusher charge
Berserk.ROFMultiplier=           ; else [CombatDamage] BerserkROFMultiplier
CanPassiveAquire.Guard=yes       ; no: a player's guarding unit never scans
CanPassiveAquire.Cloak=yes       ; no: not while it can cloak
CivilianEnemy=no                 ; yes: always a target, even Insignificant
Smoke.Anim=SGRYSMK1              ; damaged aircraft smoke (aircraft default)
Smoke.ChanceRed=10               ; percent per frame alive below red
Smoke.ChanceDead=80              ; percent per frame at zero health
DamageSparks=                    ; yes/no over the type's own (Cyborg) flag
CrashSpin=yes                    ; no: crash without the spin
PassengerTurret=no               ; yes: turret index = passenger count

[CombatDamage]
BerserkROFMultiplier=0.5
AutoRepel=no                     ; computer: attack whoever attacks an ally
PlayerAutoRepel=no               ; the same for a human player
```

## Raketen <a id="rockets"></a>

`Missile.Custom` gibt einem AircraftType seine eigene RocketStruct (TechnoTypeExt +0x330, vom Konstruktor 1003C710 auf Null gesetzt und von 10040740 gelesen), die Rocket Process, Move_To, Detonate und Draw_Matrix anstelle des Rules V3-, DMisl- oder CMisl-Blocks verwenden (Hooks 0x6622E0, 0x6632F2, 0x66305A, 0x6634F6). Bei einem `Missile.Weapon` detoniert der Aufprall eine Kugel dieser Waffe, Besitzer und Ziel der Rakete, anstelle der Explosion, des Lichts und des Flächenschadens (0x663218). Die Spawn-Pool-Slots eines benutzerdefinierten Typs sind Raketen, die auf ihre eigenen PauseFrames und TiltFrames warten (0x6B6D60, 0x6B78F8, 0x6B7A72). Jeder AircraftType benennt seine eigenen Start- und Trailer-Puffs (0x66238A, 0x662512, 0x6627E5, 0x662D85, 0x6B752E); Initialize (1003DEC0) findet V3TAKOFF und V3TRAIL beim ersten Lesen des Typs namentlich, sodass ein nicht registrierter Typ nichts ausgibt.

## Munition, Gatlings und Kampf <a id="ammo-gattlings-and-combat"></a>

Nachladen fügt `ReloadAmount` (oder `EmptyReloadAmount` zu einer leeren Zählung) auf Null und `Ammo=` (10047A70, Haken 0x6FB05B) für das Nachladen von Einheiten und Infanterie hinzu. `NoAmmoWeapon` antwortet „What_Weapon_Should_I_Use“ direkt nach seinem oben offenen Arm (10047AE0, 0x6F3410). Der Gattling-Hook von Ares (1004B6C0, 0x70DEBA) sorgt dafür, dass der Stufentest den geladenen Wert liest, sodass in einem Spiel, in dem Ares gespielt wird, jedes Gattling eine Ladung früher hochsteigt und einen `Gattling.Cycle`-Typ an der Obergrenze neu startet. Durch das Zerkleinern eines Techno erhält der Brecher sein `CrushDamage` (1004BCE0, 0x7418AA). Die Rückseite eines Berserker-Feuerschützen ist `ftol(ROF * multiplier)` (1004A3D0, 0x6FF28F). `CanPassiveAquire.*` gibt kein Ziel aus Foot's Greatest_Threat-Eintrag für Foot on Guard eines menschlichen Spielers zurück (100491E0, 0x4D9920); `CivilianEnemy` und `AutoRepel` überspringen Evaluate_Candidate's Passivhaus- und unbedeutende Tore (10049D00, 0x6F826E). Flugzeugrauch (10047B60, 0x415085), Schadensfunken (1004B760, 0x6FACD9), der Absturzwirbel (10049050, 0x4DECAE) und der Passagierturm (1004B320, 0x6F9E50) folgen ihren Tasten.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_techno_type.rs`: alle oben genannten Schlüssel und die RulesExt-Globals, gelesen vom geordneten Regelprozessor (`native_processing`) und projiziert auf `ObjectType::techno_combat`; `rules/missile_spawn.rs`: der RocketStruct-Reader und `RocketTypeExt`; `RuleSet::rocket_block`, `rocket_type_ext` und `spawn_missile_wait_frames` wählen den Block.
- `sim/movement/rocket_movement.rs` und `sim/world/rocket_flight.rs`: die Stöße und die Waffendetonation; `sim/spawn_manager.rs`: die Raketenslots.
- `sim/ammo.rs`, `sim/game_entity.rs`: Neu laden; `sim/combat/combat_weapon.rs`: NoAmmoWeapon; `sim/combat/gattling.rs`: der Zyklus.
- `sim/movement/per_cell.rs`: Quetschschaden; `sim/movement/foot_approach.rs`: OmniCrusher; `sim/combat/world_fire.rs`: Berserker ROF; `sim/combat/greatest_threat.rs`: passiver Erwerb und CivilianEnemy, mit `sim/world/techno_ai_cloak.rs`' FootClass::IsCloakable.
- `sim/world/crash.rs`: Rauch und Spin; `sim/particles/spawn.rs`: Funken; `sim/game_entity/gunner.rs`: der Passagierturm.

## Nicht abgedeckt <a id="not-covered"></a>

- `DamageSparksParticleSystems`; Der Rest ist in Teil 2 unten.
- Ein `Missile.Weapon` ohne `Projectile=`: Ares dereferenziert den Null-BulletType; VERA zündet es ohne.
- Ein Null-`Strength=`-Typ: Die Rauch- und Funkenschleusen von Ares vergleichen ein NaN-Gesundheitsverhältnis mit nicht beschädigt, wohingegen die Bestandstests von VERA sie weiterhin als beschädigt einstufen.

## Teil 2: Selbstheilung, Stürze, Transporte und Typrollen <a id="part-2-self-heal-falls-transports-and-type-roles"></a>

```ini
[MyTank]                         ; TechnoType
SelfHealing.Rate=                ; minutes, else [General] RepairRate
SelfHealing.Amount=1             ; .RookieAmount, .VeteranAmount, .EliteAmount
SelfHealing.Max=100%             ; .RookieMax ...; heals up to Strength * Max + 1
SelfHealing.CombatDelay=0        ; frames a damaging hit holds the pulse off
FallRate.Parachute=1             ; FallRate step under a canopy
FallRate.NoParachute=1           ; free-fall step (stock gravity is 1.4)
FallRate.ParachuteMax=           ; else [General] ParachuteMaxFallRate
FallRate.NoParachuteMax=         ; else [General] NoParachuteMaxFallRate
AirRate=0                        ; airborne body frame every AirRate frames
NoManualUnload=no                ; the player cannot unload it
NoManualEnter=no                 ; the player cannot order passengers in
IsDesolator=                     ; DESO: yes; the deployed radiation shim
IsDesolator.RadDependant=        ; DESO: yes; read, no 3.0 consumer
IsCow=                           ; COW: yes; the biased idle roll
IsBomb=no                        ; a paradropped Foot lands as a bomb
Drain.Local=no                   ; a drained plant loses only Drain.Amount
Drain.Amount=0                   ; > 0 caps the drain, <= 0 floors it at -n
ReloadAmount=1                   ; now also a building's, on its reload clock
```

## Selbstheilung <a id="self-heal"></a>

GetSelfHealAmount (10044E80) ersetzt die virtuelle Berechtigung (Hook 0x70BE80) und sein `+1` in AI_Update (Hook 0x6FA743): nichts, während der Kampf-Timer (TechnoExt+0x5C) läuft, das Standard-SelfHealing/SELF_HEAL-Gate, ein globales `Frame % max(ftol(rate * 900), 1)` (also pulsiert eine Nullrate jeden Frame, anstatt einen Fehler auszulösen), und bis zu `SelfHealing.%sAmount`, während die Gesundheit unter `clamp(ftol(Strength * SelfHealing.%sMax) + 1, 1, Strength)` liegt. Ein abstürzender oder sinkender Techno überspringt sowohl seine eigenen als auch die House-Impulse (1004B820). Die Folge von „ReceiveDamage“ (1004AB50, Hook 0x702819) startet den Timer für ein Ergebnis ungleich Null eines anfänglich positiven Treffers. Der Standardimpuls heilt oberhalb der Stärke, daher laufen seine nativen Wiedergabeen (`signed_health_tests`) nur ohne Ares.

## Stürze und Transporte <a id="falls-and-transports"></a>

ObjectClass_Update_MaxFallRate (10049BA0, Hook 0x5F3FB2) schrittweiset jeden fallenden Techno mit seinem `FallRate.*` (Standard 1, auch freier Fall) und wählt den Arm mit dem Parachute-Zeiger (+0x88) statt +84 aus; ein Objekt ohne TechnoType (ein flammender Typ) Schritte 1 in beide Richtungen; Die Stock-Freifall-Wiedergabe (`drop_as_bomb_oracle_tests`) läuft nur ohne Ares. `AirRate` entscheidet allein über den Körperzähler eines fliegenden Fußes (100493D0, Haken 0x4DA8B2). `NoManualUnload` lässt den Selbstklick eines Einheitentransports und eines Flugzeugs ohne Aktion (1004BEF0, 0x740031; 10048A90, 0x417DD2) und lehnt einen ungebunkerten Transport in CanDeploySlashUnload ab (10049E70, 0x700EEC); `NoManualEnter` lehnt die Passagierreihen ab (1004BEA0, 0x74031A; 100176E0, 0x51ED8E).

## Geben Sie Rollen ein <a id="type-roles"></a>

`IsDesolator` ersetzt `ImmuneToRadiation=` im eingesetzten Guard-Shim (100497C0/100497F0, Haken 0x5215F9/0x52138C) und die `DESO` ID im Infanterie-Mission_Unload (10049790, 0x51F76D); `IsCow` ersetzt die `COW` ID in der Leerlaufrolle (10049740, 0x51CE9A), deren EMP-Arm keine Vorspannung annimmt und das Rollregister den Rahmen hält. `IsBomb` wirft IsABomb am Paradrop-Baldachin (10047C60, 0x5F5ADD). Eine `Drain.Local`-Anlage oder ein Drainer subtrahiert den begrenzten Abfluss vom Hausausgang, anstatt ihn auf Null zu setzen, der dann nie negativ bleibt (10024690/10024760, Haken 0x508D32/0x508D4A). Ein anderes Gebäude als ein Krankenhaus oder eine Waffenkammer wird durch TechnoClass::Reload (100478E0, Hook 0x43FE8E) nachgeladen, sodass `ReloadAmount` und die Nachladeuhr dort ankommen, wo der Lagerbesuch ein leeres Magazin sofort wieder auffüllt.

## Wobei VERA20K Teil 2 besitzt <a id="where-vera20k-owns-part-2"></a>

- `rules/ares_techno_type.rs`: jede Taste oben (`self_healing`, `fall_rate`, `movement`, `roles`).
- `sim/combat/veterancy.rs` (`ares_self_heal_amount`), `sim/world/techno_ai.rs` (der Puls), `sim/vehicle_theft/driver_kill.rs` (der Kampftimer).
- `sim/object_fall.rs`, `sim/game_entity.rs`, `sim/movement/parachute_descent.rs`: der Fallschritt und IsBomb.
- `sim/animation.rs`: AirRate; `sim/deploy.rs`, `app/input/context_order.rs`: NoManualUnload; `sim/world/world_orders.rs`: NoManualEnter.
- `sim/world/techno_ai/mission_handlers.rs`, `sim/deploy.rs`: IsDesolator; `sim/infantry.rs`: IsCow; `sim/power_system.rs`: Drain.Local; `sim/world/techno_ai/building_missions.rs`: Das Gebäude wird neu geladen.

## Präsentationsschlüssel <a id="presentation-keys"></a>

- `VoiceAirstrikeAttack`, `VoiceAirstrikeAbort` (NullableIdx<VocClass>): Die ersten Flugzeuge, dann die Bezeichner, ersetzen die Luftangriffsstimmen der Regeln (`sim/airstrike.rs`, 10048D60/10048DE0, Haken 0x41D940/0x41D5AE).
- `EnemyUIName`: Der Tooltip-Name eines Gebäudes für einen Spieler, dessen Besitzer nicht als Verbündeter zählt, es sei denn, er hat das Gebäude ausspioniert (`app/input/tooltips.rs`, 10015DA0, Hook 0x459ED0).
- `RadialIndicatorRadius`: die GetSensorRange-Antwort eines Gebäudes (`ObjectType::building_sensor_range`, 10048E60, Hook 0x4566B0).
- Art `CameoPalette`: die Palette des SHP-Cameo beim Laden (`render/sidebar_cameo_atlas.rs`, 1005E390, Hook 0x6A9A2A).

## Wird in Teil 2 nicht behandelt <a id="not-covered-in-part-2"></a>

Diese Schlüssel werden gelesen (`ResidualTypeRules` in `rules/ares_techno_type.rs`) und nichts verbraucht sie:

- `Carryall.Allowed`, `Carryall.SizeLimit`: VERA hat keine Carryall-Tasche (Haken 0x417D75, 0x416E37); Der Einzelhandel hat keine Tragetaschen.
- `DigIn`, `DigOut`, `DigInSound`, `DigOutSound` werden jetzt verbraucht ([ares-subterranean.md](ares-subterranean.md)).
- `Convert.Deploy` und `InitialPayload.Types`/`.Nums` werden jetzt verbraucht ([ares-transports.md](ares-transports.md)).
- `CanBeReversed`, `ReversedAs` und `Unsellable` werden jetzt verbraucht ([ares-reverse-engineering.md](ares-reverse-engineering.md)).
- `FakeOf`: Nur die Wertanzeige der Auswahl liest sie (TacticalSelection 0x731D90, Hook 0x731E08), die VERA nicht zeichnet.
- `EVA.Lost` wird vom Hinweis „Einheit verloren“ verbraucht (FootClass_Destroyed 10049080, Hook 0x4D98C0; Gebäude 10013F10, Hook 0x44D760; [ares-warhead-residuals.md](ares-warhead-residuals.md)).
- `NoSelfGuardArea` wird von der GuardArea der Heiler-Infanterie über sich selbst verbraucht (10049710, Haken 0x51E748; [ares-techno-hooks.md](ares-techno-hooks.md)).
- `RadialIndicatorRadius` von nicht-bauenden Technos (0x41BE80) und der `~~~` Theater-Platzhalter in `CameoPalette` (der Cameo-Atlas wird nicht pro Theater erstellt).
- Der Infanteriehaken `NoManualEnter` lässt auch Ares-Tunnel zu, nicht portiert.
- Die `HunterSeeker.*` Geschwindigkeiten und Näherungen sowie die RulesExt `HunterSeeker*` Standardwerte benötigen den unportierten Hunter-Flug (Hooks 0x4CCB84..0x4D8D95).
