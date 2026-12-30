---
layout: default
title: "Optionale Ares-Handler für die Standardmodelle Chronosphere, Nuke, Dominator und Genetic Mutator"
lang: de
---

# Optionale Ares-Handler für die Standardmodelle Chronosphere, Nuke, Dominator und Genetic Mutator

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Ein Spiel, das `ares.mix` ausliefert, liest und spielt diese Tasten in jedem Build ([Ares](ares.md)); Andere Spiele behalten die ursprünglichen Superwaffen.

```ini
[ChronoSphereSpecial]
Chronosphere.KillTeleporters=yes
Chronosphere.KillCargo=yes
SW.Range=5,5
SW.PostDependent=ChronoWarpSpecial

[CLEG]
Chronoshift.Allow=no

[NukeSpecial]
Nuke.Payload=NukePayload
Nuke.TakeOff=NUKETO
Nuke.PsiWarning=PSIWARN
Nuke.SiloLaunch=yes
SW.Damage=1500
Light.Red=120

[NUKE]
NukeFlash.Duration=45
PreImpactAnim=NUKEBALL

[PsychicDominatorSpecial]
Dominator.FireAtPercentage=50
Dominator.PermanentCapture=no
Dominator.CaptureImmuneToPsionics=no
SW.Deferment=30

[GeneticConverterSpecial]
Mutate.IgnoreCyborg=yes
Mutate.KillNatural=no
```

Die Ports folgen den installierten Ares-3.0-Rümpfen, die neben den Rust (`Misc/SWTypes/`-Handlern und den `Ext/SWType`-Hooks aufgeführt sind); es ist keine Ares-DLL geladen.

## Die Weiterleitung

In einem Ares-Spiel werden die Standard-Handler `Type=` ChronoSphere, ChronoWarp, MultiMissile, PsychicDominator und GeneticConverter an ihre NewSWType-Handler übergeben, beim Versand wird [the common keys](ares-superweapon-common.md) eingeführt: Initialize jedes Handlers legt seine Standardwerte beim ersten Regeldurchgang mit dem Abschnitt fest, LoadFromINI liest seine Schlüssel, die benutzerdefinierte Aktion ersetzt `Action=`, `PreClick`/`PostClick` von den Flags des Handlers und `PreDependent` ist -1. Sein Activate ersetzt das serienmäßige Launch-Gehäuse; eine verweigerte Aktivierung (der ChronoWarp ohne ChronoSphere-Quelle, der Nuke ohne Silo oder Nutzlast) schlägt in das Standardgehäuse durch. Der gemeinsame Launch zählt dann den Schuss, spielt den `EVA.Activated` des Typs ab, legt `Money.Amount` fest, erstellt `SW.Animation`, spielt `SW.Sound`, löst das Radarereignis aus und druckt jeweils `Message.Launch`, sofern die Flags ihn nicht überspringen, und merkt sich den letzten Super des Hauses (SWLastIndex), den ein PostClick-Super als Quelle verwendet.

Der Force Shield behält seine Original-Routine, erfasst aber wie Protect jedes Gebäude, von dem eine Zelle in seinem Kreis liegt, nicht nur jene, deren Mittelpunkt darin liegt. Der Eiserne Vorhang, die Paradrops, Spy Plane, Lightning Storm und Psychic Reveal nutzen ihre Ares-Weiterleitungen.

## Psychische Enthüllung

Ein Ares `Type=PsychicReveal` verwendet `SW.Range` sowohl für seinen Zielcursor als auch für den Bereich, den er erkundet. Ein einzelner positiver Wert ergibt einen Kreis um das Ziel, und eine Breite und eine positive Höhe ergeben ein Rechteck. `SW.Range=-1` enthüllt die spielbare Karte direkt im Cameo. Ein fehlender Bereich oder `SW.Range=-1,-1` verwendet `[CombatDamage] PsychicRevealRadius`, begrenzt auf 10.

## Chronosphäre

Die ChronoSphere speichert die Zelle und führt eine Schleife mit `SW.Animation` (sonst `ChronoPlacement=`) `SW.AnimationHeight` (Standard 5) durch, die dem Team des Eigentümers angezeigt wird. Der Klick des Spielers wählt `SW.PostDependent` aus, wenn er einen ChronoWarp benennt, andernfalls den ersten ChronoWarp. Seine Flaggen überspringen die allgemeine Animation, EVA, Geld, Radarereignis, Nachricht und Aufräumen.

Der ChronoWarp geht vom letzten Super des Hauses aus, das eine ChronoSphere sein muss, mit den Schlüsseln dieses Typs: den Radarereignissen `Chronosphere.BlastSrc`/`.BlastDest` (sonst `ChronoBlast=`/`ChronoBlastDest=`) und jedem Techno auf seinem `SW.Range` (Standard 3x3), der von `SW.AffectsHouse`/`SW.AffectsTarget` (Standardinfanterie und -einheiten) zugelassen wird, und `Chronoshift.Allow`. Immobilisierte, fliegende und verzerrende Technos, `Warpable=no` solche ohne `Chronosphere.AffectsUnwarpable`, mit Vorhängen versehene ohne `.AffectsIronCurtain` und Einheiten in einer Landkriegsfabrik. `Organic=` diejenigen sterben unter `.KillOrganic` (Teleporter nur mit `.KillTeleporters`); `.KillCargo` tötet die Passagiere der anderen. Das Ziel eines Fußes sind seine eigenen Koordinaten, die um den Zellversatz des Ziels verschoben werden. Die Spur seiner Locomotor wird auf ihre eigenen Koordinaten gezwungen, wodurch das Ziel eines Antriebs am Quellblock verbleibt, sobald der Warp endet, sodass die Einheit zurückfährt (siehe Teil 2).

## Nuklear

Eine geladene Atombombe feuert vom ersten angetriebenen `NukeSilo=`-Startplatz des Besitzers innerhalb von `SW.RangeMinimum`/`.RangeMaximum` ab (es sei denn, es handelt sich um einen einmaligen Zuschuss oder `Nuke.SiloLaunch=no`): Die Rakete des Silos zeigt `Nuke.PsiWarning` (keine: keine Warnung) und `Nuke.TakeOff` (sonst `NukeTakeOff=`). Andernfalls fällt `Nuke.Payload` sofort über die Zelle. Alliierte Clients sehen das Radarereignis; `SW.ActivationSound` (sonst `DigSound=`) wird abgespielt. Die fallende Atombombe nutzt die Nutzlast des Typs mit `SW.Damage` und `SW.Warhead`, wenn sie eingestellt ist.

Der Aufprall jedes Geschosses folgt den `NukeFlash.Duration` und `PreImpactAnim` seines Sprengkopfes (der `NUKE` Sprengkopf ist standardmäßig auf 30 und NUKEBALL eingestellt); die Atombombe einer Superwaffe steigt ebenfalls zu Boden, löst ihr Radarereignis aus und blinkt standardmäßig 30 Frames lang, es sei denn `Light.Enabled=no`. `PreImpactAnim.Moves` behält die wartende Kugel bei.

## Psychischer Dominator

Ein aufgeladener Dominator startet seine Zustandsmaschine nach `SW.Deferment` Frames. Er zeigt `Dominator.FirstAnim` (sonst `DominatorFirstAnim=`) `Dominator.FirstAnimHeight` (750) über der Zelle und spielt `SW.ActivationSound` sowie `Message.Activate`. Bei `Dominator.FireAtPercentage` seiner Frames folgt der Schlag: die Bildschirmwelle aus `Dominator.Ripple`, `Dominator.SecondAnim` und GetDamage/GetWarhead (`SW.Damage`/`SW.Warhead`, sonst `DominatorDamage=`/`DominatorWarhead=`). Mit `Dominator.Capture` schließt sich zusätzlich jeder Techno im `SW.Range` an (Standard: die Spanne aus `DominatorCaptureRange=`), den die SW-Filter und `.CaptureMindControlled`, `.CapturePermaMindControlled` oder `.CaptureImmuneToPsionics` zulassen. Mit `.PermanentCapture` bleibt die Kontrolle dauerhaft; `.ControlAnim` zeichnet den Ring. Ein zweiter Start während der Ausführung druckt `Message.Abort` (`Msg:DominatorActive`). Sein `Light.*` färbt das Szenario während der Ausführung: `Light.Enabled=no` behält das normale Licht bei, `Light.Ambient` und `Light.Red`/`.Green`/ `.Blue` ersetzen die Werte des Dominator-Lichts. Ein Nuke-Blitz nimmt das `Light.*` seines Typs beim Start auf die gleiche Weise an.

## Genetischer Mutator

Mit `Mutate.Explosion` (sonst `MutateExplosion=`) ein Flächentreffer von `SW.Damage` (10000); Andernfalls erhält jeder Infanterist auf `SW.Range` (Standard 3x3) seine Stärke: `C4Warhead=` für `Natural=` diejenigen mit `Mutate.KillNatural`, der Sprengkopf für die anderen, wobei `Cyborg=`/`NotHuman=` diejenigen unter `Mutate.IgnoreCyborg`/`.IgnoreNotHuman` verschont bleiben. Der gemeinsame Launch erstellt `SW.Animation` (sonst `IonBlast=`) und spielt `SW.Sound` (sonst `GeneticMutatorActivateSound=`).

## Nicht im Lieferumfang enthalten

Die späteren Neuzündungen des Nuklearblitzes (CurrentNukeType) werden nicht angewendet. Die anderen Originalumleitungen, `NoCursor`/`Cursor` und die Ares-Triggerereignisse bleiben außerhalb dieses Ports; Teil 2 unten listet auf, was es hinzufügt und was noch ausbleibt.

## Teil 2: Chronoshift bauen, Platz schaffen, Spionageflugzeug

```ini
[General]
ChronoInfantryCrush=no

[ChronoSphereSpecial]
SW.AffectsTarget=all
Chronosphere.AffectsUndeployable=yes
Chronosphere.BlowUnplaceable=no

[GAPILE]
Chronoshift.IsVehicle=yes

[HTNK]
Chronoshift.Crushable=no

[SpyPlaneSpecial]
SpyPlane.Count=2
SpyPlane.Type=SPYP
SpyPlane.Mission=SpyplaneApproach
```

**Gebäude.** Ein Gebäude, das die Filter des ChronoWarp zulassen ((`SW.AffectsTarget` mit Gebäuden, `UndeploysInto=` solche unter `Chronosphere.AffectsUndeployable`, die wie Fahrzeuge platziert sind, oder `Chronoshift.IsVehicle` solche unter `.ReconsiderBuildings`, während Einheiten betroffen sind), leert seinen Panzerbunker, hebt seine Kontakte auf, verliert seine Passagiere unter `.KillCargo`, ist kein Ziel mehr (Kugeln verlieren ihn), zählt als verzerrt (seine KI friert ein) und geht offline. `ChronoDelay` Frames nach dem Start verlässt es die Karte. Es kehrt mit unveränderter Blickrichtung auf der ersten Zelle um sein Ziel zurück, auf der es platziert werden kann — bei einem Gebäude nur das Ziel selbst, bei einem Fahrzeug zehn Ringe darum. Findet sich keine solche Zelle, kehrt es an seinen alten Platz zurück und nimmt als Fahrzeug oder unter `.BlowUnplaceable` (Standardeinstellung) seine Stärke als `C4Warhead=`-Schaden, der dem Schützen gutgeschrieben wird. Ein Gebäude, das von einer temporären Löschung betroffen ist, bleibt entfernt.

**Platz schaffen.** Ein sich verzerrendes Objekt tötet wie zuvor alles, was auf seiner Landezelle steht, aber ein `Chronoshift.Crushable=no` Objekt ist wie ein Objekt mit Eisernem Vorhang geschützt (die Ankunft stirbt stattdessen), und mit `[General] ChronoInfantryCrush=no` ankommende Infanterie stirbt auf allem, was keine Infanterie ist.

**Einheiten fahren zurück.** Der Ares-Warp zwingt die Antriebs- oder Schiffsspur einer Einheit zu den Koordinaten, von denen aus sie warpt. Nichts in den Teleport-Zuständen, ihrem ENDE oder der Fuß-KI setzt den versteckten Locomotor zurück, so dass, sobald er wieder aktiv ist, seine Prozesspfade zur Quellzelle gehen und die Einheit zurückfährt, es sei denn, die Quelle ist nicht erreichbar; der Ares-Fehlerbericht 896231 auf Launchpad beschreibt die Rückkehr chronoverschobener Panzer. VERA behält dies.

**Spionageflugzeug.** `Type=SpyPlane` geht an den Ares-Handler: Ein aufgeladener Start sendet `SpyPlane.Count` (1) Flugzeuge von `SpyPlane.Type` (`SPYP`) in `SpyPlane.Mission` (SpyplaneApproach) an der Zelle, löst kein Radarereignis aus und spielt `EVA_SpyPlaneReady` als Bereitschaftslinie ab.

**Einheitenlieferung.** Ein `Deliver.BaseNormal=no`-Gebäude reserviert keinen Grundplatz für die Planung des Computers, und durch die Platzierung wird die Grundfläche auch nicht erweitert.

### Immer noch nicht enthalten

- EMPulse und `Type=DropPod` (Teil 4 fügt EMPulse und die DropPod-Reader hinzu).
- Während einer Gebäude-Chronoverschiebung bleibt das Licht an, ein Tarngenerator tarnt weiter und `AboutToChronoshift` hat keinen Leser (Ares' eigenes CanWarpTarget ist nicht portiert).
- Ein unbekannter `SpyPlane.Type` sendet nichts (nativ wird außerhalb des Bereichs gelesen), und eine Zielzelle außerhalb der Karte wird nicht durch die gemeinsam genutzte Dummy-Zelle ersetzt.

## Teil 3: Gewitter

```ini
[LightningStormSpecial]
SW.Deferment=100
SW.Damage=300
SW.Range=8
Lightning.Duration=360
Lightning.HitDelay=6
Lightning.ScatterCount=3
Lightning.Clouds=WCCLOUD1
Lightning.BoltExplosion=EXPLOLB
Lightning.RadarOutage=120
Lightning.RadarOutageAffects=all
Light.Red=40

[GAPOWR]
LightningRod=yes
LightningRod.Modifier=0.5
```

`Type=LightningStorm` geht an den Ares-Handler: Seine Initialisierung setzt `Lightning.ScatterCount` 1, `.DebrisMin`/`.DebrisMax` 2/4, `.RadarOutageAffects` Feinde, die EVA-Linien (`EVA_LightningStormReady`, `EVA_LightningStormCreated`, `EVA_WeatherDeviceReady`) und die Nachrichten (`TXT_LIGHTNING_STORM_APPROACHING` für Start, `TXT_LIGHTNING_STORM` für Aktivieren, `Msg:LightningStormActive` für Abbrechen). Ein Sturm, der tobt oder herunterzählt, verweigert den Start und druckt `Message.Abort` für seinen Besitzer. Ein Start macht den Super zum aktuellen Sturm und startet ihn mit `Lightning.Duration` (sonst `LightningStormDuration=`) nach `SW.Deferment` (sonst `LightningDeferment=`); der gemeinsame Start spricht `EVA.Activated`, gibt aber keine Nachricht aus und löst kein Radarereignis aus.

Während dieser Sturm aktuell ist, folgen Start, Process, CreateCloudBolt und GroundStrike des Originalsturms den Schlüsseln des Typs, und jeder Zug ist `RandomRanged`:

- Der Countdown druckt `Message.Launch` alle 225 Frames unter `Lightning.PrintText` (sonst `LightningPrintText=`) ohne EVA-Zeile.
- Der Start schwärzt das Radar aller `Lightning.RadarOutageAffects` Hausnamen, für `Lightning.RadarOutage` (sonst `LightningStormDuration=`) Frames, druckt `Message.Activate`, spielt `SW.ActivationSound` (sonst `StormSound=`) ab und löst unter `SW.CreateRadarEvent` ein Radarereignis aus. Sein `Light.*` färbt das Licht des Sturms.
- Eine Wolke sammelt sich alle `Lightning.HitDelay` Frames über der Zelle und eine verstreute Wolke alle `Lightning.ScatterDelay` Frames, mit bis zu `Lightning.ScatterCount` Versuchen innerhalb von `SW.Range` (ansonsten ein Quadrat von `LightningCellSpread=`; eine Höhe über 0 begrenzt auch den Abstand). Ein Versuch an einer Zelle, deren Gebäude vom Typ `LightningRod=` ist, oder neben einem in derselben Zelle, trifft diesen Stab, es sei denn, `Lightning.IgnoreLightningRod`; ein Versuch innerhalb von `Lightning.Separation` Zellen einer Wolke schlägt fehl.
- Wolken sind `Lightning.Clouds` bei `Lightning.CloudHeight` über der Zelle (eine negative Höhe entspricht der halben Bildhöhe des ersten Bolzens). Schläge erfordern `Lightning.Bolts`, `Lightning.Sounds`, `SW.Damage` (mal so viel wie `LightningRod.Modifier` einer getroffenen Rute) und `SW.Warhead`, explodieren mit `Lightning.BoltExplosion` (für diesen Sprengkopf, aus jeder Waffe, während der Sturm aktuell ist) und werfen `Lightning.DebrisMin`..`DebrisMax` Teile von `Lightning.Debris`. Unscharfe Listen greifen auf die `[General]`-Listen zurück.

In einem Ares-Spiel trifft jeder Sturm, auch ein Auslöser, ab der Hälfte seiner Frames und in Listenreihenfolge auf eine Wolke; der Sturm eines Auslösers hält ansonsten die Originalregeln ein. Ein Nuklearangriff mit einer Dauer unter -1 endet nie.

### Nach Teil 3 immer noch nicht enthalten

- Der Licht- und Tarngenerator des Gebäudes Chronoshift, `AboutToChronoshift` und Ares' CanWarpTarget (siehe Liste von Teil 2); EMPulse und DropPod sind Teil 4.
- Eine Palette, die erstellt wird, während ein Sturm, ein Nuklearblitz oder ein Dominator aktiv ist, verwendet die Standardfarben, nicht die `Light.*` des Typs (Hook `0x555E50`).

## Teil 4: EMPulse und die DropPod-Reader

```ini
[SuperWeaponTypes]
0=EMPulseSpecial

[EMPulseSpecial]
Type=EMPulse
SW.MaxCount=2
SW.RangeMaximum=-1
EMPulse.Linked=no
EMPulse.TargetSelf=no
EMPulse.PulseDelay=32
EMPulse.PulseBall=PULSBALL
EMPulse.Cannons=NAEMPC

[NAEMPC]
EMPulseCannon=yes
SuperWeapon=EMPulseSpecial
Primary=EMPulseShell
```

**Die Standard-EMP-Kanone.** gamemd hält immer noch die EMP-Kanone von Tiberian Sun als anderen Zweig der Raketenmission. Bei einem Schusstyp feuert das Gebäude zuerst die Waffe 0 auf das NukeTarget des Hauses ab und stellt die Wache in die Warteschlange. Ein `EMPulseCannon=`-Gebäude richtet dann seinen Rumpf auf das EMP-Ziel des Hauses und seinen Lauf auf die ballistische Neigung der Granate, zeigt `PULSBALL` an seiner Feuerkoordinate an, wartet 32 Frames und feuert die Granate der Waffe 0 von seinem Turmdrehpunkt aus ab. Die Granate startet mit drei Viertel der Abschussgeschwindigkeit, die die Schwerkraft für die Distanz ergibt; der Bogen wird mit der 1,25-fachen Geschwindigkeit erneut versucht, andernfalls beträgt die Steigung 0xFA00. Dann erzeugen die Rückstoßarme eines Turmtyps und ein Hauptzug ein `Report=`-Geräusch. Zuletzt wird das Fass nivelliert und das Gebäude geht zurück an die Wache. Retail-Daten gelangen nie dorthin: Nur der MultiMissile-Start stellt Missile in die Warteschlange, in einem Silo, und kein Retail-Typ legt `EMPulseCannon=` fest.

**Typ=EMPulse.** Der Handler beginnt mit `SW.MaxCount` 1, `SW.RangeMinimum` 0 und `SW.RangeMaximum` -1, dem Angriffscursor und keinem KI-Modus. Ein Startplatz ist ein Gebäude eines in `EMPulse.Cannons` aufgeführten Typs, das belebt und mit Strom versorgt wird, unabhängig davon, was es bietet. Ohne diese Liste handelt es sich um ein versorgendes `EMPulseCannon=` Gebäude. Die Reichweite jedes Standorts entspricht der des Typs, wobei ein negatives Maximum oder Minimum in ganzen Zellen aus den Waffen-0s `Range=` oder `MinimumRange=` übernommen wird. Unter `EMPulse.TargetSelf` ist kein Ziel erforderlich (keine Aktion) und es muss sich kein Standort in Reichweite befinden. Der Start legt das EMP-Ziel des Hauses fest und führt durch die Gebäude des Hauses. Bis zu `SW.MaxCount` Standorte (negativ: alle) in Reichweite oder alle unter `EMPulse.Linked`, jeder erinnert sich an den Super und die Zelle und feuert durch die Raketenmission. Unter `EMPulse.TargetSelf` zündet stattdessen jeder die Kugel der Waffe 0 an seinen eigenen Koordinaten. Ein denkmalgeschütztes Gebäude, das kein `EMPulseCannon=` ist, feuert einfach mit der Waffe 0 auf die Zelle und geht zurück zur Wache. Eine Kanone zeigt das `EMPulse.PulseBall` des Super (nicht erlaubt) und wartet auf sein `EMPulse.PulseDelay`. Die üblichen Start-, Geld- und Auslöseereignisse 75/77 funktionieren wie bei den anderen neuen Typen.

**Type=DropPod** hat hier seine Leser; Teil 5 fügt seinen Start hinzu. `DropPod.Minimum`, `.Maximum`, `.Veterancy` (2.0) und `.Types` werden pro Durchgang gelesen, ebenso `[General] DropPodTrailer=`, `DropPodTypes=`, `DropPodMinimum=` und `DropPodMaximum=`. Jeder Typverweis ist ein Find; ein unbekannter Name wird übersprungen. Der Handler stellt seine EVA-Leinen und den DropPod-KI-Modus ein.

### Nach Teil 4 immer noch nicht enthalten

- Einführung von `Type=DropPod`: siehe Teil 5.
- Eine EMP-Kanone, deren Waffe 0 `IsLaser=` ist, zielt mit ihrem Lauf auf den Laserarm von vt+0x2C8 (`0x0043E968`); VERA nutzt den EMP-Zweig. Wenn kein Lichtbogen die Zelle erreicht, nimmt der Vorratszylinder ein nicht initialisiertes Wort an; VERAs Lauf gilt als gezielt.
- Eine Kanone ohne Waffe 0 bringt das Standardspiel zum Absturz (`0x0043E95A`); VERA parkt es. Ein nicht vorhandener Retail `PULSBALL` wird außerhalb des zulässigen Bereichs gelesen; VERA zeigt nichts. Eine Standardwaffe ohne `Report=` dividiert durch Null; VERA spielt nichts (wie Ares' Hook 44D4CA).
- Der Turmdrehpunkt einer besetzten Kanone nimmt die unbesetzten Zweige mit: Der Hafen des Insassen wird nicht gelesen.
- Die Fasssätze des Bauherrn (`0x0043BA5E`, `0x0043BACB`) sind nicht portiert; das Fass beginnt dort, wo Unlimbo es verlässt.
- Eine TargetSelf-Detonation, die während des Spaziergangs eines der Gebäude des Hauses entfernt, überspringt das nächste Gebäude in Native (der Vektor verschiebt sich); VERA lässt es nicht aus.
- Die Palette `Light.*` (Hook `0x555E50`) wird immer noch nicht angewendet (siehe Teil 3).

## Teil 5: Der DropPod-Start

```ini
[General]
DropPodTypes=E1,MTNK
DropPodMinimum=2
DropPodMaximum=4
DropPodTrailer=SMOKEY
DropPodWeapon=Vulcan2
DropPodHeight=2000
DropPodSpeed=75
DropPodAngle=0.79
DropPod=DROPPOD,DROPPOD2

[AudioVisual]
DropPodPuff=DROPEXP
AtmosphereEntry=PODRING

[DropPodSpecial]
Type=DropPod
DropPod.Types=MTNK
DropPod.Veterancy=1.0
```

`Type=DropPod` sendet jetzt an SW_DropPod::Activate (`10070E40`, `sim::superweapon::drop_pod`). Es verweigert ohne Typen (`DropPod.Types`, sonst `DropPodTypes=`) und wird ansonsten immer aktiviert. Bei einer Szenario-Ziehung wird die Anzahl zwischen `DropPod.Minimum`/`.Maximum` (sonst das Paar `[General]`); jeder der drei Versuche pro Einheit zeichnet einen Typ (ein BuildingType beendet den Drop), erstellt ihn für den Schützen mit mindestens `DropPod.Veterancy` (begrenzt durch `VeteranCap=`), nimmt die nahegelegene Wheel-Zelle der aktuellen Zelle (`Find_Nearby_Passable_Cell @ 0x0056DC20`) und landet sie dort mit TechnoExt::CreateWithDroppod (`10044030`), wenn die Zelle dafür geöffnet ist. Bei einem zweiten Zug wird dann ausgewählt, wo der Gang über die acht Nachbarn dieser Zelle beginnt; die erste Zelle, die das Gerät betreten kann, wird zur aktuellen Zelle. Eine noch in der Schwebe befindliche Einheit wird gelöscht.

CreateWithDroppod gibt den DropPod-Lokomotor des Foot-Gamemd an, huckepack über seinen eigenen (VERA behält den Pod als `DropPodFlight` des Foot; während er festgelegt ist, ist der Prozess von FootClass::AI der des Pods), veröffentlicht die Zelle als NavCom, stellt Guard in die Warteschlange und zeigt nach Norden. Mit Move_To (`0x004B6040`) des Pods wird der Fuß `DropPodHeight=` (1500) über dem Boden platziert, er läuft zurück entlang `DropPodAngle=` (pi/2, eingeklemmt in [pi/8, 3pi/8]) in Richtung +X oder in Richtung -X, wenn dieser Punkt außerhalb des Spielfelds liegt, und zeigt `AtmosphereEntry=` an. Sein Prozess (`0x004B5B70`) bewegt den Fuß `max(height / 10 + 2, DropPodSpeed=)` (40) einen Frame entlang des Winkels; in jedem dritten Frame beschießt ein `DropPodWeapon=` einen Punkt in der Nähe der Zelle und fügt ihm das Doppelte seines Schadens zu, es sei denn, ein Verbündeter steht dort. Auf dem Boden verlässt der Fuß die Schwebe wieder an seinem Standort mit `DropPodPuff=` und `DropPod=` Punkt 0 (Punkt 1 für einen Eintrag auf der anderen Seite), bleibt stehen, beginnt seine Mission und zerstreut sich; ein abgelehnter Unlimbo sprengt 100 `C4Warhead=` und lässt ihn in der Schwebe. Die Standard-RulesClass-Schlüssel werden nur in einem Ares-Spiel beibehalten: Kein Standardpfad installiert den DropPod-Lokomotor.

Ein Computerhaus feuert es über den DropPod-Modus der Ares-KI ab (PickTarget `10038640`, Fall 0x13). Ein Szenario `RandomRanged(1, 4)` wählt eine Zone (Norden, Osten, Süden, Westen); `HouseClass::PickRandomCellInZone @ 0x00501AC0` wählt darin eine zufällige Zelle. Deren Abstand zur Basis folgt `RandomRanged(radius, 2 * radius)` Leptonen, wobei der Radius auf 0x300..0x800 begrenzt ist. Eine rohe Ziehung bestimmt die Blickrichtung, rückt sie auf 0x2000 an die Blickrichtung der Zone heran und klemmt sie ins Spielfeld. Die nächstgelegene Foot-Zelle (`Find_Nearby_Passable_Cell`, 1x1, Brücken erlaubt) ist dann das Ziel — es sei denn, sie ist leer oder CanFireAt lehnt sie ab. Zone 0 desselben Ports nutzt die Suche nach der Rückkehr zur Basis (House500200). Zone 0 desselben Ports ist diejenige, die von der Base-Return-Suche (House500200) verwendet wird.

| gamemd-Hook | Ares.dll | Name | Disposition |
|---|---|---|---|
| `0x4B5EB0` | `1005C8B0` | DropPodLocomotionClass_ILocomotion_Process_Smoke | Portiert: `DropPodTrailer=` (nicht gesetzt: SMOKEY) alle 6 Frames mit oder ohne Waffe. |
| `0x4B5F9E` | `1005C890` | DropPodLocomotionClass_ILocomotion_Process_Report | Portiert: kein Meldeton für eine Waffe ohne `Report=`; das Hauptfeld bleibt bestehen. |
| `0x4B619F` | `1005C870` | DropPodLocomotionClass_ILocomotion_MoveTo_AtmosphereEntry | Portiert: keine AtmosphereEntry-Animation, wenn nicht aktiviert. |

### Nach Teil 5 immer noch nicht enthalten

- Eine negative DropPod-Zählung durchläuft nativ etwa 2^32 Versuche; VERA macht keine.
- SetDestination von CreateWithDroppod führt nur den Foot-Tail (NavCom und Move_To des Pods) aus, nicht den Prolog des Klassensetzers; a `Teleporter=` Der Stellarm der Einheit wird nicht belegt. Sein See(0, 0) wiederholt die Enthüllung des Unlimbo.
- Während die Kapsel fliegt, erreichen Is_Moving, die Ebene und die Move_To einer Mission den eigenen Locomotor des Foot, der von Natur aus in der Schwebe bleibt und ungefragt bleibt; ein Wachmann, der ein Ziel in der Luft findet, kann ein Drive-Ziel zurücklassen.
- Eine Landung nach dem Ende von `DropPod=` (kein Element 0 oder kein Element 1 für einen Eintrag auf der anderen Seite) wird nativ als außerhalb der Grenzen angezeigt; VERA zeigt keine Hülse.
