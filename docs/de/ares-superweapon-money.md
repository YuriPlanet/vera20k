---
layout: default
title: "Superwaffengeld.Betrag"
lang: de
---

# Superwaffengeld.Betrag

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Ein Spiel, das `ares.mix` ausliefert, liest und spielt diese Tasten in jedem Build ([Ares](ares.md)); Andere Spiele behalten die ursprünglichen Superwaffen.

```ini
[SuperWeaponTypes]
0=PaidScan

[PaidScan]
Type=PsychicReveal
Action=PsychicReveal
IsPowered=no
RechargeTime=1
Money.Amount=-500
; EVA.InsufficientFunds=EVA_InsufficientFunds
```

Ein bestehender Anbieter oder Auslöserzuschuss versorgt weiterhin die House/Super-Instanz. Durch die Registrierung eines Abschnitts allein wird dieser nicht gewährt.

## Ursprung und unterstütztes Verhalten

Originalbeitrag von **baixiong443**, eingereicht unter VERAs GPLv3. Der Mitwirkende identifiziert frühere Codes von ra2-mono `TryDeductSuperweaponCost`, Command Preflight, Loader und Test als Quelle. Dieses Spender-Repository/diese Revision war für einen unabhängigen Vergleich nicht verfügbar, daher bleiben diese Herkunfts- und Verhaltensansprüche unbestätigt. Dies ist kein importierter Ares C++-Code.

Das unabhängig überprüfte [Ares cost contract](https://ares-developers.github.io/Ares-docs/new/superweapons/cost.html) definiert Null als kostenlos, negative Beträge als Gebühren und positive Beträge als Belohnungen. VERA setzt diesen Vertrag für einstufige Leistungen, einschließlich GenericWarhead, UnitDelivery und HunterSeeker, sowie für die unten beschriebenen zweistufigen Leistungen mit Ticket um. Es behält das bestehende House-Wallet als alleiniger Eigentümer von Guthaben, Ausgaben und Punktestand:

- Nullgebühren erfordern weiterhin einen nicht negativen verfügbaren Saldo für die native Ares-Seitenleiste und die Zulassung zum automatischen Start (`0x10034E2F`, `0x100382F2`). Es kann eine positive Belohnung ausgewählt werden, während der Saldo negativ ist. In der Warteschlange befindliche gewöhnliche Nullkostenstarts behalten ihre native Ereignisverarbeitung bei.
- Negative Beträge verwenden den vorhandenen Spend_Money-Eigentümer. Seitenleiste und Befehlszulassung verlangen den vollen Betrag und lehnen mit dem besitzerlokalen Hinweis `EVA.InsufficientFunds` der Superwaffe ab; auch die automatische Auslösung prüft den vollen Betrag. In diesen Pfaden werden keine Teilzahlungen akzeptiert. Ein Auslöserstart über Phobos-Aktion 506 ruft Ares `Launch` direkt auf: Nach erfolgreicher Aktivierung wird die Gebühr bedingungslos über `TransactMoney` abgerechnet, sodass ein unzureichender Saldo ohne diesen Ablehnungshinweis auf null reduziert wird. Der minimale signierte i32-Betrag ist für eine signierte Wallet mit Sicherheit unerschwinglich und führt niemals zu einem Überlauf.
- Positive Beträge verwenden Add_Credits und die vorhandene Wrapping-i32-Semantik. Prämien erhöhen weder die Ausgaben noch die Punktzahl.
- Bereitschaft, unterstützte Konfiguration, erforderliche Gebäude und Ziel-/Nutzlastzulassung gehen der Abrechnung voraus. Die KI prüft die Erschwinglichkeit vor der Zielsuche und der letzte Befehl überprüft die aktuelle Wallet nach einer Eingabeverzögerung erneut.
- Eine verfügbare, betriebsbereite Superwaffe vom Typ `Type=Battery` prüft im Ladezustand 1 vor dem Start das Guthaben. Bleibt Zustand 1 nach dem Zurücksetzen erhalten, wandelt ein Klick die bisherige Ladezeit in Wirkungsdauer um. Bei erfolgreicher Aktivierung wird `Money.Amount` genau einmal verrechnet. Das Abschalten per Klick, Skript oder automatischem Befehl kostet nichts und bringt keine weitere Belohnung (Ares lehnt einen Klick ab, den der Besitzer nicht noch einmal bezahlen könnte). Für Spieler gelten weiterhin die Einschränkungen für rein automatische Auslösung und `SW.UseAITargeting`. Mit `SW.Unstoppable=yes` lässt sich die Wirkung nicht vorzeitig abschalten. `Money.DrainAmount` wird separat in regelmäßigen Abständen verrechnet.
- GenericWarhead, UnitDelivery und HunterSeeker setzen sich nach erfolgreicher Aktivierung einmal ab und folgen Ares `SWTypeExt::Launch` (`0x10032EEF..0x10032FF6`). Für einen abgelehnten Effekt wird keine Gebühr erhoben; der normale Bereitschaftsverbrauch folgt weiterhin ClickFire. UnitDelivery akzeptiert durch Einreihen in die Warteschlange: Ein späterer Anbieterverlust, eine blockierte Landung oder ein Speichern/Neuladen können die Abrechnung nicht wiederholen.
- Originalumleitungsbefugnisse behalten den bestehenden Abwicklungspfad vor der Einführung bei; ihre Aktivierungs-Erfolgsgrenzen benötigen weiterhin separate Ports.
- Der besitzerlokale Ablehnungshinweis ist standardmäßig auf `EVA_InsufficientFunds` des festen EVA-Katalogs eingestellt, kann durch einen registrierten Hinweis ersetzt und stummgeschaltet werden. Unbekannte spätere Namen behalten den zuvor gelösten Hinweis bei. Die verarbeitete INI-Historie liefert nach der Wiederherstellung das gleiche Ergebnis.

Die Quell-Reader behalten ausgelassene/leere/nicht analysierbare Layer-Werte und explizite Nullüberschreibungen bei. Die Ganzzahlsyntax von Ares wird über den gemeinsamen INI-Werteigentümer gelesen. Ein fehlerhafter Eingabeüberlauf und die ausführbare arithmetische Äquivalenz von Ares werden nicht beansprucht.

## Verhalten und Zustand des Clients

`SuperWeaponView.can_afford` leitet sich vom gleichen Wallet-Prädikat ab, unabhängig von nativer Bereitschaft, Leistung und Ladung. Bezahlte Cameo-Verfügbarkeit wird zwischen den Neuaufbauten der Mitgliedschaft aktualisiert, ohne dass eine Befugnis gewährt, widerrufen oder neu bestellt werden muss. Lokale Eingaben prüfen die Erschwinglichkeit erneut, bevor das Ziel ausgewählt oder direkt gestartet wird. Die Stornierung per Rechtsklick bleibt weiterhin verfügbar. `Action=None` behält die gewöhnliche Ereigniskonvention ohne Ziel (0, 0) bei.

Bezahlte Tooltips verwenden den lokalisierten Geldformatierer von VERA mit einer i64-Anzeigekonvertierung für die minimale Ganzzahl. Gratis-/Belohnungs-Tooltips behalten ihr Nur-Namen-Verhalten bei. VERAs Zeilenumbruch und Verdunkelung eines noch nicht fertigen, unerschwinglichen Cameos unterscheiden sich von der Präsentation von Ares; es wird keine Äquivalenz auf Pixelebene beansprucht.

Die vorhandene Wallet, die Super-Flags und die verarbeitete Regelquelle besitzen ihre eigene Persistenz. Zweistufige Super-Instanzen behalten außerdem eine Auswahlsequenz und ein optionales Einmalticket bei; es wird kein Saldo dupliziert. Snapshot-Schema 451 lehnt ältere Positionsdatensätze ab, anstatt fehlende Felder zu erraten. Aufgelöste Geldeinstellungen ungleich Null nehmen am Konfigurations-Hashing teil; der Standardwert Null fügt keine neue Hash-Eingabe hinzu. Die Quell-INI-Identität wird weiterhin normal gehasht. Präsentationsverweigerungsereignisse sind vorübergehend und liegen außerhalb des Speicher-/Hash-Status.

## Zweistufige Befugnisse und andere Grenzen

Geldtragende zweistufige Konfigurationen erfordern eine `PreClick=yes` Quelle und ein `PostClick=yes` Ziel mit einem gültigen `PreDependent`. Dadurch bleibt die vorhandene native Zuordnung erhalten: Der Typ-/Art-Index von `PreDependent` wählt einen Eintrag in `[SuperWeaponTypes]` aus. Wenn mehrere Ziele übereinstimmen, wählt die Registrierungsreihenfolge das erste übereinstimmende Paar mit Geld für eine der Definitionen aus. Unvollständige Paare und zweistufige Charge-Drain-Konfigurationen werden weiterhin abgelehnt. Durch das Löschen der Phasenflags einer Chronosphäre/Warps wird dessen Geldeinstellung ungleich Null nicht in eine unterstützte Einzelphase umgewandelt. Sowohl Quell- als auch Zielklicks müssen sich auf der Karte befinden.

[Chronosphere flags](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Misc/SWTypes/ChronoSphere.cpp#L14) von Ares schließt Geld bei der Quellenauswahl aus und [launch owner](https://github.com/Ares-Developers/Ares/blob/4f1d929920aca31924c6cd4d3dfa849daa65252a/src/Ext/SWType/Body.cpp#L469) verwendet bei der endgültigen Aktivierung gespeicherte Quelleneinstellungen. Entsprechend:

- Ein Quellenklick prüft die aktuelle Erschwinglichkeit, zahlt sich jedoch weder aus noch belohnt er sich. Es zeichnet die Quell-/Ziel-IDs und eine monoton ansteigende Sequenz auf dem vorhandenen Super auf. Die Bereitschaft für native Quellen könnte beim nächsten Update des Hauses wieder hergestellt werden; eine erneute Auswahl ersetzt nur das Ticket, begleicht jedoch niemals den Betrag. Eine wohlgeformte explizite Quellanforderung verbraucht ihre Sequenz-ID, selbst wenn die Zulassung sie später verweigert; nur dieses Wiedergabewasserzeichen ändert sich, nicht der Geld-, Gebühren- oder Paarstatus. Bei einem späteren erneuten Versuch kann die ID einer abgelehnten Anfrage nicht wiederverwendet werden.
- Für die endgültige Aktivierung ist das aktuelle Ticket des genauen Besitzers erforderlich, die Verfügbarkeit der Quelle und das aktuelle Guthaben werden erneut überprüft und der Betrag der **Quelle** wird einmalig beglichen. Ein Zielbetrag ist keine zusätzliche Gebühr oder Belohnung: Eine Quelle mit einem Betrag von Null bleibt kostenlos, auch wenn ihr Ziel eine Einstellung ungleich Null hat.
- Ein unerschwinglicher oder ungültiger abschließender Klick behält die Auswahl und den Quell-/Paarstatus bei. Es erfolgt keine Teilzahlung; der Eigentümer-lokale Fonds-Cue verwendet Quelleinstellungen. Bei erfolgreicher Endaktivierung wird das Ticket verbraucht, die Quellanimation wird eingestellt und die Quellaufladung wird gestartet. Ein einmaliger Quellenzuschuss wird nur an dieser endgültigen Grenze verbraucht, nicht bei Quellenauswahl oder -stornierung.
- Rechtsklick, Zeigermodus ändern/Neuauswahl, eine andere akzeptierte Leistung, Zurücksetzen, Anbieterverlust, Suspendierung und Niederlage verwerfen die ausstehende Auswahl ohne Abrechnung. Ein veralteter Abbruch kann eine neuere Sequenz nicht abbrechen. Bei gewöhnlichen Anbieterprüfungen bleiben die bestehenden Ausnahmen für einmalige/nicht verlierbare Auslöser bestehen.
- Begin/Complete/Cancel sind explizit angehängte VERA-Befehlsvarianten, keine Änderungen an nativen SPECIAL_PLACE-Bytes. Sogar das Abbrechen vor der Quellausführung wird über die vorhandene gespeicherte Befehlswarteschlange angeordnet. Ein gefälschtes, veraltetes, wiederholtes, falsches Besitzer- oder Ticket-bezahltes Ziel kann es nicht aktivieren oder begleichen.
- Beim Speichern/Laden bleiben der Verlauf der ausstehenden und verbrauchten/abgebrochenen Sequenzen, die Quellzelle, einmalige Flags und Befehle in der Warteschlange erhalten. Durch das Laden derselben früheren Speicherung wird wie üblich eine frühere Zeitleiste erstellt. Es handelt sich nicht um ein Cross-Save-Anti-Cheat-Ledger. Durch die Wiederherstellung werden Tickets für die falsche Quelle/den falschen Besitzer, fehlende Ziele, Sequenz-IDs außerhalb des Verlaufs oder mehrere ausstehende Auswahlen für ein Haus abgelehnt.
- Bei gepaarten Starts mit Skripts wird synchron derselbe Finalizer verwendet. Die automatische Einzelklick-KI erfindet kein Ziel für gepaarte Kräfte.

Das Standard-Zero-Cost-Paar behält seine ursprüngliche Bereitschaft, Auswahl, Befehlsform und seinen Hash-Stream. Der hinzugefügte Nicht-Standardstatus wird nur für einen kostenpflichtigen Workflow gehasht. Dadurch wird der in [#2107](https://github.com/YuriPlanet/vera20k/issues/2107) beschriebene Mechanismus geschlossen, vorbehaltlich der unten angegebenen Beweisgrenze.

Bei anderen Charge-Drain-Typen als `Type=Battery` bleibt die Aktivierung mit `Money.Amount` ausgeschlossen. Ebenfalls ausgeschlossen bleiben der alte SW.Money-Alias/Testbereichsumgehung des gemeldeten Spenders und Länderbeschränkungen. `Money.DrainAmount`/`Money.DrainDelay`, die allgemeinen Meldungen und `SW.AlwaysGranted` sind in [common keys](ares-superweapon-common.md) beschrieben.

Beweisniveau: Öffentliche Ares-Quelle stellt die Tag-/Kontrollfluss-Referenzen her; Fokussierte Rust-Regressionen üben VERAs Produktionsleser, Wallet, Befehle, KI, Client-Adapter und Persistenz aus. Es gibt keinen Vergleich der ausführbaren Ares-Dateien, keinen Anspruch auf Voll-Engine-Parität oder Anspruch auf Live-Audiogeräteabnahme.
