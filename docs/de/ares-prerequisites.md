---
layout: default
title: "Optionale allgemeine Ares-Voraussetzungen"
lang: de
---

# Optionale allgemeine Ares-Voraussetzungen <a id="optional-ares-generic-prerequisites"></a>

[English](../ares-prerequisites.md) · [简体中文](../zh-CN/ares-prerequisites.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, verwendet diese Rust-native vorausgesetzte Teilmenge in jedem Build ([Ares](ares.md)). Andere Spiele behalten die Einzelhandelsvoraussetzungen bei, einschließlich `PrerequisiteProcAlternate`, und ignorieren `[GenericPrerequisites]` und die anderen generischen Alternativlisten von Ares. Dieser Support stellt keine Mod-Regeln, Karten oder Ressourcen zur Verfügung.

```ini
[GenericPrerequisites]
custom=A,B

[General]
PrerequisiteCustomAlternate=TANK,INF

[UNIT]
Prerequisite=custom
```

Die Mitgliedsgebäude und alternativen TechnoTypes müssen bereits am Lesepunkt registriert sein; Unbekannte Namen werden ohne Typzuordnung übersprungen. Ein eigenes Mitgliedsgebäude oder ein alternativer Typ erfüllt `custom`. Normale menschliche Anforderungslisten erfordern jeden Eintrag; Die KI-Gebäudeprüfung ignoriert Alternativen. Bei alternativen Zählungen wird der Konstruktor-zu-Destruktor-Besitz verwendet, sodass Limbo-Objekte, fabrikeigene Produkte und transportierte Einheiten weiterhin zählen.

Der beibehaltene Regelkatalog beginnt mit `POWER`, `FACTORY`, `BARRACKS`, `RADAR`, `TECH` und `PROC`; Benutzerdefinierte Gruppen folgen in der Befehl der Registrierung, wobei die vollständigen Indizes bei sechs beginnen. Ares löst BuildingTypes vor Gruppen bei einer Namenskollision auf; Der Einzelhandel legt zunächst seine sechs Gruppennamen fest. Bei der Gruppensuche wird die ASCII-Groß-/Kleinschreibung nicht beachtet und Mitgliedsreferenzen werden nicht rekursiv erweitert.

In jedem Durchgang werden allgemeine Mitglieder, generische Mitglieder und dann allgemeine Stellvertreter aufgeführt. Für `custom` sind diese Schlüssel `[General] PrerequisiteCustom`, `[GenericPrerequisites] custom` und `[General] PrerequisiteCustomAlternate`. Das Suffix „Allgemein“ schreibt den Namen in Kleinbuchstaben und nur einen ASCII-Anfangsbuchstaben in Großbuchstaben. Beim Lesen von Abschnitten/Schlüsseln wird die Groß-/Kleinschreibung beibehalten; Bei der Registrierung bleibt die Schreibweise der ersten Gruppe erhalten. Listen verwenden den gemeinsamen 2048-Byte-Leser und Nur-Komma-Tokens. Fehlende/leere Lesevorgänge behalten vorherige Werte bei; Sie werden durch nicht leere Lesevorgänge ersetzt, einschließlich reiner Kommalisten und völlig unbekannter Listen. Gespeicherte Gruppennamen sind auf 31 Byte begrenzt.

Spezifische Gebäudeanforderungen akzeptieren eine positive aktive Zählung. Andernfalls kann sich ein installiertes Upgrade über seinen deklarierten `PowersUpBuilding` Host qualifizieren: Der Host benötigt eine positive aktive Anzahl und einen passenden installierten Typ in einem seiner drei Steckplätze. Der Ares-Fallback scannt alle passenden Hosts und filtert nicht die Felder „Zustand“, „Limbo“, „Online“, „Verkauf“ oder das separate Feld „Upgrade-Anzahl“. Dies gilt für direkte Anforderungen und unmittelbare Gruppenmitglieder.

Passende alternative Lebenszyklus-Rückrufe fordern den vorhandenen Tech-Baum des Hauses und die Seitenleistenübergabe für Foot Put, erreichte Nicht-Gebäude-Entdeckungsschwänze, mobile Zerstörung und Eigentümerwechsel; Eigentümerwechsel beantragt beide Häuser. Der Katalog bleibt bei normalen Übergaben und Rust-Speichern/Laden in der Regelregistrierung. Bei einem destruktiven Szenario-Reset werden die sechs Standardeinstellungen wiederhergestellt. Definitionen geben den Simulationskonfigurations-Hash ein; Die Anzahl der Häuser und die Mitgliedschaft in der Seitenleiste verbleiben bei ihren derzeitigen Eigentümern.

## Listen, Negative, Theater und gestohlene Technik <a id="lists-negatives-theaters-and-stolen-technology"></a>

TechnoTypeExt `LoadFromINIFile` (`1003DFB0`) liest nach den `Survivor.*`-Schlüsseln: `Prerequisite.Lists` (Standard-ReadInteger, standardmäßig die aktuelle Anzahl minus eins, mindestens 0, plus eins; der Vektor wächst oder schneidet ab), `Prerequisite.List0`..`Prerequisite.List<n>` durch denselben Parse `100085F0` wie `Prerequisite=`, `Prerequisite.Negative`, dann `Prerequisite.RequiredTheaters` (ein nicht leerer Wert ersetzt die Konstruktormaske für alle Theater durch die FindTheater-Bits ihrer Namen) und nach CameoPalette `Prerequisite.StolenTechs` (ein nicht leerer Wert ersetzt die Menge durch `atoi` jedes Tokens unter 32). Liste 0 ist `ObjectType::prerequisite`: Ares analysiert `Prerequisite=` mit dem Parser, den der Bestands-Read bereits verwendet, und es bleibt kein Bestandsleser der Bestandsliste übrig, sobald CanBuild, die Planerprüfung und die Kraftwerksauswahl ersetzt werden. Listen 1.. und die anderen Schlüssel befinden sich in `AresPrerequisiteRules` (`rules::ares_techno_type`), werden mit den Ares-Typdaten gespeichert und bei der Wiederherstellung mit der Registrierung abgeglichen.

`production::requirements_met` (`RequirementsMet @ 10021FF0`) Antworten, in DLL-Befehl: Nicht erstellbar für ein Szenariotheater außerhalb der Maske; Verboten, wenn das Haus einen `Prerequisite.Negative` Eintrag besitzt (HouseOwnsAny `100081E0`); Für einen rückentwickelten Typ überschrieben; Unvollständig, wenn dem HouseExt StolenTech des Hauses ein erforderliches Bit fehlt; dann die vorhandenen Override-, Lab-, TechLevel-, Stolen-Side-Tech-, House-, FactoryOwners-, Shell- und Tech-Level-Antworten. CanBuild (PrereqValidate `10021B00`) lehnt jede Antwort unter „Vollständig“ ab; Die Labor-Segenauswahl nimmt immer noch nur „Verboten“ und „Unvollständig“ an. `production::owns_prerequisites` (`PrerequisitesMet @ 10021CA0`, der menschliche Arm und der KI-Kraftwerksfilter) und der Planer `prerequisites_satisfied` (Hook `0x505360` -> `10024520` -> `PrerequisitesListed @ 10021C50`) akzeptieren jede vollständig erfüllte Liste. `SpyEffect.StolenTechIndex` liefert die Bits (`docs/ares-infiltration.md`).

Residuen: Der Ares-Konstruktor lässt den Listenvektor leer, bis ein Regelabschnitt zum ersten Mal gelesen wird (Initialize `1003DEC0` verkleinert ihn auf eins), sodass ein aufgelisteter Typ ohne Abschnitt nativ mit keiner Liste übereinstimmt; VERA hat immer die Liste 0 (leer für einen solchen Typ). Ein solcher Typ behält `TechLevel=-1` bei, sodass ein Mensch ihn nicht so oder so aufbauen kann; Nur der Planer kann abweichen. Die Parser- und Theaterprotokolle werden nicht geschrieben.

## Beweise und Grenzen <a id="evidence-and-bounds"></a>

Das [native control documentation](../tools/rules_oracle/ares_prerequisites.md) verknüpft Reproduktionsbefehle, das [57-control corpus](../tools/rules_oracle/ares_prerequisites.json) und [binary identities and execution boundaries](../tools/rules_oracle/ares_prerequisites.meta.json). Die ursprünglichen Ares 3.0-Anweisungen legen das Parser-/Ladeverhalten, eigene/geplante Prüfungen, Fallback für installierte Upgrades, Clear/Standard-Lebenszyklus und 11 alternative Aktualisierungs-Hook-Steuerelemente fest. Diese Steuerelemente stellen Registrierungen, Zähler, installierte Slots, ReadString-Ergebnisse und ausgewählte Laufzeitdienste bereit. Die gesamten Installations-, Put-, Zerstörungs-, Erkennungs- und Besitzübergänge werden von diesen Komponentenkontrollen nicht ausgeführt. Der Befehl durch den Anrufer beruht auf dem Lesen von Anweisungen. In den überprüften Voraussetzungskörpern erfolgt kein RNG-Draw-, Timer-Write- oder Detach-Aufruf. Unterstützende Konstrukteure und Zerstörung behalten ihre eigenen Lebenszykluseffekte.

Der ausgewählte Bereich ist ein neues Spiel, bei dem das Laden der Regeln/Typen vor der Mitgliedschaftsabfrage abgeschlossen ist und bei dem die alternative Mitgliedschaft während des Spiels festgelegt wird. Rest: Ares speichert ein initialisiertes Flag und eine zwischengespeicherte alternative Mitgliedschaft pro Typ; Das Wiederherstellen dieses nativen Caches oder das erneute Lesen von INIs, nachdem er gefüllt wurde, liegt außerhalb der etablierten Abdeckung. Solche Lade-/Erneutlesevorgänge können sich auf spätere Aktualisierungsanfragen auswirken und dazu führen, dass die Seitenleiste oder die Produktionsberechtigung veraltet sind. Die Persistenz des Rust-Katalogs weist keine native Cache-Save- oder Live-Reread-Parität auf.

Physisches INI-Parsing, benutzerdefinierte Schlüsselregistrierung, vollständiges CanBuild, gesamter DLL-Start und vollständige Mod-Parität werden von diesem Korpus nicht zertifiziert. Die Groß-/Kleinschreibung in Nicht-ASCII-Gebietsschemas bleibt für ungewöhnliche benutzerdefinierte IDs ein Rest und kann die Mitgliedschaftsbindung ändern. Rust-Parser/Laden, Besitz, Upgrade und Lebenszyklus-Regressionen sind separate Prüfungen; Die PR-Validierung zeichnet ihre tatsächlichen Läufe auf.

Fehlerhaft verschachtelte generische Mitglieder werden als nicht erfüllt behandelt. Die native Prüfung kann das BuildingType-Array mit ihren ungeprüften negativen Gruppencodes indizieren; Diese sichere Ablehnung reproduziert diesen speicherabhängigen Pfad nicht.
