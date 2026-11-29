---
layout: default
title: "Persönlichkeiten von Gefechtskommandanten"
lang: de
---

# Persönlichkeiten von Gefechtskommandanten <a id="skirmish-commander-personalities"></a>

[English](../ini-commander-personalities.md) · [简体中文](../zh-CN/ini-commander-personalities.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Eine *Persönlichkeit* ist ein benanntes Bündel aus zwei Dingen: einer Neigung des Auslösers der Scharmützel-KI und einer Reihe kurzer Feedback-Einträge, die wie bei einer Kampagnenübertragung über das Radarfilmfenster abgespielt werden. Das Datenmodell ist dem `AIPersonalityDefinition` (`Schemas/xsd/SkirmishAI/AssetTypeAIPersonalityDefinition.xsd` im RA3 MOD SDK) von Red Alert 3 nachempfunden. Bei den Clips handelt es sich um die Talking Heads von RA3, die im Bink-Format von RA2 neu kodiert wurden.

Dies ist eine Produkterweiterung. gamemd hat weder Persönlichkeiten noch diese Videos, daher wird hier nicht eine native Adresse genannt: Die einzigen nativen Pfade, die es speist, sind diejenigen, auf die es projiziert (`draw_ai_trigger`, der Team-Timer, `House+0x565C`).

**Zuweisung ist Opt-In.** Ein Haus, für das nichts angefordert wurde, behält personality = None, und jeder Verbraucher übernimmt seinen nativen Zweig: Kein Auslöser wird verweigert oder neu gewichtet, keine Teamverzögerung wird skaliert, kein Clip wird abgespielt. Einzelhandelsdaten – die überhaupt kein `[AIPersonalities]` haben – bleiben unberührt.

## Registrierung <a id="registry"></a>

```ini
[AIPersonalities]
0=Warren
1=Oleg
```

`N=Name` benennt die `[Name]` Abschnitte, die Persönlichkeiten sind. Der Index ist die Identität, die eine Sicherungsdatei speichert, daher ist das Anhängen sicher, das Neuordnen jedoch nicht. Ein Name ohne Abschnitt gibt eine Warnung aus und wird übersprungen.

## Eine Persönlichkeit <a id="one-personality"></a>

```ini
[Warren]
Country=Americans,British,French,Germans,Alliance
DisplayName=Personality:Warren
DisplayDesc=Personality:Warren:Desc

TriggerDeny=0CA2F7C0-G
TriggerWeight.0CA2F7C0-G=150
TriggerRatio=90
TeamDelayPercent=110

Entry0.Key=StartGame
Entry0.Video=AWAGR1
Entry0.To=ALLIES
Entry1.Key=FirstSeen
Entry1.Video=AWATG1
Entry1.To=ENEMIES
Entry1.Timeout=9999999
```

| Schlüssel | Wert | Standard | Was es tut |
|---|---|---|---|
| `Country=` | `[Countries]` Schlüssel, durch Komma oder Leerzeichen getrennt, auf jeden Fall; `*` oder `All` für jedes Land | abwesend = jedes Land | Welchen Ländern diese Persönlichkeit angeboten werden kann, mit der Granularität von `rules.ini` `Owner=`. Exakte Schlüsselübereinstimmung: keine Seitenerweiterung, keine `ParentCountry=`-Vererbung, daher funktioniert ein Land, das ein Mod unter seinem eigenen Namen hinzufügt, einfach. `Side=` wird nicht unterstützt: Es wurde neu formuliert, was ein `[Countries]`-Schlüssel bereits sagt, und ein Abschnitt, der es immer noch schreibt, wird mit einer Warnung ignoriert und nicht stillschweigend neu interpretiert. |
| `DisplayName=` | CSF-Schlüssel oder Klartext (256) | keine | Für einen Selektor. Die Simulation liest es nie. |
| `DisplayDesc=` | CSF-Schlüssel oder Klartext (1024) | keine | Einzeilige Beschreibung für einen Selektor. Nie von der Simulation gelesen. |
| `TriggerDeny=` | `[AITriggerTypes]` Schlüssel, durch Komma oder Leerzeichen getrennt | leer | Diese Auslöser beeinflussen die Auslosung dieses Hauses: nie gebaut, nie gezählt. |
| `TriggerWeight.<id>=` | Prozent, `0..65535` | `100` | Dieser Auslöser wiegt `native * percent / 100`. |
| `TriggerRatio=` | `0..100` | `100` | Der `+0x565C` Startwert des Hauses: wie oft ein Team-Creation-Pass überhaupt einen Auslöser auslöst. Niedrig = geduldig. `RatioAITriggerTeam=` und Trigger op 76 einer Karte überschreiben sie immer noch. |
| `TeamDelayPercent=` | `1..1000` | `100` | Skalen `[General] TeamDelays=` für dieses Haus. Unter 100 Anstürmen, über 100 Ansammlungen. Der Phasenversatz von `175 * HouseIndex` ist nicht skaliert, daher starten immer noch nicht alle Häuser in einem Frame neu. |

Werte außerhalb des Bereichs werden einmalig gewarnt und auf die Standardwerte zurückgesetzt, anstatt stillschweigend geklemmt zu werden. `TeamDelayPercent` erzeugt niemals eine Verzögerung unter einem Frame, da ein Neustart bei einem Frame bei Null dazu führen würde, dass ein Haus bei jedem Pass ein Team bilden würde.

### `TriggerWeight.<id>`` benötigt den echten Schlüssel <a id="triggerweight-needs-the-real-key"></a>

`<id>` ist der **Abschnittsschlüssel** in `[AITriggerTypes]`, die Hex-Identität am Anfang der Zeile – `0CA2F7C0-G` oder eine bloße Hex-Zeichenfolge in Daten ohne Suffix. Es ist *nicht* das `Name=` (`Allied Anti-Nuke 1`) des Auslösers und kein Einheitenname.

- Das Präfix wird als Ganzes ohne Berücksichtigung der Groß-/Kleinschreibung abgeglichen ((`TriggerWeight.`, `triggerweight.`, `TRIGGERWEIGHT.` funktionieren alle), aber auf den Punkt muss unmittelbar der Schlüssel folgen: Ein Leerzeichen wird Teil des Schlüssels und entspricht nichts.
- Ein Schlüssel, der mit keinem geladenen Trigger übereinstimmt, bewirkt nichts. Fügen Sie das `Name=` des Auslösers in einen Kommentar in derselben Zeile ein – dafür ist der Kommentar da.
- `5000` ist der Wächter des Selektors zum Löschen der Kandidatenliste. Es markiert eher den Vorrang als die Größe, daher wird kein Prozentsatz darauf angewendet.
- `0` ist eine sanfte Deaktivierung: Der Trigger bleibt in der Tabelle, gewinnt aber nie. Verwenden Sie `TriggerDeny=`, um es vollständig zu entfernen.

### Feedback-Einträge <a id="feedback-entries"></a>

`Entry<N>.*` ist eine Clip-Anfrage, gruppiert nach `N` und in aufsteigender Befehl gelesen.

| Schlüssel | Wert | Standard |
|---|---|---|
| `EntryN.Key=` | eines der folgenden sechs Ereignisse | erforderlich – ein Eintrag ohne ihn kann nicht ausgelöst werden |
| `EntryN.Video=` | eine `[Videos]`-Taste, z.B. `AWAGR1` | none (der Eintrag kann nichts abspielen) |
| `EntryN.To=` | `ALLIES`, `ENEMIES`, `NEUTRAL`, kombiniert mit Kommas oder Leerzeichen | `ALL` |
| `EntryN.Timeout=` | Sekunden bevor derselbe Eintrag erneut ausgelöst werden kann; ein negativer Wert oder das Fehlen bedeutet keine Begrenzung | keine Begrenzung |

`EntryN.Text=` ist noch nicht gelesen: Die Zeile des Clips stammt aus der Untertiteltabelle des Films (`subtitlemd.txt`, `BeginMovie <clip>` … `EndMovie`), genau wie bei einer Kampagnenübertragung.

## Die sechs Momente <a id="the-six-moments"></a>

| Veranstaltung | Wird ausgelöst, wenn | Gesprochen von |
|---|---|---|
| `StartGame` | das Spiel beginnt | ein Freund |
| `InTrouble` | Die Gebäudezahl des Hauses fällt um `TroubleBuildingsLost=` | unter die eigene Höchstwassermarke ein Freund |
| `FirstSeen` | Eine Einheit, Struktur oder ein Flugzeug des Hauses steht zuerst in einer Zelle, die der lokale Spieler sehen kann | ein Gegner |
| `DefeatedLocalPlayer` | Dieses Haus hat den lokalen Spieler besiegt | ein Gegner |
| `DefeatedByLocalPlayer` | Der lokale Spieler hat dieses Haus zerstört | wer auch immer verloren hat |
| `Lost` | Dieses Haus wurde von jemand anderem beseitigt | wer auch immer verloren hat |

Zwei der sechs stammen von einem Freund – die Eröffnungsbegrüßung und der Hilferuf – und zwei stammen von einem Gegner. Die beiden Niederlagenlinien gehören dem Verlierer, also dürfen beide Seiten sie sagen.

Diese Spaltung ist ein Tor, keine Präferenz: Ein Moment, dessen Relation nicht übereinstimmt, wird überhaupt nicht gespielt, egal, was die Daten sagen. `EntryN.To=` ist darüber hinaus ein zweiter Filter pro Zeile, sodass ein falsch abgelegter Eintrag immer nur eine Zeile kosten kann. **Nichts ist von den beiden Seiten übernommen** – ein Gegner ohne `StartGame`-Zeile für seine Beziehung bleibt stumm, weil ein Feind, der Sie mit der Stimme eines Freundes begrüßt oder Sie um Hilfe bittet, als Fehler interpretiert wird.

## Schalter <a id="switches"></a>

```ini
[CommanderFeedback]
Enabled=yes
Personalities=yes
TroubleBuildingsLost=1
TroubleQuiet=180
Assign.Computer1=Warren
```

| Schlüssel | Standard | Wirkung |
|---|---|---|
| `Enabled=` | `yes` | `no` spielt keine Clips ab. Jedes Computerhaus behält seine Persönlichkeit und damit seine `TriggerDeny=` / `TriggerWeight.` / Taktneigung. |
| `Personalities=` | `yes` | `no` verleiht keinem Haus überhaupt eine Persönlichkeit: die KI des Einzelhandels, die Gewichte unverändert, keine Clips. Das ist es, was eine Karte mit voreingestellter KI (Tower Defense, eine geskriptete Mission) will. |
| `TroubleBuildingsLost=` | `1` | Gebäude, die ein Haus aufgrund seiner eigenen Hochwassermarke verlieren muss, bevor `InTrouble` es brennt. Mindestens 1. |
| `TroubleQuiet=` | `180` | Sekundenlange Stille nach einem `InTrouble`-Clip, dessen Eintrag kein `Timeout=` nennt. |
| `Assign.<house>=` | keine | Benennt eine Persönlichkeit für einen Startslot – `Computer1`…`ComputerN`, die gleichen Namen, die das Startprotokoll druckt. Die Testnaht, bis ein Selektor vorhanden ist; Das eigene `commander`-Feld eines Slots ist diesem überlegen. |

Der Player verfügt außerdem über das Feld „Commander-Clips“ auf der Seite „Gameplay“ der Optionen (`[VERA] CommanderFeedback=`, Standardeinstellung aktiviert), das die Clips stummschaltet, ohne die Daten zu berühren. Es ist nur Präsentation: Die Persönlichkeit und ihre Strategie bleiben bestehen. Es kann sich während eines Gefechts ändern (im Menü eines Online-Spiels wird es weggelassen, da dort kein Clip abgespielt wird): Wenn es nicht angekreuzt ist, schauen die Kommandeure weiter zu und geben das, was sie sehen, unausgesprochen aus.

Möglichkeiten, für ein Haus „kein Kommandant“ zu sagen: `Assign.Computer2=none` (auch `off` oder `silent`) oder die zurückhaltende Persönlichkeit `Standard` – keine Clips, keine Neigung, die KI des Einzelhandels. `Standard` wird niemals ausgelost; es existiert, um benannt zu werden.

## Verifizieren <a id="verifying"></a>

Start, eine Zeile pro Regelladevorgang:

```
AIPersonalities: 6 loaded (6 with Country=, 0 any country), 0 with strategy entries
```

`0 with strategy entries` bedeutet, dass keine Persönlichkeit `TriggerDeny=` / `TriggerWeight.` / ein nicht standardmäßiges `TriggerRatio=` oder `TeamDelayPercent=` schreibt: Die Strategiehälfte ist vorhanden, aber neutral, und die KI-Auslosung ist nativ.

Pro Spiel, sobald das Szenario erstellt ist:

```
Commander feedback active: 6 personalities, 3 computer houses with a commander; local=Americans; speakers: Computer1 (Warren, ally), Computer2 (Oleg, enemy) …
```

`0 computer houses with a commander` mit `Personalities=yes` bedeutet, dass nichts angefordert wurde – was der Standardstatus und kein Fehler ist. Fügen Sie eine `Assign.`-Zeile hinzu.

Jeder abgespielte Clip protokolliert eine eigene Zeile:

```
Commander feedback: AWAGR1.BIK for Computer1 (Warren, ally, StartGame)
```

## Was das nicht bewirkt <a id="what-this-does-not-do"></a>

- Noch keine Auswahl-Benutzeroberfläche. `NormalizedSkirmishSlot::commander` und `PersonalityCatalog::candidates_for` sind die Nähte: Das erste nimmt einen Namen an, das zweite listet auf, was ein bestimmtes Land anbieten kann.
- `Country=` ist ein Filter für das, was eine Auslosung bieten kann, keine Einschränkung expliziter Auswahlmöglichkeiten: Ein von einer Karte, einem Test oder einem zukünftigen Selektor angeforderter Name wird mit einer Warnung zugewiesen, auch wenn das Land nicht aufgeführt ist.
- Bildschirme und Sicherungsdateien tragen die Persönlichkeit als Registrierungsindex. Durch Einfügen einer Persönlichkeit in der Mitte von `[AIPersonalities]` wird der Rest neu nummeriert.
