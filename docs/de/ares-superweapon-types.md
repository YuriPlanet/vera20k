---
layout: default
title: "Optionale Ares-Handler für die Standardmodelle Chronosphere, Nuke, Dominator und Genetic Mutator"
lang: de
---

# Optionale Ares-Handler für die Standardmodelle Chronosphere, Nuke, Dominator und Genetic Mutator <a id="optional-ares-handlers-for-the-stock-chronosphere-nuke-dominator-and-genetic-mutator"></a>

[English](../ares-superweapon-types.md) · [简体中文](../zh-CN/ares-superweapon-types.md) · **Deutsch**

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

Die Ports folgen den installierten Ares 3.0-Körpern, die neben den Rust (`Misc/SWTypes/`-Handlern und den `Ext/SWType`-Hooks aufgeführt sind); Es ist keine Ares-DLL geladen.

## Die Weiterleitung <a id="the-redirect"></a>

In einem Ares-Spiel werden die Standard-Handler `Type=` ChronoSphere, ChronoWarp, MultiMissile, PsychicDominator und GeneticConverter an ihre NewSWType-Handler übergeben, beim Versand wird [the common keys](ares-superweapon-common.md) eingeführt: Initialize jedes Handlers legt seine Standardwerte beim ersten Regeldurchgang mit dem Abschnitt fest, LoadFromINI liest seine Schlüssel, die benutzerdefinierte Aktion ersetzt `Action=`, `PreClick`/`PostClick` von den Flags des Handlers und `PreDependent` ist -1. Sein Activate ersetzt das serienmäßige Launch-Gehäuse; Eine verweigerte Aktivierung (der ChronoWarp ohne ChronoSphere-Quelle, der Nuke ohne Silo oder Nutzlast) schlägt in das Standardgehäuse durch. Der gemeinsame Launch zählt dann den Schuss, spielt den `EVA.Activated` des Typs ab, legt `Money.Amount` fest, erstellt `SW.Animation`, spielt `SW.Sound`, löst das Radarereignis aus und druckt jeweils `Message.Launch`, sofern die Flags ihn nicht überspringen, und merkt sich den letzten Super des Hauses (SWLastIndex), den ein PostClick-Super als Quelle verwendet.

Der Eiserne Vorhang und der Force Shield behalten ihre Lagerbestände. Die Paradrops, Spy Plane, Lightning Storm und Psychic Reveal nutzen ihre Ares-Weiterleitungen.

## Psychische Enthüllung <a id="psychic-reveal"></a>

Ein Ares `Type=PsychicReveal` verwendet `SW.Range` sowohl für seinen Zielcursor als auch für den Bereich, den er erkundet. Ein einzelner positiver Wert ergibt einen Kreis um das Ziel, und eine Breite und eine positive Höhe ergeben ein Rechteck. `SW.Range=-1` enthüllt die spielbare Karte direkt im Cameo-Auftritt. Ein fehlender Bereich oder `SW.Range=-1,-1` verwendet `[CombatDamage] PsychicRevealRadius`, begrenzt auf 10.

## Chronosphäre <a id="chronosphere"></a>

Die ChronoSphere speichert die Zelle und führt eine Schleife mit `SW.Animation` (sonst `ChronoPlacement=`) `SW.AnimationHeight` (Standard 5) durch, die dem Team des Eigentümers angezeigt wird. Der Klick des Spielers wählt `SW.PostDependent` aus, wenn er einen ChronoWarp benennt, andernfalls den ersten ChronoWarp. Seine Flaggen überspringen die allgemeine Animation, EVA, Geld, Radarereignis, Nachricht und Aufräumen.

Der ChronoWarp geht vom letzten Super des Hauses aus, das eine ChronoSphere sein muss, mit den Schlüsseln dieses Typs: den Radarereignissen `Chronosphere.BlastSrc`/`.BlastDest` (sonst `ChronoBlast=`/`ChronoBlastDest=`) und jedem Techno auf seinem `SW.Range` (Standard 3x3), der von `SW.AffectsHouse`/`SW.AffectsTarget` (Standardinfanterie und -einheiten) zugelassen wird, und `Chronoshift.Allow`. Immobilisierte, fliegende und verzerrende Technos, `Warpable=no` solche ohne `Chronosphere.AffectsUnwarpable`, mit Vorhängen versehene ohne `.AffectsIronCurtain` und Einheiten in einer Landkriegsfabrik. `Organic=` diejenigen sterben unter `.KillOrganic` (Teleporter nur mit `.KillTeleporters`); `.KillCargo` tötet die Passagiere der anderen. Das Ziel eines Fußes sind seine eigenen Koordinaten, die um den Zellversatz des Ziels verschoben werden. Die Spur seiner Lokomotive wird auf ihre eigenen Koordinaten gezwungen, wodurch das Ziel eines Antriebs am Quellblock verbleibt, sobald der Warp endet, sodass die Einheit zurückfährt (siehe Teil 2).

## Nuklear <a id="nuke"></a>

Eine geladene Atombombe feuert vom ersten angetriebenen `NukeSilo=`-Startplatz des Besitzers innerhalb von `SW.RangeMinimum`/`.RangeMaximum` ab (es sei denn, es handelt sich um einen einmaligen Zuschuss oder `Nuke.SiloLaunch=no`): Die Rakete des Silos zeigt `Nuke.PsiWarning` (keine: keine Warnung) und `Nuke.TakeOff` (sonst `NukeTakeOff=`). Andernfalls fällt `Nuke.Payload` sofort über die Zelle. Alliierte Kunden sehen das Radarereignis; `SW.ActivationSound` (sonst `DigSound=`) wird abgespielt. Die fallende Atombombe nutzt die Nutzlast des Typs mit `SW.Damage` und `SW.Warhead`, wenn sie eingestellt ist.

Der Aufprall jedes Geschosses folgt den `NukeFlash.Duration` und `PreImpactAnim` seines Sprengkopfes (der `NUKE` Sprengkopf ist standardmäßig auf 30 und NUKEBALL eingestellt); Die Atombombe einer Superwaffe steigt ebenfalls zu Boden, löst ihr Radarereignis aus und blinkt standardmäßig 30 Frames lang, es sei denn `Light.Enabled=no`. `PreImpactAnim.Moves` behält die wartende Kugel bei.

## Psychischer Dominator <a id="psychic-dominator"></a>

Ein aufgeladener Dominator startet seine Zustandsmaschine nach `SW.Deferment` Frames: `Dominator.FirstAnim` (sonst `DominatorFirstAnim=`) `Dominator.FirstAnimHeight` (750) über der Zelle, `SW.ActivationSound`, `Message.Activate`; bei `Dominator.FireAtPercentage` seiner Frames der Strike: `Dominator.Ripple`'s Bildschirmwelligkeit, `Dominator.SecondAnim`, GetDamage/GetWarhead (`SW.Damage`/`SW.Warhead`, sonst `DominatorDamage=`/`DominatorWarhead=`) und, mit `Dominator.Capture`, jeder Techno auf `SW.Range` (standardmäßig der `DominatorCaptureRange=` Spread), den der SW Filter und `.CaptureMindControlled`, `.CapturePermaMindControlled`, `.CaptureImmuneToPsionics` zugeben, schließt sich dem Schützen an, dauerhaft mit `.PermanentCapture`, beringt von `.ControlAnim`. Ein zweiter Start während der Ausführung druckt `Message.Abort` (`Msg:DominatorActive`). Sein `Light.*` färbt das Szenario während der Ausführung: `Light.Enabled=no` behält das normale Licht bei, `Light.Ambient` und `Light.Red`/`.Green`/ `.Blue` ersetzen die Werte des Dominator-Lichts. Ein Nuke-Blitz nimmt das `Light.*` seines Typs beim Start auf die gleiche Weise an.

## Genetischer Mutator <a id="genetic-mutator"></a>

Mit `Mutate.Explosion` (sonst `MutateExplosion=`) ein Flächentreffer von `SW.Damage` (10000); Andernfalls erhält jeder Infanterist auf `SW.Range` (Standard 3x3) seine Stärke: `C4Warhead=` für `Natural=` diejenigen mit `Mutate.KillNatural`, der Sprengkopf für die anderen, wobei `Cyborg=`/`NotHuman=` diejenigen unter `Mutate.IgnoreCyborg`/`.IgnoreNotHuman` verschont bleiben. Der gemeinsame Launch erstellt `SW.Animation` (sonst `IonBlast=`) und spielt `SW.Sound` (sonst `GeneticMutatorActivateSound=`).

## Nicht im Lieferumfang enthalten <a id="not-included"></a>

Die späteren Neuzündungen des Nuklearblitzes (CurrentNukeType) werden nicht angewendet. Die anderen Aktienumleitungen, `NoCursor`/`Cursor` und die Ares-Triggerereignisse bleiben außerhalb dieses Ports; Teil 2 unten listet auf, was es hinzufügt und was noch ausbleibt.

## Teil 2: Chronoshift bauen, Platz schaffen, Spionageflugzeug <a id="part-2-building-chronoshift-make-room-spy-plane"></a>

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

**Gebäude.** Ein Gebäude, das die Filter des ChronoWarp zulassen ((`SW.AffectsTarget` mit Gebäuden, `UndeploysInto=` solche unter `Chronosphere.AffectsUndeployable`, die wie Fahrzeuge platziert sind, oder `Chronoshift.IsVehicle` solche unter `.ReconsiderBuildings`, während Einheiten betroffen sind), leert seinen Panzerbunker, hebt seine Kontakte auf, verliert seine Passagiere unter `.KillCargo`, ist kein Ziel mehr (Kugeln verlieren ihn), zählt als verzerrt (seine KI friert ein) und geht offline. `ChronoDelay` Frames nach dem Start verlässt es die Karte und kehrt wie zuvor mit Blick auf die erste Zelle um sein Ziel zurück, wo es platziert werden kann (nur das Ziel selbst für ein Gebäude, zehn Ringe für ein Fahrzeug); Andernfalls kehrt es dorthin zurück, wo es stand, und erhält als Fahrzeug oder unter `.BlowUnplaceable` (Standardeinstellung) seine Stärke als `C4Warhead=` Schaden, der dem Schützen gutgeschrieben wird. Ein Gebäude, das von einer temporären Löschung betroffen ist, bleibt entfernt.

**Platz schaffen.** Ein sich verzerrendes Objekt tötet wie zuvor alles, was auf seiner Landezelle steht, aber ein `Chronoshift.Crushable=no` Objekt ist wie ein Objekt mit Eisernem Vorhang geschützt (die Ankunft stirbt stattdessen), und mit `[General] ChronoInfantryCrush=no` ankommende Infanterie stirbt auf allem, was keine Infanterie ist.

**Einheiten fahren zurück.** Der Ares-Warp zwingt die Antriebs- oder Schiffsspur einer Einheit zu den Koordinaten, von denen aus sie warpt. Nichts in den Teleport-Zuständen, ihrem ENDE oder der Fuß-KI setzt den versteckten Bewegungsapparat zurück, so dass, sobald er wieder aktiv ist, seine Prozesspfade zur Quellzelle gehen und die Einheit zurückfährt, es sei denn, die Quelle ist nicht erreichbar; Der Ares-Fehlerbericht 896231 auf Launchpad beschreibt die Rückkehr chronoverschobener Panzer. VERA behält dies.

**Spionageflugzeug.** `Type=SpyPlane` geht an den Ares-Handler: Ein aufgeladener Start sendet `SpyPlane.Count` (1) Flugzeuge von `SpyPlane.Type` (`SPYP`) in `SpyPlane.Mission` (SpyplaneApproach) an der Zelle, löst kein Radarereignis aus und spielt `EVA_SpyPlaneReady` als Bereitschaftslinie ab.

**Einheitenlieferung.** Ein `Deliver.BaseNormal=no`-Gebäude reserviert keinen Grundplatz für die Planung des Computers, und durch die Platzierung wird die Grundfläche auch nicht erweitert.

### Immer noch nicht enthalten <a id="still-not-included"></a>

- EMPulse und `Type=DropPod` (Teil 4 fügt EMPulse und die DropPod-Reader hinzu).
- Während einer Gebäude-Chronoverschiebung bleibt das Licht an, ein Tarngenerator tarnt weiter und `AboutToChronoshift` hat keinen Leser (Ares' eigenes CanWarpTarget ist nicht portiert).
- Ein unbekannter `SpyPlane.Type` sendet nichts (nativ wird außerhalb des Bereichs gelesen), und eine Zielzelle außerhalb der Karte wird nicht durch die gemeinsam genutzte Dummy-Zelle ersetzt.

## Teil 3: Gewitter <a id="part-3-lightning-storm"></a>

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

`Type=LightningStorm` geht an den Ares-Handler: Seine Initialisierung setzt `Lightning.ScatterCount` 1, `.DebrisMin`/`.DebrisMax` 2/4, `.RadarOutageAffects` Feinde, die EVA-Linien (`EVA_LightningStormReady`, `EVA_LightningStormCreated`, `EVA_WeatherDeviceReady`) und die Nachrichten (`TXT_LIGHTNING_STORM_APPROACHING` für Start, `TXT_LIGHTNING_STORM` für Aktivieren, `Msg:LightningStormActive` für Abbrechen). Ein Sturm, der tobt oder herunterzählt, verweigert den Start und druckt `Message.Abort` für seinen Besitzer. Ein Start macht den Super zum aktuellen Sturm und startet ihn mit `Lightning.Duration` (sonst `LightningStormDuration=`) nach `SW.Deferment` (sonst `LightningDeferment=`); Der gemeinsame Start spricht `EVA.Activated`, gibt aber keine Nachricht aus und löst kein Radarereignis aus.

Während dieser Sturm aktuell ist, folgen Start, Process, CreateCloudBolt und GroundStrike des Aktiensturms den Schlüsseln des Typs, und jeder Zug ist `RandomRanged`:

- Der Countdown druckt `Message.Launch` alle 225 Frames unter `Lightning.PrintText` (sonst `LightningPrintText=`) ohne EVA-Zeile.
- Der Start schwärzt das Radar aller `Lightning.RadarOutageAffects` Hausnamen, für `Lightning.RadarOutage` (sonst `LightningStormDuration=`) Frames, druckt `Message.Activate`, spielt `SW.ActivationSound` (sonst `StormSound=`) ab und löst unter `SW.CreateRadarEvent` ein Radarereignis aus. Sein `Light.*` färbt das Licht des Sturms.
- Eine Wolke sammelt sich alle `Lightning.HitDelay` Frames über der Zelle und eine verstreute Wolke alle `Lightning.ScatterDelay` Frames, mit bis zu `Lightning.ScatterCount` Versuchen innerhalb von `SW.Range` (ansonsten ein Quadrat von `LightningCellSpread=`; eine Höhe über 0 begrenzt auch den Abstand). Ein Versuch an einer Zelle, deren Gebäude vom Typ `LightningRod=` ist, oder neben einem in derselben Zelle, trifft diesen Stab, es sei denn, `Lightning.IgnoreLightningRod`; Ein Versuch innerhalb von `Lightning.Separation` Zellen einer Wolke schlägt fehl.
- Wolken sind `Lightning.Clouds` bei `Lightning.CloudHeight` über der Zelle (eine negative Höhe entspricht der halben Bildhöhe des ersten Bolzens). Schläge erfordern `Lightning.Bolts`, `Lightning.Sounds`, `SW.Damage` (mal so viel wie `LightningRod.Modifier` einer getroffenen Rute) und `SW.Warhead`, explodieren mit `Lightning.BoltExplosion` (für diesen Sprengkopf, aus jeder Waffe, während der Sturm aktuell ist) und werfen `Lightning.DebrisMin`..`DebrisMax` Teile von `Lightning.Debris`. Unscharfe Listen greifen auf die `[General]`-Listen zurück.

In einem Ares-Spiel trifft jeder Sturm, auch ein Auslöser, ab der Hälfte seiner Frames und in Listenreihenfolge auf eine Wolke; Der Sturm eines Auslösers hält ansonsten die Aktienregeln ein. Ein Nuklearangriff mit einer Dauer unter -1 endet nie.

### Nach Teil 3 immer noch nicht enthalten <a id="still-not-included-after-part-3"></a>

- Der Licht- und Tarngenerator des Gebäudes Chronoshift, `AboutToChronoshift` und Ares' CanWarpTarget (siehe Liste von Teil 2); EMPulse und DropPod sind Teil 4.
- Eine Palette, die erstellt wird, während ein Sturm, ein Nuklearblitz oder ein Dominator aktiv ist, verwendet die Standardfarben, nicht die `Light.*` des Typs (Hook `0x555E50`).

## Teil 4: EMPulse und die DropPod-Reader <a id="part-4-empulse-and-the-droppod-readers"></a>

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

**Die Standard-EMP-Kanone.** gamemd hält immer noch die EMP-Kanone von Tiberian Sun als anderen Arm der Raketenmission. Bei einem Schusstyp feuert das Gebäude zuerst die Waffe 0 auf das NukeTarget des Hauses ab und stellt die Wache in die Warteschlange. Ein `EMPulseCannon=`-Gebäude richtet dann seinen Körper auf das EMP-Ziel des Hauses und seinen Lauf auf die ballistische Neigung der Granate, zeigt `PULSBALL` an seiner Feuerkoordinate an, wartet 32 ​​Frames und feuert die Granate der Waffe 0 von seinem Turmdrehpunkt aus ab. Die Granate startet mit drei Viertel der Abschussgeschwindigkeit, die die Schwerkraft für die Distanz ergibt; Der Bogen wird mit der 1,25-fachen Geschwindigkeit erneut versucht, andernfalls beträgt die Steigung 0xFA00. Dann erzeugen die Rückstoßarme eines Turmtyps und ein Hauptzug ein `Report=`-Geräusch. Zuletzt wird das Fass nivelliert und das Gebäude geht zurück an die Wache. Einzelhandelsdaten gelangen nie dorthin: Nur der MultiMissile-Start stellt Missile in die Warteschlange, in einem Silo, und kein Einzelhandelstyp legt `EMPulseCannon=` fest.

**Typ=EMPulse.** Der Handler beginnt mit `SW.MaxCount` 1, `SW.RangeMinimum` 0 und `SW.RangeMaximum` -1, dem Angriffscursor und keinem KI-Modus. Ein Startplatz ist ein Gebäude eines in `EMPulse.Cannons` aufgeführten Typs, das belebt und mit Strom versorgt wird, unabhängig davon, was es bietet. Ohne diese Liste handelt es sich um ein versorgendes `EMPulseCannon=` Gebäude. Die Reichweite jedes Standorts entspricht der des Typs, wobei ein negatives Maximum oder Minimum in ganzen Zellen aus den Waffen-0s `Range=` oder `MinimumRange=` übernommen wird. Unter `EMPulse.TargetSelf` ist kein Ziel erforderlich (keine Aktion) und es muss sich kein Standort in Reichweite befinden. Der Start legt das EMP-Ziel des Repräsentantenhauses fest und führt durch die Gebäude des Repräsentantenhauses. Bis zu `SW.MaxCount` Standorte (negativ: alle) in Reichweite oder alle unter `EMPulse.Linked`, jeder erinnert sich an den Super und die Zelle und feuert durch die Raketenmission. Unter `EMPulse.TargetSelf` zündet stattdessen jeder die Kugel der Waffe 0 an seinen eigenen Koordinaten. Ein denkmalgeschütztes Gebäude, das kein `EMPulseCannon=` ist, feuert einfach mit der Waffe 0 auf die Zelle und geht zurück zur Wache. Eine Kanone zeigt das `EMPulse.PulseBall` des Super (nicht erlaubt) und wartet auf sein `EMPulse.PulseDelay`. Die üblichen Start-, Geld- und Auslöseereignisse 75/77 funktionieren wie bei den anderen neuen Typen.

**Type=DropPod** hat hier seine Leser; Teil 5 fügt seinen Start hinzu. `DropPod.Minimum`, `.Maximum`, `.Veterancy` (2.0) und `.Types` werden pro Durchgang gelesen, ebenso `[General] DropPodTrailer=`, `DropPodTypes=`, `DropPodMinimum=` und `DropPodMaximum=`. Jeder Typverweis ist ein Find; ein unbekannter Name wird übersprungen. Der Handler stellt seine EVA-Leinen und den DropPod-KI-Modus ein.

### Nach Teil 4 immer noch nicht enthalten <a id="still-not-included-after-part-4"></a>

- Einführung von `Type=DropPod`: siehe Teil 5.
- Eine EMP-Kanone, deren Waffe 0 `IsLaser=` ist, zielt mit ihrem Lauf auf den Laserarm von vt+0x2C8 (`0x0043E968`); VERA nutzt den EMP-Arm. Wenn kein Lichtbogen die Zelle erreicht, nimmt der Vorratszylinder ein nicht initialisiertes Wort an; VERAs Lauf gilt als gezielt.
- Eine Kanone ohne Waffe 0 bringt das Standardspiel zum Absturz (`0x0043E95A`); VERA parkt es. Ein nicht vorhandener Bestand `PULSBALL` wird außerhalb des zulässigen Bereichs gelesen; VERA zeigt nichts. Eine Standardwaffe ohne `Report=` dividiert durch Null; VERA spielt nichts (wie Ares' Hook 44D4CA).
- Der Turmdrehpunkt einer besetzten Kanone nimmt die unbesetzten Arme mit: Der Hafen des Insassen wird nicht gelesen.
- Die Fasssätze des Bauherrn (`0x0043BA5E`, `0x0043BACB`) sind nicht portiert; Das Fass beginnt dort, wo Unlimbo es verlässt.
- Eine TargetSelf-Detonation, die während des Spaziergangs eines der Gebäude des Hauses entfernt, überspringt das nächste Gebäude in Native (der Vektor verschiebt sich); VERA lässt es nicht aus.
- Die Palette `Light.*` (Hook `0x555E50`) wird immer noch nicht angewendet (siehe Teil 3).

## Teil 5: Der DropPod-Start <a id="part-5-the-droppod-launch"></a>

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

`Type=DropPod` sendet jetzt an SW_DropPod::Activate (`10070E40`, `sim::superweapon::drop_pod`). Es verweigert ohne Typen (`DropPod.Types`, sonst `DropPodTypes=`) und wird ansonsten immer aktiviert. Bei einer Szenario-Ziehung wird die Anzahl zwischen `DropPod.Minimum`/`.Maximum` (sonst das Paar `[General]`); Jeder der drei Versuche pro Einheit zeichnet einen Typ (ein BuildingType beendet den Drop), erstellt ihn für den Schützen mit mindestens `DropPod.Veterancy` (begrenzt durch `VeteranCap=`), nimmt die nahegelegene Wheel-Zelle der aktuellen Zelle (`Find_Nearby_Passable_Cell @ 0x0056DC20`) und landet sie dort mit TechnoExt::CreateWithDroppod (`10044030`), wenn die Zelle dafür geöffnet ist. Bei einem zweiten Zug wird dann ausgewählt, wo der Gang über die acht Nachbarn dieser Zelle beginnt; Die erste Zelle, die das Gerät betreten kann, wird zur aktuellen Zelle. Eine noch in der Schwebe befindliche Einheit wird gelöscht.

CreateWithDroppod gibt den DropPod-Lokomotor des Foot-Gamemd an, huckepack über seinen eigenen (VERA behält den Pod als `DropPodFlight` des Foot; während er festgelegt ist, ist der Prozess von FootClass::AI der des Pods), veröffentlicht die Zelle als NavCom, stellt Guard in die Warteschlange und zeigt nach Norden. Mit Move_To (`0x004B6040`) des Pods wird der Fuß `DropPodHeight=` (1500) über dem Boden platziert, er läuft zurück entlang `DropPodAngle=` (pi/2, eingeklemmt in [pi/8, 3pi/8]) in Richtung +X oder in Richtung -X, wenn dieser Punkt außerhalb des Spielfelds liegt, und zeigt `AtmosphereEntry=` an. Sein Prozess (`0x004B5B70`) bewegt den Fuß `max(height / 10 + 2, DropPodSpeed=)` (40) einen Frame entlang des Winkels; In jedem dritten Frame beschießt ein `DropPodWeapon=` einen Punkt in der Nähe der Zelle und fügt ihm das Doppelte seines Schadens zu, es sei denn, ein Verbündeter steht dort. Auf dem Boden verlässt der Fuß die Schwebe wieder an seinem Standort mit `DropPodPuff=` und `DropPod=` Punkt 0 (Punkt 1 für einen Eintrag auf der anderen Seite), bleibt stehen, beginnt seine Mission und zerstreut sich; Ein abgelehnter Unlimbo sprengt 100 `C4Warhead=` und lässt ihn in der Schwebe. Die Standard-RulesClass-Schlüssel werden nur in einem Ares-Spiel beibehalten: Kein Standardpfad installiert den DropPod-Lokomotor.

Ein Computerhaus feuert es über den DropPod-Modus der Ares-KI ab (PickTarget `10038640`, Fall 0x13): Ein Szenario `RandomRanged(1, 4)` wählt eine Zone (Norden, Osten, Süden, Westen) aus, `HouseClass::PickRandomCellInZone @ 0x00501AC0` eine zufällige Zelle darin (`RandomRanged(radius, 2 * radius)` Leptonen von der Basis, der Radius ist auf 0x300..0x800 festgelegt, entlang einer Verkleidung Ein roher Draw liegt innerhalb von 0x2000 der Zone, die in das Spielfeld eingeklemmt ist, und die nahegelegene Foot-Zelle dort (`Find_Nearby_Passable_Cell`, 1x1, Brücken erlaubt) ist das Ziel, es sei denn, sie ist leer oder CanFireAt lehnt dies ab. Zone 0 desselben Ports ist diejenige, die von der Base-Return-Suche (House500200) verwendet wird.

| gamemd-Hook | Ares.dll | Name | Disposition |
|---|---|---|---|
| `0x4B5EB0` | `1005C8B0` | DropPodLocomotionClass_ILocomotion_Process_Smoke | Portiert: `DropPodTrailer=` (nicht gesetzt: SMOKEY) alle 6 Frames mit oder ohne Waffe. |
| `0x4B5F9E` | `1005C890` | DropPodLocomotionClass_ILocomotion_Process_Report | Portiert: kein Meldeton für eine Waffe ohne `Report=`; Das Hauptfeld bleibt bestehen. |
| `0x4B619F` | `1005C870` | DropPodLocomotionClass_ILocomotion_MoveTo_AtmosphereEntry | Portiert: keine AtmosphereEntry-Animation, wenn nicht aktiviert. |

### Nach Teil 5 immer noch nicht enthalten <a id="still-not-included-after-part-5"></a>

- Eine negative DropPod-Zählung durchläuft nativ etwa 2^32 Versuche; VERA macht keine.
- SetDestination von CreateWithDroppod führt nur den Foot-Tail (NavCom und Move_To des Pods) aus, nicht den Prolog des Klassensetzers; a `Teleporter=` Der Stellarm der Einheit wird nicht belegt. Sein See(0, 0) wiederholt die Enthüllung des Unlimbo.
- Während die Kapsel fliegt, erreichen Is_Moving, die Ebene und die Move_To einer Mission den eigenen Bewegungsapparat des Foot, der von Natur aus in der Schwebe bleibt und ungefragt bleibt; Ein Wachmann, der ein Ziel in der Luft findet, kann ein Drive-Ziel zurücklassen.
- Eine Landung nach dem Ende von `DropPod=` (kein Element 0 oder kein Element 1 für einen Eintrag auf der anderen Seite) wird nativ als außerhalb der Grenzen angezeigt; VERA zeigt keine Hülse.

