---
layout: default
title: "Optionale Ares-Ivan-Bomben, Entführer und Waffen-Extras"
lang: de
---

# Optionale Ares-Ivan-Bomben, Entführer und Waffen-Extras <a id="optional-ares-ivan-bombs-abductors-and-weapon-extras"></a>

[English](../ares-ivan-bomb-abductor.md) · [简体中文](../zh-CN/ares-ivan-bomb-abductor.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Wenn ein Spiel Ares ([Ares](ares.md)) spielt, spielt jeder Build die folgenden Tasten. Andere Spiele ignorieren sie und behalten das standardmäßige Crazy Ivan-Bomben-, Capture- und FireAt-Verhalten bei.

```ini
[MyBomber]                       ; rulesmd.ini WeaponType, Warhead with IvanBomb=yes
IvanBomb.Delay=200               ; fuse frames, else [CombatDamage]IvanTimedDelay
IvanBomb.Damage=300              ; else IvanDamage
IvanBomb.Warhead=SuperWH         ; else IvanWarhead; none blasts nothing
IvanBomb.DeathBomb=yes           ; on an enemy: no fuse, goes off with its carrier
IvanBomb.DeathBombOnAllies=no    ; the same on an ally of the planter
IvanBomb.DestroysBridges=yes     ; a bombed bridge-repair hut drops its bridge
IvanBomb.Detachable=yes          ; no: Engineers cannot defuse it
IvanBomb.DetonateOnSell=yes      ; a sold carrier's bomb goes off
IvanBomb.TickingSound=MyTick     ; else [AudioVisual]BombTickingSound; none silences
IvanBomb.AttachSound=MyAttach    ; else BombAttachSound
IvanBomb.Image=MYCLOCK           ; MYCLOCK.shp in place of BOMBCURS.SHP
IvanBomb.FlickerRate=8           ; else IvanIconFlickerRate
IvanBomb.CanDetonateTimeBomb=yes ; else [CombatDamage]CanDetonateTimeBomb
IvanBomb.CanDetonateDeathBomb=no ; else [CombatDamage]CanDetonateDeathBomb

[MyGrabber]                      ; WeaponType
Abductor=yes                     ; the target goes into the firer's hold
Abductor.ChangeOwner=no          ; yes: it joins the firer's house
Abductor.Temporal=no             ; yes: abduct when a warp erases it instead
Abductor.AbductBelowPercent=1.0  ; health ratio at or below which it is taken
Abductor.MaxHealth=0             ; positive: at most this much health
Abductor.Anim=WARPOUT            ; an AnimType played at the abductee

[MyGun]                          ; WeaponType
ProjectileRange=10               ; cells a Ranged= bullet may fly
ApplyDamage=                     ; yes/no: the shot carries Damage=; default
                                 ; unless IsSonic= or UseFireParticles=

[MyTank]                         ; TechnoType
ImmuneToAbduction=no
Passengers.BySize=yes            ; the hold counts Size= (abduction only here)
```

## Ivan bombardiert in Ares-Spielen <a id="ivan-bombs-in-ares-games"></a>

`PlantBomb` (Ares.dll 10055AE0) merkt sich die Platzierung der Waffe auf seiner Bombe, und jeder Bombenhaken liest die Schlüssel dieser Waffe vor den Regeln. Alle Techno-Pflanzen (0x438E86) und ein Sprengkopf mit `CellSpread` von 0,5 oder mehr Pflanzen auf jedem Techno innerhalb von `(int)CellSpread` Ringen der Zelle seines Ziels, außer dem Pflanzer (10056AF0). Ares ändert außerdem drei Bestandsregeln für jede Bombe: Ein Gebäude behält seine Bombe, wenn es erbeutet wird (0x448277 wird nach der Entschärfung wieder aufgenommen), ein sich entfaltendes MCV oder ein sich entfaltendes Gebäude übergibt seine Bombe dem, was sie wird (10045A80), und ein Tarnpflanzer behält das Guthaben seiner Bomben (0x725961). Flugzeuge behalten ein illegales Ziel bei der sechzehnten Frame-Überprüfung (0x6FA4C6).

Die Detonation des Spielers auf einem einzelnen ausgewählten Träger über sich selbst ist Gamemds ([dormant-stock-rules.md](dormant-stock-rules.md#detonating-a-bomb-on-a-click)); Ares fragt danach am Eingang von What_Action (IvanBombsA 10056D30, Hook 0x6FFEC0), also antwortet auch ein Berserker oder Warped Carrier, überspringt den Stock Sprosse (IvanBombsB 10056D70, Hook 0x6FFF9E) und `TechnoExt::CanDetonateAttachedBomb` (100433A0) liest den `IvanBomb.CanDetonate*` der Pflanzwaffe vor die Regeltasten. Die rasanten und deaktivierten Ablehnungen des Klicks ließen ihn durch (0x51F1D8, 0x7388EB, 0x4D74EC); Der Klick von VERA sendet das Event direkt.

## Entführer <a id="abductors"></a>

`conductAbduction` (Ares.dll 10054A80) wird für ein Geschoss ausgeführt, das auf ein Foot-Ziel trifft (0x46920B), dessen Geschoss dann kastriert wird, oder für einen Warp, der sein Ziel löscht (0x71AAAC). Es überprüft den Typ, das CanAffectHouse des Sprengkopfs, den Eisernen Vorhang, die Gesundheit und den Laderaum (CanHoldPassenger 100448E0), stoppt und befreit das Ziel von seinem Team, seinem Entführer, seinen Gefangenen, seiner Warpkette, Spawns und Sklaven, spielt die Animation ab, kann seinen Besitzer ändern, nimmt es von der Karte und fügt es dem Laderaum hinzu. Ein verbündeter Entführer eines offenen Entführers steigt als Reiter ein, seinen Befehle werden auf Wache zurückgesetzt (SetInOpenTransport 0x710470).

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/ares_weapon.rs`: `AresIvanBomb` und `AresAbductor` (Leser 10055520, Konstruktor 100548B0); `rules/weapon_type.rs`: `ApplyDamage` und `ProjectileRange`; `rules/object_type.rs`: die beiden TechnoType-Schlüssel. `IvanBomb.Warhead` und `Abductor.Anim` werden im geordneten Prozessor aufgelöst; Die beiden Hinweise sind mit den anderen Regelklängen verknüpft.
- `sim/bomb.rs`: die Anlage, der Zünder, die Explosion, die Verkaufsdetonation, der Transfer, der Uhrenrahmen (100568C0) und das Detonate-Prädikat (`bomb_detonate_action`). `sim/combat/fire_error.rs` und den Cursor des Ingenieurs und klicken Sie auf „Lesen“ `Simulation::bomb_detachable`.
- `sim/abduction.rs`: ConductAbduction; `sim/passenger.rs`: sein Halteschwanz.
- `sim/projectile.rs`: die Reichweite, die ein FireAt-Geschoss trägt und ausgibt.
- `render/selection_overlay.rs` und `app/presentation/ui_overlays.rs`: die `IvanBomb.Image`-Grafik (0x6F523C).

## Nicht abgedeckt <a id="not-covered"></a>

- Detonieren Sie auf einem Flugzeug- oder Gebäudeträger: Ihre Klassenleitern erreichen nicht die Sprosse in VERA (`app::input::context_order::self_detonates`).
- Entführung einer gespawnten oder versklavten Einheit, des Managers eines Sklavenmeisters, des Zurücksetzens des Bewegungsapparats und der Absorbiert-Flagge eines Gebäudeentführers (siehe `sim/abduction.rs`). Die Triggerereignisse 0x47..0x4A liegen in [ares-triggers.md](ares-triggers.md).
- `Cursor.Attack`/`Cursor.AttackOutOfRange`: Es gibt keine Ares `[MouseCursors]` Tabelle, aus der ein Cursor benannt werden kann.
- Wenn die Bombe eines Verkaufs das verkaufte Objekt zerstört, endet der Verkauf an dieser Stelle.
