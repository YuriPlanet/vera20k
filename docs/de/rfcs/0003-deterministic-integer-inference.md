---
layout: default
title: "RFC 0003: Deterministische Ganzzahl-Inferenz"
lang: de
---

# RFC 0003: Deterministische Ganzzahl-Inferenz

[English](../../en/rfcs/0003-deterministic-integer-inference.md)

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

| | |
| --- | --- |
| RFC-Version | 0.2.0 |
| Status | Entwurf |
| Erweitert | [RFC 0001](0001-wasm-extension-modules.md), neues Importmodul `vera:unstable/infer` |
| Erstellt | 2026-12-19 |

## Zusammenfassung

Ein Wasm-Modul, das die Simulations-API nutzt, etwa ein Bot, ein Co-Pilot oder das Regelmodul eines Spielmodus, kann über vier Importe in einem eigenen Importmodul, `vera:unstable/infer`, ein kleines quantisiertes neuronales Netz auswerten. Die Engine stellt nur die Aufrufe bereit. Das Netz und jede damit getroffene Entscheidung gehören zum Mod. Das Netz ist ein Modellpaket: eine Datendatei mit einem geschlossenen Graphen aus Ganzzahloperatoren, seinen Gewichten und den Schranken, die beweisen, dass kein Schritt überläuft. Die Engine prüft das Paket beim Laden des Matches und wertet es mit Ganzzahlarithmetik aus, deren jeder Schritt hier festgelegt ist, sodass jede Maschine dieselben Bytes berechnet, wie beim Modulcode. Das Modell ist Daten. Die Engine führt keinen Code daraus aus.

Das Crate `vera20k-int-infer` implementiert die Abschnitte 2 (die Datei) und 4 (die Arithmetik). Die Engine verwendet es noch nicht: Die Importe, die Bindung von Modellen sowie Spielstände und Replays (Abschnitte 1, 3 und 5) sind der Entwurf für spätere Änderungen.

## Motivation

Ein Bot, der seine Strategie offline lernt, muss das Netz heute in seinem eigenen Wasm-Modul ausführen. Das Operationsbudget (500.000 pro Frame, RFC 0001 Abschnitt 15.4) bezahlt dann jede Multiplikation und Addition des interpretierten oder kompilierten Modulcodes, was einen Bot auf Modelle mit einigen tausend Parametern pro Entscheidung begrenzt. Dieselbe Arithmetik in der Engine kostet einen Bruchteil davon, und eine feste Ganzzahlspezifikation hält sie über Plattformen und Browser hinweg deterministisch.

Dies ist kein natives Plugin (RFC 0001, Nicht-Ziele): Die Engine enthält die einzige Implementierung einer geschlossenen Operatormenge, so wie sie die einzige Implementierung jeder Aktion enthält, und nichts außerhalb der Sandbox wird geladen. Nichts an der Schnittstelle hängt davon ab, wie die Engine ein Ergebnis berechnet. Eine Implementierung darf es auf jede Weise berechnen, die dieselben Bytes ergibt.

## Entwurf

### 1. Importe

Die Importe bilden ein eigenes Importmodul, `vera:unstable/infer`, wie `vera:copilot@1.0` und `vera:net@1.0`: Ein Modul, das sie braucht, importiert sie neben `vera:sim@1.0`, und die Importe aller anderen Module bleiben unverändert. Die Schnittstelle ist instabil (RFC 0001 Abschnitt 12): Ein Modul muss sich ausdrücklich dafür entscheiden, und sie kann sich ohne Ankündigung ändern, bis Grenzen und Layouts feststehen. Danach wird sie zu `vera:infer@1.0`.

Jedes Modul, das `vera:sim@1.0` importiert, darf sie verwenden:

- **Bots und die Regelmodule von Mods und Karten** laufen auf jeder Maschine eines Matches, und ihre Ergebnisse gehen in die Simulation ein. Deshalb müssen die Ergebnisse überall dieselben Bytes sein, und deshalb enthält die Arithmetik keine Gleitkommazahlen.
- **Der Co-Pilot eines Spielers** läuft auf der Maschine dieses Spielers, und nur seine Befehle erreichen das Match. Er braucht keine Übereinstimmung zwischen Maschinen, erhält aber bei gleichen Aufrufen gleiche Ergebnisse, sodass ein Paket für Bot und Co-Pilot taugt.

| Funktion | Signatur | Semantik |
| --- | --- | --- |
| `infer_info` | `(model: i32, out: ptr, cap: i32, len_out: ptr) -> i32` | Schreibt das `InferInfo` des Modells (Anhang) nach `out` und seine Länge nach `len_out`. Ist der Datensatz länger als `cap`, wird nur die Länge geschrieben und `Refused` zurückgegeben. |
| `infer_run` | `(model: i32, rows: i32, in: ptr, in_len: i32, out: ptr, cap: i32) -> i32` | Wertet `rows` Anfragezeilen sofort aus und schreibt die Antwortzeilen nach `out`. |
| `infer_submit` | `(model: i32, rows: i32, in: ptr, in_len: i32, k: i32, ticket_out: ptr) -> i32` | Reiht in Frame F `rows` Anfragezeilen für Frame F+k ein, mit 1 ≤ k ≤ 60, und schreibt ein Ticket (`u32`) nach `ticket_out`. |
| `infer_take` | `(ticket: i32, out: ptr, cap: i32) -> i32` | Ergebnis einmal in F+k schreiben. Vorher gilt `Refused`, bei abgelaufenen, unbekannten oder verbrauchten Tickets `Gone`. |

- `model` ist der Index des Modells im Abschnitt `vera.models` des Moduls (Abschnitt 3), ab 0.
- Zeilen liegen dicht gepackt, zeilenweise und Little Endian. Eine Anfragezeile besteht aus den Elementen des Eingabewerts des Modells; eine Antwortzeile aus den Ausgaben des Modells nacheinander, jede in ihrem eigenen Typ (`i8`, `i16` oder `i32` für einen Logits-Kopf), wie `infer_info` sie meldet. `in_len` muss genau `rows` Anfragezeilen umfassen; `out` erhält genau `rows` Antwortzeilen. Ein Modul berechnet die benötigte Länge aus `infer_info`. Ein kleineres `cap` gibt `Refused` zurück und schreibt nichts; bei `infer_take` bleibt das Ticket gültig.
- Ein Ergebnis steht beim Einreichen fest. Es trifft auf jeder Maschine in Frame F+k ein, und seine Bytes gleichen denen, die `infer_run` für dieselben Zeilen zurückgäbe. Das Modul kann nicht abfragen, ob ein Ergebnis bereit ist.
- Nach der Modulphase von F+k verfallen ungenutzte Tickets. Ungültiges k oder ein Ziel außerhalb des i32-Bereichs ergibt `Refused`.
- Tickets zählen je Modulplatz ab 1 und werden mit ihm gespeichert (Abschnitt 5).
- Hält ein Modul an oder wird es deaktiviert, werden seine eingereihten Anfragen verworfen, wie seine Befehle (RFC 0001 Abschnitt 3).
- `vera_init` kann nur `infer_info` aufrufen, `on_rules` keinen der vier: Die übrigen geben dort `Unsupported` zurück. `on_decide` kann `infer_info` und `infer_run` aufrufen; `infer_submit` und `infer_take` sind dort ungültige Argumente, wie andere Schreibzugriffe.

**Status**

| Fall | Status | Importe |
| --- | --- | --- |
| Erfolg | `Ok` | alle |
| Unbekanntes, verworfenes oder bereits abgeholtes Ticket | `Gone` | `infer_take` |
| `model` bezeichnet ein optionales Modell, das das Match nicht bindet | `NotFound` | `infer_info`, `infer_run`, `infer_submit` |
| Aufruf, wo der Import nicht verfügbar ist (oben) | `Unsupported` | alle |
| `rows` ist 0 oder größer als `max_rows`; `in_len` umfasst nicht `rows` ganze Zeilen; die Arbeits- oder Bytegrenze des Frames würde überschritten; ein `Embedding`-Index liegt außerhalb seiner Tabelle | `Refused` | `infer_run`, `infer_submit` |
| `cap` kleiner als die Ausgabelänge | `Refused` | alle außer `infer_submit` |
| Vor F+k | `Refused` | `infer_take` |
| `model` ist nicht kleiner als die Zahl der Einträge des Abschnitts; ein Zeiger oder eine Länge außerhalb des Modulspeichers | ungültiges Argument: das Modul hält an | alle |

**Kosten.** Wie jeder Host-Aufruf (RFC 0001 Abschnitt 15.2) kostet jeder Import 50 Operationen, auch wo er `Unsupported` zurückgibt, und Kopien kosten eine Operation pro kopiertem Byte. Die Auswertung kostet `ceil(rows · work / 4096)`, wobei `work` die statische Arbeit des Modells pro Zeile ist: `K × Ausgaben` für jedes `Linear` und die gelesenen Elemente für jeden anderen Operator aus Vertrag 1, allein aus den Formen (die Arbeit der Operatoren aus Vertrag 2 nennt Abschnitt 4.2) (`InferInfo.work`). `infer_run` und `infer_submit` berechnen sie beide; `infer_take` berechnet nur seine Kopie. `infer_info` berechnet die Länge seines Datensatzes auch dann, wenn `cap` zu klein ist, um ihn aufzunehmen. Ein Aufruf, den `infer_run` oder `infer_submit` annimmt, zählt seine Anfrage- und Antwortbytes zur Bytegrenze des Frames; `infer_take` zählt keine, und ein abgelehnter Aufruf zählt nichts. Vor dem Kopieren seiner Eingabe gibt ein Aufruf, dessen Arbeit die Grenze seines Moduls pro Frame überschreiten würde, `Refused` zurück, ohne das Modul anzuhalten, wie ein Befehl über der Grenze des Frames. Ein `Embedding`-Index wird geprüft, nachdem die Eingabe kopiert und berechnet ist, bevor die Auswertung berechnet oder die Anfrage eingereiht wird. Gehen die Operationen aus, hält das Modul wie üblich an. Die Kosten sind zeitunabhängig.

| Grenze (pro Modulplatz, pro Frame) | Wert |
| --- | --- |
| Zeilen pro Aufruf (`max_rows`) | 64 |
| Statische Arbeit, alle Aufrufe | 8.000.000 |
| Statische Arbeit der `infer_run`-Aufrufe | 1.000.000 |
| Eingabe- plus Ausgabebytes | 64 KiB |
| Bytes der Anfragen, die auf Abholung warten | 128 KiB |

Auch je Fälligkeitsframe gelten höchstens 8.000.000 Arbeitseinheiten und 64 KiB für Ein- und Ausgabe zusammen. Insgesamt dürfen 16.000.000 Einheiten und höchstens zwei Tickets mit k > 1 ausstehen. Überschreitung ergibt `Refused`. Eine begrenzte CPU-Warteschlange darf vorab rechnen. Fehlt das Ergebnis bei Fälligkeit, wird es synchron aus denselben Bytes berechnet. Die Laufzeit beeinflusst weder Kosten noch Status.

Diese Kosten und Grenzen sind Anfangswerte. Solange die Schnittstelle instabil ist, können sie nach Messung angepasst werden.

### 2. Modellpakete

Ein Modellpaket ist eine Datei mit der Endung `.scim`. Das Paket eines Bots liegt im Ordner `Bots` des Spielers und ist wie eine Bot-Datei benannt. Es ist höchstens 32 MiB groß. Seine Identität ist der SHA-256 der ganzen Datei. Ein Match bettet höchstens 8 verschiedene Pakete und 64 MiB davon ein.

Ein Paket enthält (Anhang, „Model package“): die Werte des Graphen mit ihren Typen, Längen und reellen Skalen (Daten für das Modul, die die Engine nie liest), die Parameter jedes Operators (Gewichte, Biases, Multiplikatoren und Shifts der Neuskalierung, Tabellen), welche Werte die Ausgaben sind und für jeden Operator die Beweiseinträge, die der Lader nachvollziehen muss (Abschnitt 4.6). Der Lader prüft jede Regel aus Abschnitt 4 unabhängig davon, was das Paket behauptet, und weist ein Paket ab, das eine verletzt. Ein abgewiesenes Paket weist das Match ab und nennt Platz und Datei.

### 3. Modelle deklarieren und binden

Ein Modul deklariert die Modelle, die es verwendet, in einem benutzerdefinierten Abschnitt `vera.models` (Anhang). Jeder Eintrag nennt einen logischen Namen und die strukturelle Schnittstelle, für die das Modul gebaut wurde: die Versionen von Paketformat und Arithmetikvertrag, Typ und Länge der Anfragezeile, Typ und Länge jeder Ausgabe und ob das Modell optional ist. Er nennt keine Gewichte, Skalen oder Prüfsummen, daher kann ein Bot mit verschiedenen Paketen kombiniert werden, ohne seine Bytes oder seine Code-Prüfsumme zu ändern.

Bei einem Bot-Platz bindet der Start jedes deklarierte Modell an eine Datei und ihren SHA-256: `(Platz, logischer Name, Datei, sha256)`. Ein Start, ein Raum und ein Replay-Kopf tragen diese Bindungen neben der Bot-Datei des Platzes. Vor Matchbeginn liest jede Maschine jedes gebundene Paket aus ihrem Ordner `Bots` und prüft seine Prüfsumme, seine Schnittstelle gegen die Deklaration und seine Regeln (Abschnitt 2). Eine fehlende oder abweichende Datei, ein Paket mit nicht passender Schnittstelle oder ein erforderliches Modell ohne Bindung weist das Match ab und nennt Platz und Datei. Ein optionales Modell ohne Bindung antwortet auf jeder Maschine gleich mit `NotFound`. Pakete können sich während eines Matches nicht ändern.

Dieselbe Deklaration dient den anderen Modulen. Ein Mod oder eine Karte liefert die Pakete mit dem Regelmodul aus, sie gehören also zu den Inhalten, die auf jeder Maschine ohnehin übereinstimmen müssen. Die Pakete eines Co-Piloten werden mit ihm installiert und nur auf der Maschine seines Spielers gelesen. Wo diese Dateien genau liegen, ist offen (Offene Fragen).

Ein Modul, das eine `infer_*`-Funktion ohne Abschnitt `vera.models` importiert, scheitert beim Laden. Ein Modul ohne beides ist nicht betroffen.

### 4. Arithmetik

Werte sind vorzeichenbehaftete Ganzzahlen mit symmetrischer Quantisierung: Nullpunkt 0, Gewichte `i8` pro Ausgabekanal, Aktivierungen `i8` oder `i16` pro Tensor. Es gibt keine Gleitkommazahlen. Ein Modell ist ein Graph aus Werten: Wert 0 ist die Anfragezeile, jeder Operator schreibt einen neuen Wert und liest nur frühere, und die Antwortzeile sind die Werte, die das Paket als Ausgaben führt. Ein `i32`-Wert ist immer nur die Ausgabe eines Logits-Kopfes, und kein Operator liest ihn. Jeder Wert und die Antwortzeile umfassen höchstens `2^31 − 1` Bytes; der Lader berechnet Größen und Längensummen in 64-Bit-Ganzzahlen, sodass ein Paket auf 32- und 64-Bit-Maschinen gleichermaßen geladen oder abgelehnt wird.

#### 4.1 Bereiche

- **Eingabebereich.** Jeder Operator akzeptiert den vollen Bereich seines Eingabetyps, `[-128, 127]` und `[-32768, 32767]`, einschließlich des Minimums. Schranken verwenden `A_max` = 128 für `i8` und 32768 für `i16`.
- **Ausgabesättigung.** Jede Neuskalierung und jedes `ResAdd` sättigt auf den schmalen symmetrischen Bereich `[-127, 127]` oder `[-32767, 32767]`. Eingabebereich und Ausgabesättigung sind getrennte Regeln.

#### 4.2 Operatoren

| Operator | Definition | Regeln, die der Lader prüft |
| --- | --- | --- |
| `Linear` | `acc_o = Σ_k x_k · w_{o,k} + b_o`, exakt, mit einmal addiertem `i32`-Bias; dann Neuskalierung (4.3) auf `i8` oder `i16` pro Ausgabekanal, oder Ausgabe von `acc_o` als `i32` (Logits-Kopf). `x` ist `i8` (W8A8) oder `i16` (W8A16) | `1 ≤ K ≤ 262.144`. Unsegmentiert: jede Zeile `Σ_k |w_{o,k}| · A_max + |b_o| ≤ 2^31 − 1`. Sonst segmentiert (4.5). Ein `i32`-Kopf ist unsegmentiert und hat genau eine Gewichtsskala |
| `Embedding` | Zeile `x[c]` einer Tabelle aus `i8`- oder `i16`-Zeilen, `c` eine Spalte der Anfragezeile | Der Index muss in der Tabelle liegen, sonst wird die Anfrage abgelehnt (Abschnitt 1) |
| `MaskedSum` | `x` enthält `N` Zeilen zu `F` Elementen; `s_j = Σ_{r: mask_r ≠ 0} x_{r,j}`, wobei die Maske `N` aufeinanderfolgende Elemente eines früheren Werts ist; dann eine Neuskalierung (4.3) pro Operator auf `i8` oder `i16` | `1 ≤ N ≤ 4.096`; `|s| ≤ N · A_max ≤ 2^27` |
| `Concat` | Die Elemente seiner Teile (1 bis 1.024 Werte) der Reihe nach | Gleicher Typ |
| `ResAdd` | `sat(a + b)` in `i32` | Gleicher Typ, gleiche Länge und Skala; `|a + b| ≤ 65.536` |
| `ReLU` | `max(0, x)` | |
| `LUT_i8` | `table[x + 128]`, 256 `i8`-Einträge (für GELU, SiLU, tanh) | `i8`-Eingabe |
| `Softmax_int` | `m = max(x)`; `d_i = m − x_i`; `e_i = LUT[min(d_i >> ds, 255)]`; `y_i = (e_i · 32767) / Σe` (vorzeichenlose Division). Ausgabe `i16`, Skala 1/32767 | `1 ≤ D ≤ 4.096`; `LUT` sind 256 `u16` mit `LUT[0] ≥ 1`; `ds = 0` für `i8`-Eingabe, `0 ≤ ds ≤ 8` für `i16`; `Σe ≤ 268.431.360` |
| `LayerNorm_int` | `i8`-Eingabe. `μ = div(Σx, D)`; `var = div(Σ(x − μ)², D)`; `σ = isqrt(var + 1)`; `c_i = x_i − μ`; `q_i = div(c_i · γ_i, σ)`; `z_i = q_i + β_i`; `y_i = rescale(z_i)` mit einem `(M, n)` pro Operator, auf `i8` oder `i16` | `1 ≤ D ≤ 4.096`; `γ` ist `i16` pro Element, voller Bereich; `β` ist `i32` pro Element mit `|β| ≤ 2^30`, also `|z| ≤ 1.082.097.664`; `Σ(x − μ)² ≤ 266.342.400`; `σ ∈ [1, 255]` |

`div` ist die abschneidende Division (4.4). `isqrt(v) = floor(sqrt(v))`.

Format 1 verwendet genau dann Vertrag 2, wenn einer dieser Operatoren vorkommt. Sonst gilt Vertrag 1. Deklaration und `InferInfo` nennen den Vertrag des Pakets.

- `BatchMatMul` multipliziert zeilenweise gespeicherte [B,R,K] und [B,K,C] ohne Übertragung zwischen Gruppen. Alle Maße sind positiv, die Längen müssen exakt passen. Links steht i8 oder i16, rechts i8. Jede Teilsumme passt in i32, da der Lader K ≤ 262144 und K·A_max(links)·128 ≤ 2147483647 verlangt. Eine gemeinsame Neuskalierung (4.3) liefert i8 oder i16. Aufwand B·R·C·K.
- `Gather` kopiert je statischem nullbasiertem Index ein Element desselben Typs. Indizes dürfen sich wiederholen und müssen gültig sein. Aufwand gleich der Ausgabelänge.
- `GroupLinear` und `GroupLayerNorm` wenden den Grundoperator mit gemeinsamen Parametern auf G gleich große zusammenhängende Gruppen an. G > 0 teilt beide Längen. Der Nachweis gilt je Gruppe, der Aufwand zählt G-fach.
- `MaskedSoftmax` wendet `Softmax_int` je solcher Gruppe an. Die Maske gilt für eine Gruppe (geteilt) oder die gesamte Eingabe. Null bedeutet minus unendlich und entfällt bei Maximum und Nenner. Maskierte Ausgaben sind null, auch bei vollständig maskierten Gruppen. Nachweis je Gruppe, Aufwand gleich der gesamten Anzahl der Eingabewerte ohne Maske.

#### 4.3 Neuskalierung

```
input:  acc (i32, or a segmented sum), M ∈ [1, 65535], n ∈ [1, 62], output i8 or i16
rule:   (M, n) is normalized: M ≥ 32768 unless n = 62
if acc == 0: y = 0
else:
    a   = |acc|                                   (unsigned; i32::MIN is safe)
    mag = (a · M + 2^(n−1) − [acc < 0]) >> n      (unsigned shift)
    mag = min(mag, 127 or 32767)                  (before narrowing)
    y   = acc < 0 ? −mag : mag
```

Das Ergebnis ist gleich dem gesättigten `floor((acc · M + 2^(n−1)) / 2^n)`: Gleichstände runden in Richtung +∞. Die Normalisierung gibt jeder Skala eine einzige Darstellung (`M = 32768, n = 15` ist die Identität). Zwischenwerte bleiben unter `2^62`.

#### 4.4 Division

`div(a, b) = sign(a) · (|a| / b)` für `b ≥ 1`: Abschneiden in Richtung null durch vorzeichenlose Division. Die Schranken garantieren `b ≥ 1`.

#### 4.5 Segmentierte Skalarprodukte

Ein `Linear`-Operator kann eine Segmentlänge deklarieren: höchstens 65.536 Terme für `i8`-Eingabe und 256 für `i16`, sodass die Teilsumme jedes Segments innerhalb von `2^30` bleibt. Jedes Segment summiert in `i32`; Segmente werden exakt in einer breiteren Ganzzahl ohne Rundung addiert; der Bias wird einmal addiert; die Summe wird neu skaliert (4.3). Da jede Teilsumme einer Zeile durch `Σ|w| · A_max` beschränkt ist, hängt das Ergebnis nicht von der Summationsreihenfolge ab.

#### 4.6 Schranken

Der Lader beweist die Schranken jedes Operators aus den eigenen Zahlen des Pakets mit `A_max` des vollen Eingabebereichs (4.1). Das Paket zeichnet denselben Beweis pro Operator als Liste von Einträgen `(key, value, limit)` auf: den größten Wert, den die Parameter des Operators ein Zwischenergebnis erreichen lassen, und das Höchste, was die Regel erlaubt. Das sind Skalarproduktlänge und Zeilenschranke eines unsegmentierten `Linear`; Segmentlänge, Segmentanzahl, größte Segmentschranke und die breite Summe eines segmentierten; das größte Produkt der Neuskalierung; `N · A_max` von `MaskedSum`; `2 · A_max` von `ResAdd`; Differenzen, Summe und Zähler von `Softmax_int`; sowie die Summen, die Quadratwurzel und `255 · |γ| + |β|` von `LayerNorm_int` (Anhang, „Model package“). Der Lader weist ein Paket ab, wenn der Wert eines Eintrags dessen Grenze überschreitet oder die aufgezeichneten Einträge sich Eintrag für Eintrag und in der Reihenfolge von denen unterscheiden, die er beweist.

#### 4.7 Anforderungen an Implementierungen

- Jede Implementierung liefert für jedes Paket und jede Eingabe dieselben Bytes wie die skalare Referenz. Ergebnisse dürfen nicht von der Stapelgröße, der Reihenfolge der Zeilen oder der Reihenfolge abhängen, in der die Terme einer Zeile summiert werden.
- Kein Schritt darf früher sättigen als seine Definition, außerhalb der Grenzen lesen oder von vorzeichenbehaftetem Überlauf, einem Shift um die Operandenbreite oder mehr, vorzeichenbehafteter Division oder Rest oder Gleitkommazahlen abhängen.

### 5. Spielstände, Zustandshash und Replays

- Ein Spielstand bettet jedes gebundene Paket einmal, nach Prüfsumme, neben den Modulbytes ein, sodass das Laden keinen Ordner `Bots` braucht (RFC 0001 Abschnitt 6j).
- Jeder Modulplatz speichert die Prüfsumme des Pakets, das an jedes von ihm deklarierte Modell gebunden ist, sein nächstes Ticket und seine wartenden Anfragen (Ticket, Modell, Zeilen, Einreichungsframe, k und Eingabebytes), nicht deren Ergebnisse: Diese werden nach dem Laden neu berechnet. Beim Laden wird jede Anfrage erneut gegen die Grenzen beider Frames und der Warteschlange geprüft.
- Der Zustandshash und die Mehrspieler-Synchronprüfung decken die Bindungen, das nächste Ticket und die wartenden Anfragen jedes Platzes samt Einreichungsframe und k ab. Ein Platz, der kein Modell bindet und nie eine Anfrage eingereiht hat, fügt nichts hinzu, daher hashen Spiele ohne Modelle wie bisher.
- Ein Replay zeichnet die Bindungen mit den Bot-Plätzen auf und prüft die Dateien wie ein Start. Replays und Spielstände ohne Modelle laufen und laden wie bisher.

## Alternativen

- **Modell in einem benutzerdefinierten Abschnitt des Bots.** Bot-Module sind auf 8 MiB begrenzt, und ein anderes Modell würde die Code-Prüfsumme des Bots ändern.
- **Ein `open`-Aufruf.** Statische Deklaration und Bindung beim Start lassen jede Maschine jedes Paket vor dem Match prüfen und es mit einer Meldung abweisen, statt ein Modul mitten im Match anzuhalten.
- **Neue Funktionen in `vera:sim`.** Die Importe in ein `vera:sim@1.1` aufzunehmen, würde eine noch bewegliche Schnittstelle an eine binden, deren veröffentlichte Versionen dauerhaft verfügbar bleiben.
- **Inferenz im Modul selbst.** Das braucht keine Schnittstelle, aber das Operationsbudget begrenzt es auf kleine Modelle (Motivation).
- **Gleitkommazahlen oder eine GPU in einer Client-Schnittstelle.** Das würde zu einem Co-Piloten passen, dessen Ergebnisse auf einer Maschine bleiben. Einem Bot-Platz oder Spielmodus, dessen Ergebnisse in die Simulation eingehen, kann es nicht dienen.

## Offene Fragen

- Die Byte-Layouts von `InferInfo` und des Modellpakets sind Entwürfe.
- Die Kosten und Grenzen aus Abschnitt 1 sind bis zur Messung Anfangswerte.
- Wo ein Mod, eine Karte und ein Co-Pilot ihre Pakete ablegen und wie ein Co-Pilot-Platz, der als Bot läuft, seine eigenen benennt.
- Welcher Aufruf die Antwortbytes einer eingereihten Anfrage zur Bytegrenze des Frames zählt: `infer_submit` (derzeit), sodass ein Frame nicht mehr einreihen kann, als er auswerten könnte, oder `infer_take`. Ob `infer_info` bei zu kleinem `cap` die Länge seines Datensatzes berechnen soll (derzeit) oder nur die Länge, die es schreibt.

## Anhang: Layouts

Die Byte-Layouts von `InferInfo`, dem Modellpaket und dem Abschnitt `vera.models` stehen im [Anhang des englischen Originals](../../en/rfcs/0003-deterministic-integer-inference.md#appendix-layouts).
