---
layout: default
title: "Tiberianische Sonnennetze"
lang: de
---

# Tiberianische Sonnennetze <a id="tiberian-sun-webs"></a>

[English](../ts-webs.md) · [简体中文](../zh-CN/ts-webs.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Der Cyborg Reaper von Firestorm feuerte Netzkapseln ab, die die Infanterie an Ort und Stelle festhielten. Yuri's Revenge hat die Webschlüssel fallengelassen. VERA liest sie wie Firestorm 2.0. Sie bleiben ausgeschaltet, bis eine Regeldatei oder eine Karte `Webby=yes` auf einen Sprengkopf setzt. Für Yuri's Revenge INI gibt es keinen Einzelhandelstitel, daher werden Standardspiele wie zuvor gespielt.

```ini
; RULESMD.INI (or a map)
[WebMass]
Webby=yes                ; a hit webs infantry instead of hurting anything
WebDuration=600          ; frames a web holds a man (default 300)
WebDurationVariation=25  ; plus or minus this many frames, drawn per man (default 25)
WebRadius=2              ; cells around the impact that get webbed (default 2)
Particle=WebSys          ; the web drawn in each of those cells

[CYBORG]
IsWebImmune=yes          ; webs leave this infantry alone

[AudioVisual]
WebbedInfantry=WEBGUY    ; the animation whose shapes a webbed man is drawn from

[WebSys]
HoldsWhat=Web
BehavesLike=Web
Lifetime=30

[Web]
BehavesLike=Web
MaxEC=80
EndStateAI=10
StateAIAdvance=2
DeleteOnStateLimit=yes
```

```ini
; ARTMD.INI
[E1Sequence]
Struggle=0,6,0           ; the frames a webbed man plays, from WebbedInfantry's image
```

- Ein Webby-Sprengkopf verursacht keinen Flächenschaden. Jede Zelle im Umkreis von `WebRadius` um den Einschlag (ein Kreis, `dx*dx + dy*dy <= WebRadius*WebRadius`) erhält das `Particle=` System des Gefechtskopfes. Dann erleidet jedes dort stehende Objekt einen Treffer ohne Schaden, bevor die nächste Zelle besucht wird. Eine Zelle, die mehr als drei Ebenen von der Einschlagshöhe entfernt ist, nutzt ihr Brückendeck anstelle des Bodens.
- Ein Infanterist, der nicht `IsWebImmune` ist, erhält `WebDuration` plus ein zufälliges `-WebDurationVariation..WebDurationVariation`. Ein neues Web ersetzt sein aktuelles nur, wenn es nicht kürzer ist als die verbleibende Zeit. Er erleidet keinen Schaden. Fahrzeuge, Gebäude und netzimmune Infanterie bleiben in Ruhe.
- Ein Mann mit Schwimmhäuten spielt `Struggle` aus einem zufälligen Frame. Er kann sich nicht bewegen, feuern, aufstellen oder erneut tarnen, und der Spieler kann ihm keinen Befehle erteilen. Wenn er gelaufen ist, bleibt er dort stehen, wo er ist. Wenn das Netz aufgebraucht ist, legt er sich in `Prone` hin und macht weiter.
- Kampf wird aus dem Bild von `WebbedInfantry` gezeichnet, wenn dieser Schlüssel gesetzt ist. Ohne sie wird das eigene Bild des Mannes verwendet. Ein Typ ohne `Struggle=` kann nicht kämpfen: Er wird immer noch festgehalten, egal was er tut.
- Eine Einheit mit einer Webby-Waffe und einer anderen Waffe feuert die Webby-Waffe nur auf Infanterie ab, die sie weben kann, und ihre andere Waffe auf alles andere: einen vernetzten oder webimmunen Mann, ein Fahrzeug, ein Gebäude, eine Brückenzelle. Eine Einheit, deren einzige Waffennetze auf alles feuern (siehe die Reste). Der Zielscan des Computers wählt keinen Mann aus, der bereits für mehr als ein Viertel der Dauer seiner eigenen Webpistole mit Schwimmhäuten bedeckt ist.
- Ein Fahrzeug, dessen gewählte Waffe die Netzkanone ist und das auf einen Mann gerichtet ist, der mehr als ein Viertel der Wirkungsdauer dieser Waffe noch mit Schwimmhäuten bedeckt ist, lässt ihn fallen und kehrt zur Wache zurück, anstatt zu schießen. Ein Fahrzeug, dessen einzige Waffe eine Netzkanone ist, tut dies. Einer mit zwei Waffen entscheidet sich nicht für die Netzpistole gegen einen mit Schwimmhäuten versehenen Mann, also feuert er weiterhin seine andere Waffe auf ihn ab (siehe die Residuen).
- `BehavesLike=Web` Partikel bleiben dort, wo sie sind, und werden bis `EndStateAI` animiert. Ein Netzpartikel mit einem Webby `Warhead=` vernetzt die Männer in seiner Zelle in jedem Frame erneut. Jeder andere Sprengkopf macht dort nichts: Sein Treffer verursacht keinen Schaden, was Firestorm ignoriert. `[Web]` von Retail Firestorm hat `Warhead=none`.

Beweise für Firestorm 2.0: Die Sprengkopfschlüssel in `WarheadTypeClass::Read_INI` `0x0066EE30` (Standardwerte vom Konstruktor `0x0066EB10`), `IsWebImmune` in `InfantryTypeClass::Read_INI` `0x004DA8E0`, `WebbedInfantry` im Rules AudioVisual Reader (`0x005C8498`); die Webby-Filiale von `BulletClass::Detonate` `0x004465B0`; der Webarm von `InfantryClass::Take_Damage` `0x004D2380`; `InfantryClass::Doing_AI` `0x004D8A20` und `Get_Image_Data` `0x004D9030`; `Is_Immobilized` (`0x004D5B10`) und seine Leser; `TechnoClass::What_Weapon_Should_I_Use` `0x00629F20`, `Evaluate_Object` `0x0062D516` und `UnitClass::Firing_AI` `0x0064E7A3`; die Partikel-AIs `0x005A7170` (System) und `0x005A4310` (Partikel) und die BehavesLike-Namenstabellen `0x00707B20` und `0x00707D0C`. Code: `sim::combat::world_receiver::web_burst`, `Simulation::infantry_take_web`, `sim::particles::web` und `rules::warhead_type::WarheadWeb`.

Restbestände:
- Außerhalb der Karte besucht Firestorm immer noch die Zellen, die ein großes `WebRadius` erreicht, und installiert ein Websystem auf seiner Dummy-Zelle. VERA überspringt diese Zellen.
- Der Kampf eines Mannes mit Schwimmhäuten beginnt in einem zufälligen Bild. Firestorm bezieht es von einem anderen Generator als dem des Szenarios (`0x0074BE20`, bei `0x004D6643`). VERAs einzige Portierung des Aktionsaufrufs verwendet die des Szenarios, wie dies auch bei Yuri's Revenge der Fall ist. Nur Spiele mit Netzen ziehen es.
- Die Websysteme gehören keinem Haus an, wie in Firestorm. Eine Null `Particle=` erzeugt nichts. Bäume werden nicht getroffen, da ihnen null Schaden nichts zufügt.
- Firestorm setzt das Netz eines Mannes zurück, wenn ein Spiel geladen wird. VERA behält es.
- Feuersturm löst bei einem Mann mit Schwimmhäuten das Auslöseereignis 53 (Gelähmt) aus. Yuri's Revenge verwendet diese Zahl für ein anderes Ereignis, daher erhöht VERA sie nicht.
- Die Waffenwahl von Firestorm lässt zunächst eine Waffe fallen, die zu diesem Zeitpunkt überhaupt nicht feuern kann, beispielsweise eine Waffe, die nachgeladen wird. VERA behält die Schecks von Yuri's Revenge und stellt ihnen die Netzregel auf. Firestorm hat einen Nachlade-Timer für beide Waffen (`+0x128`, eingelesen in `Can_Fire` `0x0062FA12`), sodass nach jedem Schuss beide Waffen als Nachladen angezeigt werden und die Auswahl auf die Primärwaffe zurückfällt. Eine Einheit, deren primäre Waffe die Netzkanone ist, zielt daher beim Nachladen auf einen mit Schwimmhäuten versehenen Mann, lässt ihn fallen und kehrt zur Wache zurück. In VERA feuert es stattdessen seine andere Waffe auf ihn. Mit der Web-Waffe als sekundärer Waffe lässt ihn keines der Spiele fallen.
- Der Webfilter des Computers wird nach der Zielüberprüfung von Yuri's Revenge direkt vor dem Punktestand ausgeführt und nicht dort, wo Firestorms `Evaluate_Object` ihn hat. Jeder von ihnen lehnt nur ein Ziel ab, sodass sich an der Befehl nichts ändert.
- Bei der Waffenauswahl von Firestorm wird nicht gefragt, ob beide Waffen existieren. Eine Einheit, deren einzige Waffennetze ihren leeren Platz für alles aussuchen, was sie nicht netzen kann, und ihr Feuer zurückhält (`UnitClass::Firing_AI` `0x0064E7CD`). Die Wahl von „Yuri's Revenge“ beantwortet die Primärfrage zuerst, wenn ein Platz leer ist (`0x006F3391`), und VERA behält das bei, also feuert eine solche Einheit ihre Netzpistole auf alles: auf ein Fahrzeug und auf einen mit Schwimmhäuten versehenen Mann, sobald ein Viertel seines Netzes übrig ist, das ihn erneut vernetzt, bevor er sich hinlegt. Der Reaper von Firestorm verfügt über zwei Waffen.
- Ein eingesetzter Infanterist, beispielsweise ein GI hinter Sandsäcken, kämpft wie jeder andere und legt sich dann in `Prone` hin, nicht mehr im Einsatz. Firestorm hat keine stationierte Infanterie und Yuri's Revenge hat keine Netze, also ist dies VERAs Wahl.
