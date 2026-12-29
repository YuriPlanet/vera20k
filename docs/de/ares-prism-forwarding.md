---
layout: default
title: "Optionale Ares Prism-Weiterleitung"
lang: de
---

# Optionale Ares Prism-Weiterleitung

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Wenn ein Spiel Ares ([Ares](ares.md)) spielt, spielt jeder Build die folgenden Tasten. Andere Spiele ignorieren sie und behalten den Standard-Prisma-Support bei: Pro Mission_Attack-Besuch wird ein Unterstützer rekrutiert, der Bonus wird in `+0x664` gezählt.

```ini
[ATESLA]                                ; BuildingType
PrismForwarding=yes                     ; yes, no, forward (support only), attack (fire only);
                                        ; [General]PrismType starts at yes
PrismForwarding.Targets=ATESLA          ; types it may support; default its own type
PrismForwarding.MaxFeeds=8              ; towers that may feed it; else PrismSupportMax; <0 none
PrismForwarding.MaxChainLength=1        ; links behind a firing tower of this type; <0 none
PrismForwarding.MaxNetworkSize=8        ; towers one shot recruits; else PrismSupportMax; <0 none
PrismForwarding.SupportModifier=150     ; percent its support adds; else PrismSupportModifier
PrismForwarding.DamageAdd=0             ; flat damage its support (or shot) adds
PrismForwarding.Intensity=-2            ; supported beam thickness: <0 absolute, >0 per link
PrismForwarding.ChargeDelay=1           ; frames per link behind it before charging (at least 1)
PrismForwarding.ToAllies=no             ; may support allied towers
PrismForwarding.BreakSupport=no         ; a charging supporter may still fire itself
PrismForwarding.SupportWeapon=SupBeam   ; written to the first free slot of 2..17
PrismForwarding.EliteSupportWeapon=     ; same, elite array
```

## Verhalten in Ares-Spielen

- Ein Feuerturm rekrutiert sein gesamtes Netzwerk in einem Mission_Attack-Besuch, Stufe für Stufe, der nächste zuerst: jeder Turm in Reichweite (der `Range`/`MinimumRange` der Unterstützungswaffe, ansonsten der `Range` der Primärwaffe plus eine Zelle), auf seinem Nachlade-Timer wiederaufgerüstet, nicht angreifend, bauend, verkaufend, entleert, verzerrt, stromlos oder unoperiert, von einem aufgeführten Typ und demselben Haus (oder mit `ToAllies` verbündet).
- Türme weiter unten in der Kette beginnen zuerst mit dem Aufladen, sodass jeder Strahl kurz vor dem Schuss eintrifft. Jeder Strahl fügt seinen Modifikator und `DamageAdd` dem Turm hinzu, den er speist, der die Summe weiterleitet; die Kugel des Feuerturms erleidet `((sum + 100) * 256) / 100` und den pauschalen Schaden.
- Ein Unterstützungsstrahl startet den ReloadTimer des Unterstützers (Techno+1FC, die Munitions-Nachladeuhr) mit `ROF=` oder `PrismSupportDelay=` der Unterstützungswaffe neu; der Timer für das Wiederaufrüsten der Waffe bleibt unberührt.
- Eine Unterstützungswaffe zeichnet jedes gesetzte Flag von `IsLaser=`, `IsRadBeam=` und `IsElectricBolt=`, in dieser Reihenfolge. `IsRadBeam=` nutzt `GetBeamColor` (`Beam.Color=`, sonst bei temporalem Warhead `ChronoBeamColor`, andernfalls `RadColor`), nimmt für `Beam.IsHouseColor=yes` die Laserfarbe des Besitzers und folgt `Beam.Duration=` und `Beam.Amplitude=`; `IsElectricBolt=` nutzt `Bolt.Color1..3=`, `IsAlternateColor=` und die Ares-Waffenerweiterung, zieht eine Main-Phase und hat keinen besitzenden Turm.
- Ein zerstörter, verkaufter, abmontierter, abgeschalteter, entwässerter oder verzogener Turm verlässt sein Netzwerk sofort; ein gefangener verlässt sie, es sei denn, es handelt sich um einen `ToAllies`-Unterstützer, dessen neuer Besitzer mit der Kette verbündet bleibt.
- Die verzögerte Aufnahme jedes `IsAnimDelayedFire=`-Gebäudes durchläuft dasselbe Update_Prism und wird durch die oben genannten Bereinigungsereignisse abgebrochen.

## Wo VERA20K es besitzt

- `rules/ares_prism_forwarding.rs`: die Schlüssel (Initialize `100105A0`, LoadFromINIFile `10010680`), beibehalten in `BuildingTypeExtRules`; der Slot für Unterstützungswaffen, NeverUse und C4Warhead schreibt (`100103F0`) in `rules/native_processing.rs`.
- `sim/world/techno_ai/ares_prism_forwarding.rs`: der Netzwerkstatus (BuildingExt `+0x10`, gespeichert und gehasht), Mi_Attack_IsPrism `100167E0` (Hook `0x44B2FE`), AcquireSlaves `100185B0`/`10018630`, ValidateSupportTower `10018F10`, SetChargeDelay `10018CD0`, Update_Prism `100169A0` (`0x4503F0`), FireLaser `10016490` (`0x44ABD0`; `IsLaser=`, `IsRadBeam=` und `IsElectricBolt=` gehen an `combat/laser.rs`, `combat/radiation_beam.rs` und `combat/electric_bolt.rs`) und RemoveFromNetwork `10018BB0`.
- Haken bei ihren Besitzern: GetFireError `10016360` (`0x447FAE`, `combat/fire_error.rs`), der Bullet-Bonus (`combat/world_fire.rs`), die Feuerintensität des Masterstrahls_IsLaser `100563D0` (`0x6FF4DE`, `combat/laser.rs`), ReceiveDamage `0x4424EF`, Sell `0x447113`, ChangeOwner `100163B0` (`0x448277`, mit deaktiviertem Radarstörsender), Detach_All `0x44EBF0`, UpdatePowered `0x454B3D`, Install_Drain_Link `0x70FD9A` und TemporalClass::InitiateWarp `0x71AF76` mit UnwarpableA `0x71AF2B`. `[General]PrismSupportModifier` behält seinen Ares-Prozent-Fix (`1005D040`, Haken `0x671152`) in `rules/ruleset.rs`.

## Nicht abgedeckt

- Die Krankenhaus-/Waffenkammer-Entfernung der Sell- und ChangeOwner-Hooks.
- Die Bereinigung des BuildingExt-Destruktors für ein Gebäude, das ohne Detach_All entfernt wurde; die Netzwerkwanderungen überspringen solche IDs.
