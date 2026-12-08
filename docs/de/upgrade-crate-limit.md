---
layout: default
title: "Upgrade-Kisten-Limit"
lang: de
---

# Upgrade-Kisten-Limit

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Das Originalspiel gibt jeder Einheit je eine Panzer-, Feuerkraft- und Tempo-Kiste.
Mit dem Upgrade-Kisten-Limit kann eine Einheit dieselbe Kiste erneut nehmen, bis zum
Limit (die Schieberpositionen sind 2, 4, 8 ... 1024 Mal). Jede Kiste addiert den Bonus
der ersten: Mit den Retail-Regeln macht eine zweite Panzer-Kiste eine Einheit 2x
statt 1,5x zäh, eine zweite Feuerkraft-Kiste 3x statt 2x stark und eine zweite
Tempo-Kiste 1,4x so schnell. Tempo endet bei dreimal der Geschwindigkeit einer
Einheit: Eine Einheit, die schon so schnell ist, nimmt keine weitere Tempo-Kiste,
die dann Geld zahlt, wie bei einer Einheit, die im Originalspiel ihre eine
Tempo-Kiste genommen hat.

Es ist standardmäßig aus, was die Regel des Originalspiels spielt. Im
Skirmish-Bildschirm **Game Options** öffnen und den Schieber **Upgrade Crate Limit**
setzen; `[Skirmish] UpgradeCrateLimit=` in VERA.INI und jede gespeicherte Aufstellung
behalten es. Ein Netzwerk-Match eines Launchers (`tools/spawn`) kann
`[Settings] UpgradeCrateLimit=` in seiner Spawn-Datei setzen. Die Game-Options-Box
von LAN- und Online-Räumen bietet den Schieber noch nicht; LAN-Räume tragen den Wert
weiterhin in ihren Optionen. Kampagnenmissionen spielen ohne ihn. Ein Spielstand
behält die Einstellung, mit der sein Match begann.

## So funktioniert es

gamemd überspringt eine Einheit, deren Multiplikator nicht mehr 1.0 ist, sowohl beim
Auswählen der Kistenart (`0x00481C69`, `0x00481CDE`, `0x00481D0B`) als auch in jedem
Kisten-Zweig. Mit der Option zählt VERA, wie viele jeder Art eine Einheit genommen
hat (`CrateMultipliers::levels`), und lässt sie eine weitere nehmen, solange sie
unter dem Limit liegt. Eine Einheit mit `n` Kisten der Magnitude `m` hat
`1 + n * (m - 1)`; eine Magnitude unter eins multipliziert stattdessen `n` Mal.

`ScenarioSession::upgrade_crate_limit` liest `GameOptions::upgrade_crate_limit` nur
dort, wo die Szene die Optionen ihres Raums spielt, begrenzt auf 2–1024, und 0 oder 1
spielen die Original-Zweige unverändert. Der Desync-Hash nimmt die Option und die
Zähler einer Einheit erst auf, sobald sie gesetzt sind.
