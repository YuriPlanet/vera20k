---
layout: default
title: "NPatch-Kompatibilität"
lang: de
---

# NPatch-Kompatibilität

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

NPatch ist ein seit Langem bestehender binärer Patch für Yuri's Revenge, der älter ist als die DLL-basierten Erweiterungen Ares und Phobos. VERA20K implementiert das unterstützte Verhalten in Rust. NPatch steckt in jedem Build und wird von den Daten eines Spiels eingeschaltet, wie Ares: `NPatch=yes` in den Rules-Ebenen, im gewählten Modus oder in der Karte schaltet die Erweiterung ein; ein einzelner Funktionsschlüssel schaltet nur diese Funktion ein. Die globalen Fehlerbehebungs-Ketten brauchen `NPatch=yes`.

```ini
[General]
NPatch=yes
```

`[General] NPatch=` ist der ausdrückliche Hauptschalter. `yes` schaltet jeden NPatch-Pfad ein, auch wenn kein NPatch-eigener Schlüssel vorhanden ist; `no` hält sie aus, auch wenn einer vorhanden ist; fehlt er, entscheiden die Schlüssel weiter unten. Der Schlüssel wird schlicht gelesen, sein bloßes Vorhandensein schaltet NPatch also nicht ein. Das Log nennt entweder diese Antwort oder den entscheidenden NPatch-eigenen Schlüssel.

„NPatch" benennt hier die Familie: CnCVKs ursprüngliches NPatch und seine SE-/AE-Ausgaben, LH_Mouses NPExt-Erweiterung von 2011 darauf und die aktuelle NPSE-2.0-Fortführung. NPExt ist neuer als das ursprüngliche NPatch, aber älter als NPSE 2.0 #359 (2026-07-07); `NPatch=yes` schaltet die implementierte Familie ein, nicht die Behauptung, jeder spätere NPSE-Build sei portiert.

Fehlerbehebungs-Ketten sind strenger: `RuleSet::npatch_fixes` ist nur mit `NPatch=yes` an. Ein einzelner NPatch-Schlüssel schaltet seine eigenen Funktionspfade ein (die Kabinenhaube, das KI-Warteschlangen- oder Build-Limit-Verhalten, das er benennt), nicht jede NPExt-Korrektur. `NPatch=no` oder ein fehlender Hauptschlüssel hält die Korrekturen aus, während ihre automatische Funktionserkennung weiterläuft.

Die Starteinstellung des Spielers, `[VERA] NPatch=Auto|On|Off` (Optionen → Spieloptionen → Erweiterungen), ist die stärkere äußere Antwort und gilt von einem Start zum nächsten. **On** spielt jede NPatch-Funktion und jede NPExt-Korrektur, `[General] NPatch=no` eingeschlossen; **Off** ignoriert den globalen Schalter und jeden Funktionsschlüssel; **Auto** behält die Datenantwort oben. Die verarbeiteten Regeln tragen die Einstellung, sodass ein Spielstand, eine Wiedergabe und jeder Teilnehmer dieselbe Antwort erreichen, und die wirksamen Schalter sind Teil der Netzwerkvereinbarung (`settings.npatch` und `settings.npatch_fixes`); der Start der geladenen Partie vergleicht außerdem die NPatch-Antwort, die eine Karte oder ein Modus ändern kann.

Ohne den globalen Schlüssel entscheidet `rules::npatch_switch` pro Spiel aus jedem Schlüssel, den nur ein NPatch-Leser findet (`VehicleParachute`, `DisableParallelAIQueues` oder dessen ext173-Name `DisableAIParallelProduction`, `EnableAIBuildLimitation`, ein `AIBuildLimit=` eines TechnoTyps, ein `AIPlanningCount=` eines BuildingTyps, `OverlayWalls`, `PlayableCountries` und `SideGateOne/Two`). Retail-Daten enthalten keinen davon, ein Retail-Spiel spielt also wie gamemd. Es gibt keine Build-Funktion: ein schlichtes `cargo run` trägt den Code, und ein Mod, der `NPatch=yes` oder NPatch-Schlüssel mitliefert, spielt NPatch.

Das ältere automatische Beispiel bleibt gültig:

```ini
[General]
VehicleParachute=VEHCHUTE
DisableParallelAIQueues=no
```

Die Schlüssel, die die Verarbeitungspässe lesen, wandern mit den verarbeiteten Regeln (`ProcessedRulesLayers::npatch_inputs`), sodass ein Spielstand, eine Wiedergabe und jeder Teilnehmer dieselbe Antwort aus denselben Dateien entscheiden. Ein Spielstand, der vor dem Schalter geschrieben wurde, konvertiert mit leerer Leseliste und behält NPatch aus, wie diese Partien gespielt wurden ([Speicherkompatibilität](save-compatibility.md) listet jedes Layout).

`[General] VehicleParachute=` wählt die Kabinenhaube für aus der Luft abgeworfene Nicht-Infanterie-Einheiten und fällt auf `Parachute=` zurück, wenn er nicht gesetzt ist. Die Infanterie behält `Parachute=`. Der Name verwendet die beibehaltene Animationsreferenz und die Eigentümer des Asset-Ladens, einschließlich der Beibehaltung leerer Ebenen und `none`-Löschung. Dies folgt NPSE 2.0 #359s ReadGeneral (`0xC31005..0xC31017`) und ObjectClass::Paradrop (`0x5F5ADD`, `0xC2B0E4`, `0xC2FA75`, `0xC2F939`) aus dem [autorenverlinkten Release-Laufwerk](https://zhytat.ysepan.com/). Fallschirmbomben und ihr `IsBomb=`-Zweig bleiben von der aktuellen Abstiegsimplementierung ausgeschlossen.

Pro Gebäude wiederholt `AIPlanningCount=` geeignete Basisplankandidaten vor der Startauswahl (`0x5056C1 → 0xC2C331`). Der Leser speichert ein Byte; der native Vorzeichenschleifenvergleich wiederholt die Zählungen 1–127, während die Null- und High-Bit-Zählungen einen Eintrag behalten. Der bestehende Planer und die RNG-Eigentümer verwalten den resultierenden Kandidatenvektor.

Pro Typ begrenzt `AIBuildLimit=` die KI-Produktion unter Verwendung der vorhandenen Eigentümer für verfolgte und produzierte Zählungen (`Factory_AI`, `0xC335A0..0xC33726`). Positive Grenzwerte schließen Limbo-Fabrikobjekte ein; nicht positive Grenzwerte vergleichen den Betrag mit beiden Zählern, und Null blockiert den Typ. Das Erreichen einer Obergrenze löscht die stehende Wahl, ohne den Basisplan voranzutreiben. Ein abgedecktes Gebäude kann den Bau daher ins Stocken bringen.

Die Marinefahrzeugauswahl von NPSE nutzt den vorhandenen Eigentümer der mobilen Auswahl. House Update fragt die Land- und Seekanäle der Reihe nach (`0xC33AB0`) und teilt die Harvester-Entscheidung und die Teamauswahl. Suggest_New_Object liest den Kanal des Produzenten (`0xC2F130`); Exit, Abbruch und Build-Limit-Ablehnung löschen die entsprechende Auswahl (`0xC33940`, `0xC33B50`, `0xC33570`). Diese Pfade laufen, wenn die Daten des Spiels NPatch einschalten (`rules::npatch_switch`).

Der alte `[General] EnableAIBuildLimitation=yes`-Schalter wendet den gleichen Vergleich auf `BuildLimit=` an (NPExt-ext173-Leser `0xC2D132`, Gate `0xC2CF67`). Der Standardwert ist „Nein". Dies ist Kompatibilität mit dem [älteren NPExt-Release](https://ppmforums.com/topic-29537/npatch-extended-finally-released/); NPSE #359 ersetzte den globalen Schalter durch `AIBuildLimit=`. Wenn ein VERA-Regelsatz beides ausdrücklich setzt, gelten beide Einschränkungen, bevor die Produktion beginnt. Das Löschen einer Auswahl überspringt weder einen unbefriedigten Bauplanknoten noch garantiert es, dass der mobile Auswähler einen Typ ohne Obergrenze wählt.

`[General] DisableParallelAIQueues=` ist standardmäßig „Nein"; sein Schlüssel schaltet NPatch ein. NPatch Extended (ext173) schreibt denselben globalen Schalter `DisableAIParallelProduction=` („ob wir verhindern sollten, dass KI-Fabriken Einheiten ‚klonen'"). Der `ReadGeneral`-Hook von ext173 erreicht den Leser bei `0xC2BDDA..0xC2BDE7`, der `Rules+0x640` schreibt, unmittelbar vor `EnableAIBuildLimitation` bei `Rules+0x641`; `0xC2D482` steuert dieselben fünf Zähler. VERA liest zuerst den NPSE-Namen und wechselt zum ext173-Namen, wenn dieser fehlt oder nicht analysierbar ist. Die Revision aus der Zeit um 2022, die [PR #2877](https://github.com/YuriPlanet/vera20k/pull/2877) diskutiert, legt den Namen pro Typ fest; hier wird nur `[General]` herangezogen, sodass ein Schlüssel in einem Typabschnitt ungelesen bleibt, anstatt diesen globalen Schalter anzusteuern. Der native NPSE-Leser behält das aktuelle Byte (`0xC30303..0xC3031A`); der Rules-Konstruktor setzt es auf Null (`0x66569B`). Mit „Ja" reserviert Factory_AI einen von fünf Hausproduktionszählern vor Kompatibilität, Zuteilung und Bau (`0xC2F07C`): Flugzeuge, Landfahrzeuge, Marinefahrzeuge, Infanterie und Gebäude. Nur Fahrzeuge werden durch `Naval=` geteilt. Der bestehende Eigentümer der Haus-KI-Produktion speichert und hasht diese Zähler.

Mobile Exits werden mit ihrem nativen Klassen-Zulassungspräfix freigegeben, bevor eine spätere Platzierung fehlschlagen kann; Gebäude werden nach erfolgreichem Unlimbo freigegeben (`0xC33940`, `0xC2F184`, `0xC2F1A3`). Abbruch gibt das Haus des gehaltenen Objekts vor der Rückerstattung frei (`0xC2EFB4`). Fehlgeschlagene Starts und PointerExpired behalten ihre Reservierung. Freigaben laufen unabhängig vom Schalter und klemmen vorzeichenbehaftete negative Zählungen auf Null, passend zu den ursprünglichen Hooks.

## Zusätzliche Seiten ohne Ares

`[Sides]` registriert bereits eine vierte und weitere Seiten; `Side=` eines Country wählt sie. Wenn NPatch läuft und Ares aus ist, liest VERA für jede Seite ab Index 3 denselben Ares-Abschnitt pro Seite. Der Abschnittsname ist der Schlüssel aus `[Sides]` (`[Fourth]`, `[Fifth]`, ...), und die Felder tragen die Ares-Namen:

```ini
[Sides]
...
Fourth=x
Fifth=y

[Fourth]
Crew=PLA
Engineer=PLAENG
Technician=PLATECH
DefaultDisguise=PLA
SurvivorDivisor=100
AI.BaseDefenses=FACAN,FASAM
AI.BaseDefenseCounts=25,22,6
ParaDrop.Types=PLA
ParaDrop.Num=8
EVA.Tag=...
Sidebar.MixFileIndex=4
CampaignScore.Background=...
CampaignScore.Name=...
CampaignScore.Transmission=...
CampaignScore.Score=...
MultiplayerScore.Background=...
MultiplayerScore.Name=...
MultiplayerScore.Sidebar=...
MultiplayerScore.Palette=...
ToolTipColor=...
MessageTextColor=...

[Fifth]
Crew=...
Sidebar.MixFileIndex=5
```

Das sind keine NPatch-Aliase: Ein Spiel mit Ares liest sie genauso, ein Spiel ohne beide Erweiterungen liest keine und behält die Stock-Pfade. `Sidebar.MixFileIndex=4` lädt `sidec04.mix`, `5` lädt `sidec05.mix` und so weiter; ohne den Schlüssel gilt der initialisierte Wert der Seite. Es gibt keine NPatch-Vorgaben für `Fourth*`, `FourthLoad`, `[Maximums] _StillUseYuriUI`, EVAMD `Fourth=`, S04/MP04 oder `sidec04`. Für eine andere Datei oder Farbe wird der Ares-Schlüssel direkt in den Abschnitt dieser Seite geschrieben.

`NPatch=yes`, die Starteinstellung **On** oder ein NPatch-eigener Schlüssel aktiviert den Leser für zusätzliche Seiten. Die Ares-SideExt-Schlüssel allein schalten NPatch nicht ein; eine Ares-Mod wird also nicht als NPatch missverstanden.

NPatch ergänzt nur die Optionen, die Ares nicht hat:

```ini
[General]
; seitindizierte Listen für die dritte und weitere Seiten (Seiten 0/1 behalten Stock-Tore)
SideGateOne=,,YAGATE,FGATE,XGATE
SideGateTwo=,,YAGATE,FGATE,XGATE
OverlayWalls=2,26,243,250,6
PlayableCountries=9
```

`OverlayWalls` ordnet der Seite am selben Index ihr Wand-Overlay zu; fehlende Einträge behalten die Stock-Fallbacks GAWALL, NAWALL, Yuri-Wand und vierte Wand. Dieselbe Liste beantwortet auch normale Wandabfragen und Funkenkollisionen. `SideGateOne/Two` sind seitindizierte Torlisten: Eine leere Kommaposition behält den Index, `SideGateOne=,,YAGATE,FGATE,XGATE` legt also `YAGATE` auf Seite 2, `FGATE` auf Seite 3 und `XGATE` auf Seite 4. Ein Tor steht auf der Wand seines eigenen Hauses, wenn das Overlay dem `OverlayWalls`-Eintrag dieser Seite entspricht; eine beschädigte Wand des passenden Overlays darf wieder aufgebaut werden. `PlayableCountries` ist der höchste Country-Index, den eine Random-Ziehung erreichen darf; ohne ihn bleibt es beim Stock-Wert `9`. Er begrenzt die Stock-Ziehung und, während NPatch läuft, auch die gewichtete Ares-Ziehung. Diese Schlüssel sind NPatch-eigen, ihr Vorhandensein schaltet NPatch also ein; die Ares-Schlüssel der zusätzlichen Seiten oben tun das nicht.

## Fehlerbehebungs-Ketten (NPExt-Änderungsprotokoll)

NPatch trägt außerdem die NPExt-Korrekturen (NPatch Extended) mit, die diese Implementierung übernommen hat: Jede Kette behebt einen Defekt des Originalspiels, mit NPatch-Daten sind sie also bewusste, dokumentierte Abweichungen vom nativen Verhalten, keine Paritätskorrekturen. Die Liste und ihre Politik stehen in [#3024](https://github.com/YuriPlanet/vera20k/issues/3024). Retail-Daten schalten keine davon ein. Zwei unabhängige Korrekturen laufen in jedem Build: Eine Kriegsfabrik, die erobert wird, während sie eine Einheit ausgibt, gibt sie weiterhin aus ([#3593](https://github.com/YuriPlanet/vera20k/issues/3593)), und ein `Crashable=`-Transporter wie der Night Hawk, der am Boden zerstört wird, lässt seine Passagiere aussteigen, statt sie zu töten ([#2958](https://github.com/YuriPlanet/vera20k/issues/2958)). Jede implementierte Korrektur hält ihren Issue, den übernommenen NPExt-Eintrag und die native Stelle des Defekts neben dem Rust fest, das sie ändert. Die Abschnitte folgen den Verhaltensketten von #3024.

### Regeln und wiederholte INI-Lesevorgänge

- #2928 (NPExt-Eintrag 5): Ein `[General]`-Durchlauf ohne `PrismSupportModifier=` behält den gespeicherten Prozentsatz exakt, statt ihn erneut mit 100 zu multiplizieren (`ReadGeneral67114F`, Skalierung bei `0x0067116E`). Ein Ares-Build behält Ares' eigene Neuskalierung (`RulesClass_Addition_General_PrismSupportModifier`, `0x1005D040`), die die meisten Werte pro schlüssellosem Durchlauf um eins kürzt.
- #2929 (NPExt-Eintrag 88): Ein Rules-Durchlauf ohne `Pip=` und ohne `OccupyPip=` behält das gespeicherte Bild. `ReadPip` (`0x004748A0`) leitet seinen `ReadString32`-Standard aus dem Slot des gespeicherten Bildes im benachbarten Namensarray ab (`0x0081B9B0`), sodass Bild 3 bei jedem Durchlauf erneut „red" las und 11/12 Ammo/Tiberium, wodurch das Pip driftete. Der Process-Eigentümer entscheidet den Schalter vor dem ersten Durchlauf aus dem Ebenenstapel (`NPatchInputs::fixes_from_layers`, derselbe Eigentümer, den `RuleSet::npatch_fixes` nach der Projektion liest) und reicht ihn an den Typ-Prozessor; ein gespeicherter Name wird weiterhin gescannt, ein unbekannter Name liefert weiterhin 1. Der erste Durchlauf bleibt unverändert.

### Superwaffe und KI-Strategie

- #2933 (NPExt-Eintrag 86): Die Startzuweisung des Geheimlabors zieht gleichmäßig über die verbleibenden Möglichkeiten, entfernt die gewährte und füllt die ganze Liste für weitere Labore neu. Natives `AssignSecretLabProduction68C050` (`68C112..68C1B5`) verwendet die gezogene Position gegen die ursprünglichen Arrays — schrumpfender Bereich, doppelte Vergaben — und kehrt früh zurück, wenn Labore die Typen übersteigen, sodass jedes Labor untätig bleibt. NPExts genaue Neufassung wurde nicht disassembliert; dies implementiert den korrigierten Vertrag, den der Bericht beschreibt. Die Ziehbereiche entsprechen dem nativen Verhalten, solange Labore die Typen nicht übersteigen; jedes neu gefüllte Labor fügt eine Ziehung hinzu.
- #2935 (NPExt-Eintrag 9): Die Auswahl des KI-Superwaffen-Sammelpunkts (`AI_FindBestRallyTarget50CBF0`, Auswahl `0x0050CF38..0x0050D16B`) überspringt einen vollständig getarnten Eintrag, statt dessen `RandomRanged(0, best + 10)`-Ziehung jeden echten Kandidaten schlagen zu lassen.
- #2936 (NPExt-Eintrag 11): Ein vorab ausgewählter ChronoWarp-Klick wird abgelehnt, ohne Schreibvorgang, solange die zugehörige Sphere gehalten wird (IsSuspended, das `Update_Owned_Supers @ 0x0050AF10` auf der IsPowered-Sphere bei Niedrigenergie oder fehlendem Online-Anbieter setzt). Natives `Fire_SW @ 0x004FAE50` startete den Warp über ClickFires PostClick-Ausnahme (`0x006CB933..0x006CB95F`) und löschte dann die Bereitschaft der Sphere und startete ihren Countdown neu, während sie gehalten wurde (`0x004FAEA6..0x004FAEC1`).
- #2938 (NPExt-Eintrag 80): Der Flächenschaden des Psychic-Dominator-Schlags bucht seine Abschüsse auf den Besitzer des Dominators. Native übergibt den Haus-Slot des Gewittersturms (`0x00A9FACC`) — leer ohne aktiven Sturm —, sodass Gebäudeabschüsse weder Punkte noch einen Zähler zerstörter Gebäude erreichten.

### Kampfziel, Befehl, Feuer und Schadenszulässigkeit

- #2985 (NPExt-Eintrag 77): Eine getauchte Einheit mit `LandTargeting=1` lehnt ein Geländeobjekt an Land ab. Natives T41 (`0x006FC7EB..0x006FC868`) liest den Landtyp nur für ein Cell-Ziel; ein Baum ist ein Object-Ziel, und sein Torpedo ist `AG=yes`, sodass U-Boote und Delphine Küstenbäume erzwingen konnten.
- #2982 (NPExt-Eintrag 66): Ein Garnisonsabschuss zahlt dem Schützen, nicht dem nächsten Besatzungsmitglied in der Reihe. FireAt erhöht den Feuerindex des Gebäudes, bevor seine Kugel tötet (`0x006FF031..0x006FF085`), und Record_The_Kills Zweig 4 (`0x00702F98..0x00702FEA`) liest diesen nach dem Erhöhen gelesenen Slot, sodass ein einzelner Besatzer die Gutschrift ganz verfehlen konnte. Der Schütze ist der Rotationsslot einen Schritt zurück. Besatzer, die zwischen Schuss und Abschuss das Gebäude verlassen, behalten den aufgezeichneten Rest des veralteten Slots.
- #2937 (NPExt-Eintrag 41): Der passive Erfassungsscan (die Kandidaten-Gates von `TechnoClass::Greatest_Threat @ 0x006F8DF0`) lehnt einen unverwundbaren Kandidaten ab. Die nativen Gates G1..G13 haben keinen Unverwundbarkeitszweig — der Eiserner Vorhang wird nur empfängerseitig durchgesetzt —, sodass die automatische Erfassung Feuer in Einheiten unter dem Vorhang schüttete. Die Erfassungs- und Besetzungsscans (Masken `0x200`, `0x8000`, `0x10000`) bleiben nativ.
- #2942 (NPExt-Eintrag 7): Eine zeitliche Auslöschung zahlt eine allianzgebundene Veteranenauszeichnung. Native zahlt die `VeterancyStruct::Add` des Updates (`0x0071A917..0x0071A978`, kein Allianztest) und Record_The_Kills Auszeichnung (`0x00702D40`, für Verbündete genullt) zusammen — verbündete Opfer zahlten einmal, feindliche doppelt.
- #2945 (NPExt-Eintrag 54): Ein NULL-`Assign_Target` (`0x006FCF5B`) mitten im Feuerstoß behält den Stoß-Slot, statt ihn zurückzusetzen, sodass der unterbrochene Stoß fortgesetzt wird und die volle ROF weiterhin Stöße trennt — der Abbruch überspringt das Nachladen nicht mehr.
- #2955 (NPExt-Eintrag 10): Der Minenarbeiter-Rückfall des Wach-Hotkeys (der Unit-Slave-Manager-/Harvester-Zweig von `Guard730D60`) verlangt den Besitz des ausgebenden Hauses. Native paart diesen besitzfreien Zweig mit der besitzfreien Neuaufgabe des MegaMission-Ausführers (Queue `0x004C73B9`), sodass ein fremder Erntefahrzeug, das in die Auswahl geriet, im Bereichswachen stecken bleiben konnte.
- #2961 (NPExt-Eintrag 72): Der Feuerfehler-Zellzweig (`0x006FC7EB..0x006FC868`) liest nur LandTargeting, sodass ein Schütze mit `NavalTargeting=6` (Hunde, Terror- und Chaos-Drohnen) eine Wasser- oder Strandzelle erzwingen konnte. Unter NPatch lehnt dieser Schützentyp (`+0x600`) die Zelle ab; jeder andere Schütze bleibt unverändert.
- #2968 (NPExt-Eintrag 65): HP genau auf `strength >> 1` zählt als gelbe Seite, sodass der Treffer darauf der `DamageState::Yellow`-Übergang ist (gelbe Tags 39/42, das Signal für beschädigte Gebäude) und der nächste Treffer von ihr kein zweiter Übergang. Natives `Object5F5390` antwortet nur für `half <= previous && post < half` mit Yellow, sodass die exakte Grenze Damaged blieb und die Ergebnistabelle von `BuildingClass::ReceiveDamage @ 0x00442230` (`0x00442476`) die globale `BuildingDamageSound`-Anforderung (`0x00442706`) nie erreichte.
- #2963 (NPExt-Eintrag 4): Ein absturzverriegeltes Flugzeug (die `Crashable`-Verriegelung hält noch vor dem Aufprall) feuert weder noch nimmt es einen neuen Schuss an. Natives T19 (`0x006FC2D2`) prüft nur das fallende Byte `+0x8D`, und die Techno-Ziel-Gates T12..T18 (`0x006FC1B6`) haben keinen Absturzzweig, sodass ein Rocketeer während des Sinkens feuern und bis zum Aufprall anvisiert werden konnte. Der passive Erfassungsscan lehnt bereits Wracks mit `Health == 0` ab; dies deckt ausdrückliches und erzwungenes Angreifen ab. `GameEntity::is_ai_alive` behält seinen Absturzzweig, sodass ein Crashable-Wrack bis zur Landung weiter aktualisiert wird.
- #2981 (NPExt-Eintrag 55): Die Veteranenauszeichnung eines Abschusses teilt durch die EIGENEN Kostenfaktoren des Empfängers. Natives `Record_The_Kill` (`0x00702ED1..0x00702FD4`) bepreist jeden Empfängerzweig über das Haus des Opfers, sodass Industrieanlagen oder Länderrabatte des Opfershauses die Beförderungsgeschwindigkeit des Killers verzerrten.
- #2950 (NPExt-Eintrag 38): Strahlung tötet einen Infanteristen mit Health 0 nicht erneut. Fuß-Strahlung (`0x004DA554..0x004DA635`) hat kein Health-Gate, und `TechnoClass::ReceiveDamage` meldet bei Health 0 erneut Dead (`0x0070202E`), sodass ein Soldat, der an einem `InfDeath=1/2`-Sprengkopf in einem Strahlungsfeld starb, die Todesleiter ein zweites Mal durchlief. Unter NPatch kehrt der Strahlungsschritt vor seinem Zelllesen zurück.
- #2957 (NPExt-Eintrag 26): Ein Parasit, dessen Flugzeugwirt im Flug stirbt, steigt an der Luftkoordinate des Wirts aus und stürzt dort ab. Natives `CanPlaceAtVictim` lehnt einen Luftwirt ab (`0x0062AB52`), und `GetReleaseCoords` (`0x0062AC30`) schnappt den Ausstieg auf die Bodenzeile unter dem Abschuss, sodass eine Terror-Drohne ein Flugzeug auf Bodenhöhe verließ. Unter NPatch behält die Freigabe die Weltkoordinate des Opfers samt Z und der platzierte Eigentümer führt `FootClass::Crash` statt stehender Befehle aus; der Ares-Bombenabwurf-Zweig weicht dem. Stock behält das Bodenschnappen.
- #2952 (NPExt-Eintrag 92): Ein unerzwungener Angriffsklick auf ein Ziel, das der gewählte Sprengkopf nicht beeinflussen kann, erhält keine Angriffsaktion. GetFireError prüft Verses und Gedankenkontrolle, nicht die `Radiation=`/`ImmuneToRadiation=`-Gates von ReceiveDamage (`0x701BFE`), `PsychicDamage=`/`ImmuneToPsionicWeapons=` (`0x701C31`) oder `Poison=`/`ImmuneToPoison=` (`0x701C64`), sodass `shot_is_illegal` die Typimmunität des Empfängers über den gemeinsamen Eigentümer `warhead_type_immunity` erfragt. Das Psychedelic-/ImmuneToPsionics-Paar bleibt außen vor (die T26-Prüfung lehnt es bereits ab), ein erzwungener Befehl bleibt die Überschreibung, und der Infiltrate-/C4-Zweig behält seinen Gebäudebefehl. Stock bleibt unverändert.
- #2947 (NPExt-Eintrag 44): Eine `Suicide=`-Waffe in einem nicht primären Slot führt weiterhin die `DeathWeapon` des Typs aus. Der native Todeszweig liest `CurrentWeaponNumber` (`+0x138`, der IFVMode des Schützen oder 0), sodass ein gemoddeter `Explodes=no`-Typ, der eine sekundäre Selbstmordwaffe abfeuert, sich nur selbst zerstörte und das Ziel unberührt ließ. Das Selbst-Paket markiert das Feuern als Selbstmord, und der Zweig behandelt den abgefeuerten Slot unter dem Schalter als nummeriert; der Schuss wird nicht gestartet, sodass der Terrorist und der IFV-Passagier ihre native einzelne Explosion behalten. Stock bleibt unverändert.
- #2944 (NPExt-Eintrag 14): Eine Welle behält den Waffenindex von FireAt, und ihre laufende Geometrie liest das `GetFLH` dieses Slots neu, nicht das fest verdrahtete `GetFLH(0)` (`0x00762AF0`, `0x00762CA9`); der Schallzellenschaden (`WaveClass::DamageArea @ 0x0075F330`, `0x0075F395`) liest `AmbientDamage` und Sprengkopf dieses Slots; und der `SpawnRadBeam`-Anker des Strahlungsstrahls (`0x006FD620`) folgt dem feuernden Slot. Retail erreicht den FLH-Zweig über `TELE`s Secondary `MagneShake` und die `Weapon10/11` des FV; der Schallzweig ist in Retail-Daten ruhend. Stock behält den primären Slot, und der Index der Welle bleibt ungesetzt, sodass sich der Zustands-Hash von Stock nicht ändert.
- #2949 (NPExt-Eintrag 43): Ein `Burst=1`-Schuss einer Unit verbraucht eine Zwei-Slot-Parität, sodass der laterale FLH-Spiegel die Raketenstarts der Aegis abwechselt; der native Rest wickelte den Index auf 0, und jeder Schuss ging von derselben Seite aus. Nur Units nehmen es — DESO und SHK sind Infanterie und behalten den nativen Slot —, der gespeicherte Index bleibt 0/1, und ein Mehrfach-Slot-Stoß bleibt unverändert.

### Waffe, Welle und Projektil: Quelle, Pfad und Reichweite

- #2946 (NPExt-Eintrag 59): Die GetROF-Frühausgabe für Schallwaffen und laufende Funken-/Feuer-/Railgun-Systeme (`0x006FCFE0..0x006FD036`) nimmt auch die ROF-Fähigkeitsreduktion (`0x006FD0E2..0x006FD14C`) mit, sodass erfahrene und Elite-Delphine, Kalmare und Effektwaffen ihren Nachladebonus behalten.
- #2948 (NPExt-Eintrag 84): Die InRange-Armierungsobergrenze über strukturellen Brücken (`0x006F74D7..0x006F7504`) befragt `SubjectToCliffs=` des Projektils — ein Projektil, das Klippen ignoriert, darf ein Deck drei oder mehr Ebenen höher beschießen; klippenbeachtende Bogenschüsse bleiben abgelehnt.
- #2951 (NPExt-Eintrag 99): Eine Rakete, deren Flugzeugziel stirbt oder deren Lebenszeit abläuft, während sie ein Heimatlandepad hat und nicht in der Luft ist, verliert das Ziel, statt die Bodenzelle zu nehmen. Die native PointerExpired-Reparatur (`LoseTarget468430` / `PointerExpired468517` Zellsubstitution) behandelt das tief fliegende Flugzeug als gewöhnlich, sodass Flugabwehrfeuer, das ein landendes Flugzeug abschoss, in die Luftbasis flog. Das Pad (Aircraft+0x6CC) bleibt für die Lebensdauer des Flugzeugs gesetzt, sodass geparkte und abfliegende Flugzeuge den Zweig ebenfalls nehmen.
- #2986 (NPExt-Eintrag 85): Die Magnetwelle klingt ab, sobald ihr gehaltenes Ziel die `Range=` der Waffe 0 seines Besitzers verlässt. Der native Tracking-Abbau (`WaveClass::Update_Wave @ 0x00762AF0`) überspringt Typ 3, sodass ein Magnetron-Strahl seinem Ziel in jeder Entfernung folgte. Die 2172-Lepton-Grenze der anderen Typen würde Strahlen innerhalb der 12-Zellen-Reichweite des Retail-MagneticBeam beenden.

### Gebäudeplatzierung, Bau, Wirtschaft und Sensoren

- #2930 (NPExt-Eintrag 53): Der Ringradius des ausgewählten Gebäudes (`GetSensorRange @ 0x004566B0`) befragt `SensorArray=` nicht mehr — ein Gebäude mit `SensorArray=yes` fällt auf seinen normalen Waffenreichweitenradius zurück, statt `CloakRadiusInCells=` zu zeichnen. Der Zweig des Tarnungsgenerators behält das native Verhalten.
- #2953 (NPExt-Eintrag 17): Der Sammelpunkt einer Marinefabrik akzeptiert nur eine aufgelöste Wasserzelle. Natives `SetRallyPoint` (`0x00443860`) löst den Klick in der Amphibienzone auf, sodass Landkacheln in dieser Zone akzeptiert wurden und die Schiffe strandeten. Ein abgelehnter Klick spielt weiterhin die Sammelpunkt-Ansage, und eine eröffnende Werft, deren Versatzzelle Land ist, erhält keinen Sammelpunkt.
- #2965 (NPExt-Eintrag 6): Eine abgelehnte `UndeploysInto=`-Umwandlung (`BuildingClass::Mission_Selling @ 0x00449C30`, der Unlimbo-Rückerstattungsschwanz `0x0044A16B..0x0044A176`) löscht die nie platzierte Limbo-Unit mit dem Gebäude. Native behält sie, sodass ihr `Add_Tracking @ 0x004FF700`-Zähler weiter in ShortGames BaseUnit-Summe und das Niederlage-Gate (`HouseClass::Update` `0x004F8E92..0x004F8F77`) einfloss und dieses das geleerte Haus nie für besiegt erklärte. Dies ist Teil von #2965: das Abrüsten einer bereits verkauften Werft ist eine separate Lücke zwischen VERA und dem nativen Verhalten.
- #2966 (NPExt-Eintrag 34): Ein Gebäude mit `CanBeOccupied=` lehnt jeden Eintretenden bei oder unter roter Gesundheit ab, den Besitzer eingeschlossen (`BuildingClass::CanBeOccupiedBy @ 0x00457CE0`, `IsRedHP` bei `0x00457D8F`), sodass Infanterie, die aus einem Gefechtsbunker entlassen wurde, den ihr eigenes Haus auf Rot fallen ließ, ihn nie wieder besetzen konnte. Unter NPatch ist das eigene Haus des Gebäudes ausgenommen; andere Häuser behalten die Ablehnung.
- #2971 (NPExt-Eintrag 95): Ein Tech-Gebäude (`NeedsEngineer=`) im Besitz eines MultiplayPassive-Hauses überspringt Grand_Openings Füllung Idle18 + Active3..6, und das erneute Ausführen von `Grand_Opening` bei der Eroberung (`BuildingClass::ChangeOwner`, `0x00448CEF`) füllt diese leeren Slots, sobald ein nicht passives Haus es besitzt. Native füllt sie beim ersten Öffnen (`0x0044632E..0x00446374`) ohne Besitzzweig, sodass ein besitzloser Ölbohrturm aus der Szenarioplatzierung förderte. Die Platzierung für ein echtes Haus behält die native Füllung; ein an ein passives Haus zurückgegebenes Gebäude behält die Slots, die es hat.
- #2978 (NPExt-Eintrag 18): Der Prismenunterstützer-Lauf (`0x0044B357..0x0044B4BD`) lehnt einen Turm im Körperzustand 0 ab (Building+534), sodass unfertige Türme während des Basisaufbaus keine Strahlen mehr beitragen. Ein Turm, der verkauft wird, ist im selben Zustand und wird ebenfalls abgelehnt.
- #2972 (NPExt-Eintrag 12): Ein vom Spieler gebautes `SensorArray=`-Gebäude stempelt seine `SensorsSight=`- und `DetectDisguiseRange=`-Kreise beim Öffnen trotz der Construction-Mission, und Limbo entfernt genau diese gestempelte Ablage. Natives `AddSensorArrayAt @ 0x00455820` lehnt eine wirksame Construction-Mission ab (die Mission, die ein gebautes NAPSIS noch hält), während seine Entfernung den Live-Eigentümer und das vorzeichenbehaftete `CloakRadiusInCells=`-Byte neu las, was negative Randzählungen hinterließ und die Abdeckung des Eroberers löschte. Der Erbauer behält seinen Kreis nach einer Eroberung (native Besitzerasymmetrie, Rest). Ares' gezählter Sensor-Slot bleibt außerhalb des Pfads, solange dieser Schalter an ist.
- #2960 (NPExt-Eintrag 71): Eine Industrieanlage rabattiert keinen organischen VehicleType (Delphin, Kalmar). Natives `TechnoTypeClass::Cost_Of` (0x00711F00) wählt den UnitsCostBonus-Slot über RTTI und hat keinen organischen Zweig, sodass `FactoryPlant` sie ebenfalls multiplizierte; NPatch behält die `Cost*Mult` des Landes und lässt den Anlagenfaktor fallen.
- #2954 (NPExt-Eintrag 49): Eine noch im Bau befindliche Kriegsfabrik (`Building+534` ist 0) hält ihr fertiges Fahrzeug zurück, statt es auszugeben. Natives `Factory_AI` steuert nur den Produktionsstart, und der Ausgang (`BuildingClass::Exit_Object @ 0x00443C60`) und der `PLACE`-Schwanz des Strips hatten keine Bauzulassung, sodass das Fahrzeug die unfertige Fabrik in ihren eigenen Grundriss verließ und stecken blieb. Das Zurückhalten betrifft nur einen `WeaponsFactory=`-Produzenten; Klonbehälter, Krankenhäuser, Waffenkammern, Transporter und Verstärkungsausgänge behalten jede native Zulassung, und ein manuelles `PLACE` hält das fertige Objekt für einen späteren Ausgang zurück.

### Bewegung, Absturz, Ausstieg, Garnison und Lebenszyklus

- #2934 (NPExt-Eintrag 4): Das Ende der `MakeInfantry=`-Animation (`AnimClass::AI @ 0x00423AC0`, abgelehnter-Unlimbo-Zweig `0x00424B23`) gibt die fehlgeschlagene Erzeugung frei, statt sie im Limbo zu lassen. Nativ allokierte ein Genetischer Mutator über einer besetzten Zelle bei jedem abgeschlossenen Frame einen neuen Rohling und zerstörte den abgelehnten nie — unbegrenztes Objektwachstum, solange die Zelle blockiert blieb. Die Animation setzt ihre Stufe weiterhin zurück und versucht es erneut.
- #2956 (NPExt-Eintrag 19, Teile 1–3): Eine vom Magnetron gehobene Einheit bewegt sich nicht selbst — gehaltene Fortbewegung spielt keine Bewegungsklänge, fliegt mit ihrer gewöhnlichen `Speed=` statt der höheren `JumpjetSpeed=` des Typs, und ein Abwurf spielt weder die Absturzstimme noch den Absturzklang. Native ließ den eigenen Fuß-Bewegungsklang-Schwanz des Opfers über die gehaltene Jumpjet-Route laufen (`FootClass::AI @ 0x004DA530`), dessen Überspringen auch die Main-RNG-Ziehung dieses Schwanzes fallen ließ (`0x004DAACB`), kopierte den Jumpjet-Block bei `0x54AD5C` und setzte die Absturzverriegelung der Abwurfkante (`0x004DEBD3..0x004DEC5F`). Die Behauptung des Änderungsprotokolls über den Tod gehaltener Flugzeuge ist falsch: Native nimmt die Flugzeug-Todesexplosion (`0x0041661F`), dann `Crash` (`0x00416694`) und den Jumpjet-Abwurf (`0x0054AF33..0x0054AF60`), und VERA fällt bereits so.
- #2967 (NPExt-Eintrag 52): Eine manuelle Garnisonsfreigabe ohne Ringausgang ist unter NPatch ein No-op statt `KillOccupants(NULL)` (`SellBuilding @ 0x004580A9`, Kein-Ausgang-Zweig `0x00458180..0x00458190`), sodass eine eingemauerte Garnison nicht mehr ohne Abschussaufzeichnung verschwindet.
- #2983 (NPExt-Eintrag 69): Die Wasser-`DoAction`-Neuzuordnung (`InfantryClass::Do_Action @ 0x0051D6F0`) bildet Down wie Walk/Stop auf Tread ab, sodass Tanya oder ein SEAL, der befiehlt, sich auf Wasser hinzulegen, die Tread-Pose verwendet statt der nativen Schwimm-/Steh-Inkonsistenz.

### Eroberung, Gedankenkontrolle, Heben und Vergeltung

- #2939 (NPExt-Eintrag 81): Eine C4-Sprengung, ein tödliches erzwungenes Paket bei der aktuellen Gesundheit des Gebäudes (`BuildingClass::Update`), löst weiterhin den NotifyUnderAttack-Alarm des Besitzers vor dem Todesnachspiel aus. Nativer nichttödlicher Trefferantwortblock lief für dieses Paket nie.
- #2977 (NPExt-Eintrag 42): Ein KI-Opfer, das bereits ein Angriffsziel hält, überschreibt seine Mission nicht mehr für jeden akzeptierten Treffer (`ShouldRetaliate`s Zweig für bestehende Ziele, `0x0070884A`). Native wandte diesen Zweig nur auf ein menschliches Haus an, sodass konzentriertes Feuer jeden KI-Verteidiger auf den neuesten Angreifer richtete. Die vom Bericht beschriebene Ladeschleife von Gefechtsfestung/Prismaturm ist dieselbe Neuausrichtung; sie hat keine separate Laufzeitreproduktion.
- #2943 (NPExt-Eintrag 13): Der Absturz eines Helikopters mit `BalloonHover=no` nimmt den DeathWeapon-Zweig, nicht nur den `BalloonHover=yes`-Zweig (Absturzende von `FootClass`); ein abstürzender Helikopter feuert jetzt seine Todeswaffe, ob er ballonartig schwebt oder fällt.
- #2959 (NPExt-Eintrag 58): Wenn der Besitzer eines Kalmars besiegt wird und der Fresser stirbt, wird der `ParalysisTimer` des Wirts zusammen mit der fallengelassenen `Parasite.Victim`-Verknüpfung gelöscht. Native löschte nur die Verknüpfung (`0x004D998C..0x004D99A4`) und ließ das Schiff für immer gelähmt.
- #2962 (NPExt-Eintrag 74, Teile 1 und 2): Stop auf einem hebenden Magnetron gibt das Heben frei (`0x004C75F8`-Schwanz), und eine Welle, die abklingt — bei einem Zielwechsel oder am Ende ihrer Verfolgung —, gibt das Opfer frei, das sie noch hält. Nativer IDLE-Event löschte nur Funk, Ziel und Zielobjekt, sodass der Strahl endete, während das Opfer weiterflog.
- #2973 (NPExt-Eintrag 30): Das Erobern eines Gebäudes löscht jedes Angriffsziel anderer Entitäten, das es noch benennt (Missionsschwanz von `ChangeOwner`, `0x00448CEF`), und eine C4-Platzierung wird abgelehnt, wenn das Ziel bereits mit dem Platzierenden verbündet ist, sodass Tanya oder Boris die Eroberung nicht sprengen können.
- #2974 (NPExt-Eintrag 62): Die Kontrollverknüpfung eines garnisonierten Psychikers folgt der äußersten Transporthülle statt seiner veralteten gespeicherten Position; der Ursprung nutzt die `TechnoClass+0x11C`-Kette.
- #2975 (NPExt-Eintrag 63): Das Auswählen einer Gefechtsfestung oder eines Transporters legt die Kontrollverknüpfungen der darin fahrenden Psychiker offen, über `CaptureManagerClass::DrawLinks`.
- #2976 (NPExt-Eintrag 64): Ein Kontrollring, dessen Besitzer getarnt ist, wird nicht gezeichnet, bis der Besitzer sich enttarnt; die Animation und ihr Zustand bleiben unberührt.
- #2969 (NPExt-Eintrag 68): Die Ingenieur-Eroberung eines gedankenkontrollierten Gebäudes löst die Verknüpfung des alten Kontrolleurs. Natives `TechnoClass::ChangeOwner` löscht nur den ursprünglichen Besitzer +2E0, sodass der `CaptureManager`-Knoten, der +2C0-Kontrolleur, der Ring und der +2CC-Hauskontrolleur überlebten und das Gebäude weiter gegen das Limit des Kontrolleurs zählte. Unter NPatch ruft die gewöhnliche Strukturübergabe zuerst `FreeUnit` auf dem alten Kontrolleur auf und löscht dann +2CC mit dem +2E0-Schreibvorgang; eine Gedankenkontroll-Freigabe behält ihre eigene Reihenfolge.

### UI, Darstellung, Audio und Szenariolebensdauer

- #2931 (NPExt-Eintrag 79): Szenariowechsel löschen das Bildschirmwackeln. Nativ ist der Versatz die `+4`/`+8` der globalen Map (`0x0087F7E8`), die nur abklingt, während Kampfeingaben laufen (`0x004F4BB0`), sodass ein Abbruch mitten im Wackeln das nächste Spiel mit übrig gebliebener Kamerabewegung startete.
- #2932 (NPExt-Einträge 82-83): Die Anfangs-Veteranenlisten eines Landes gelten für jede trainierbare Kategorie in der Seitenleiste, und ein Marinentyp übernimmt nie das vom Spion gewährte Veteranenflag der Kriegsfabrik (nur die Anfangs-Veteranen seines Landes).
- #2940 (NPExt-Eintrag 89): Eine bloße Superwaffen-Auswahl wird durch eine Kontrollgruppentaste oder durch die Reparieren-/Verkaufen-Umschalter abgebrochen, passend zu den Modi, die diese Display-Setzer bereits löschen (`0x004AC660`, `0x004AC8C0`, `0x00731205`).
- #2941 (NPExt-Eintrag 95): Ein Tastenloslassen löscht den Zustand der gehaltenen Taste, auch wenn das Pause-Gate die Kante ablehnt, sodass eine gehaltene Scrolltaste die Kamera nach einer Pause oder einem Fokusverlust nicht weiterbewegen kann.
- #2970 (NPExt-Eintrag 73): Ein Gebäude, das die Selling-Mission beginnt, gibt seine Gattling-`Report=`-Schleife sofort frei, statt auf die Limbo-Freigabe der Stufe 2 zu warten (`0x006F6C6B`), sodass eine verkaufte Gatling-Kanone still ist.
- #2979 (NPExt-Eintrag 28): Die Warp-Sprosse der Aktionsbestimmung fängt auch einen noch einwarpenden Akteur über einem Entitätsziel ab. Native beschränkt den Einwarp-Zweig auf Cell-Ziele, sodass ein Chrono-Legionär vor dem Auftauchen zur reinen Waffenreichweiten-Alternative der Angriffssprosse durchfiel und einen Erzwingungs-Angriffscursor über Verbündeten zeigte. Die Sprosse antwortet auf jedes Objektziel während des Einwarpens, Feinde eingeschlossen.
- #2980 (NPExt-Eintrag 45): Der T-Typauswahl-Seedsatz vergrößert nicht mehr den `DeploysInto`/`UndeploysInto`-Gegentyp (`TypeSelect__BuildSeedTypeIDs @ 0x00732D10`, Type+0x404/+0x408), sodass T mit ausgewähltem MCV nur MCVs sammelt, statt auch die Konstruktionswerft zu nehmen, und umgekehrt. Ein Ares-Build folgt `TypeSelectUseDeploy=`.
- #2984 (NPExt-Eintrag 70): Der Klang zum Entfernen der Gedankenkontrolle spielt nur für die beiden Beteiligten — den (ehemaligen) Kontrolleur und den Besitzer, zu dem die Einheit zurückkehrt. Native gab ein schlichtes positionelles VocAt ohne Hausfilter aus, sodass jeder Spieler es hörte.
- #2964 (NPExt-Eintrag 15): Ein `Spawned=yes`-Flugzeug ist nicht auswählbar. Stocks `ObjectClass::CanBeSelected` (0x005F6C30) liest nur `Selectable=`, und seine `TechnoClass::IsControllable`-Ablehnung (0x00700C40) ließ den Typ per Ziehrahmen auswählbar; NPExts ext173-Hook (`0x5F6C5C -> 0xC2D1DB`, `WhatAmI==2`, `[type+0xD54]`) schließt das. Nur NPExt-Builds ändern sich; NPSE 2.0 behält das ursprüngliche Verhalten.

## Originalprojekt und Autoren

VERA20K implementiert das dokumentierte Verhalten in Rust. Es lädt `gamemd.exe` weder noch patcht es sie, und es verteilt keine NPatch-Binärdateien weiter.

NPatch (NewPatch) ist eine RockPatch-basierte YR-Plattform, die von **CnCVK (VK)**, einem ehemaligen RockPatch-Entwickler, erstellt wurde. Das Projekt hat mehrere Ausgaben:

- **NPatch 1.00** – die Originalversion, veröffentlicht von CnCVK.
- **NPatch Extended (NPExt)** – im Januar 2011 von **LH_Mouse** als Erweiterung von NPatch SE/AE veröffentlicht; das Handbuch ist NPExt #169 (2011) und dankt pd und CnCVK. Es ist neuer als das ursprüngliche NPatch, aber älter als NPSE 2.0. VERAs Legacy-Pfad `EnableAIBuildLimitation` zitiert den NPExt-Leser `ext173` (`0xC2D132`, Gate `0xC2CF67`).
- **NPatch Special Edition (NPSE)** – Installer #0020 auf CnCVKs NPatch-Downloadseite. Das Handbuch und das Änderungsprotokoll von **NPSE 2.0 #359** stammen von **lydjjlyd**; der letzte Eintrag ist auf den 2026-07-07 datiert.
- **NPatch Autumn Edition (NPAE)** – Installationsprogramm Nr. 0011 auf derselben Seite.

Das NPSE-2.0-Handbuch nennt seine Tester **我爱二次元**, **蓝天白云fd**, **好人先昇**, **行少** und **凌敏SHOS**. Dieses Handbuch und seine Veröffentlichung sind die Quelle für die oben genannten `0xC3xxxx`-Adressen.

简体中文：[Erweiterungsunterstützung und ursprüngliche Autoren](../zh-CN/credits.md)。

<a id="cross-extension-compatibility"></a>
## Kompatibilität zwischen Erweiterungen

Ares, Phobos und NPatch sind orthogonal und mischbar. Ares und NPatch stecken in jedem Build, und die Daten eines Spiels schalten sie ein ([Ares](ares.md), `rules::npatch_switch`), ebenso wie den portierten Teil von Phobos; der Rest von Phobos ist noch nicht portiert, daher hat ihn kein Build ([Phobos](phobos.md)).

Jede implementierte Funktion muss weiterhin arbeiten, wenn Ares läuft oder die anderen Fähigkeiten einkompiliert sind. Eine Kette darf vom **eigenen** Zustand einer anderen Fähigkeit abhängen (zum Beispiel einem Phobos-Schlüssel, den nur ein Phobos-Typ liest), aber sie darf nicht annehmen, dass die anderen Funktionen fehlen, und sie darf keinen Zustand erneut besitzen, den eine andere Fähigkeit bereits besitzt. Wenn zwei Erweiterungen dieselbe native Stelle berühren, gewinnt eine von ihnen durch nativen Vorrang, und die andere behält ihren eigenen Eigentümer — die Phobos-Strahlungsaktivierung, die die Retail-Aktivierung ersetzt, wobei die Retail-Substitution für Builds ohne die Fähigkeit erhalten bleibt, ist das Muster, dem zu folgen ist.

Zusätzliche Seiten haben nur ein Vokabular: den Ares-Abschnitt pro Seite (`[Fourth]`, `[Fifth]`, ...). NPatch aktiviert diesen Leser für Seiten ab 3, wenn Ares aus ist, definiert aber keine parallelen `[General] Fourth*`, `[AI] FourthBaseDefenses=`, EVAMD `Fourth=` oder `FourthLoad`-Sätze. Ares und NPatch können sich daher nicht Feld für Feld widersprechen: Beide lesen denselben Schlüssel, und der initialisierte Wert der Seite ist der einzige Fallback.

Die Build-Fähigkeit wird pro Kombination aufgezeichnet: Ein Spielstand aus einer Kombination lässt sich nicht in einer anderen laden, sodass ein gemischter Build nie einen Spielstand liest, der von einem Build mit einer einzelnen Erweiterung geschrieben wurde. NPatch verließ diese Matrix, als es ein Schalter pro Spiel wurde: Jeder Build trägt es, und ein Spiel mit NPatch-Schlüsseln unterscheidet sich von einem Stock-Spiel durch seinen Rules-Digest, nicht durch den Build-Stempel. Ein Spielstand, der von einem Build mit noch vorhandener `npatch`-Funktion geschrieben wurde, nennt diese Fähigkeit und wird vom aktuellen Build abgelehnt, der die Abweichung benennt.
