---
layout: default
title: "Ares-Fallschirmspringer überschreibt"
lang: de
---

# Ares-Fallschirmspringer überschreibt <a id="ares-paradrop-overrides"></a>

[English](../ares-country-paradrop.md) · [简体中文](../zh-CN/ares-country-paradrop.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Ein Spiel, das `ares.mix` ausliefert, liest diese Schlüssel in jedem Build ([Ares](ares.md)). Ares übergibt beide Paradrop-Typen (`ParaDrop`, `AmerParaDrop`) an seinen SW_ParaDrop-Handler, der seine eigenen Flugzeuge pro Superwaffe liest und auf einen Paradrop-Block für jedes Land vor den SideExt-Werten zurückgreift, sodass ein Haus, das diese Schlüssel festlegt, seine eigene Liste, sein eigenes Flugzeug und seine eigene Kappe abwirft.

## Länderschlüssel <a id="country-keys"></a>

| Schlüssel | Auflösung |
| --- | --- |
| `ParaDrop.Types=` | `GetParadropContent @ 0x1001BC20`: Während die Liste des Landes nicht leer ist, ersetzt sie die Liste der Seite. `remove_non_paradroppables` (`0x100768C0`) behält die Identitäten von InfantryType und UnitType bei und löscht nicht registrierte Namen. |
| `ParaDrop.Num=` | Zusammen mit der Typenliste. Der Absender `0x100741A0` sendet nichts, es sei denn, die beiden Listen sind gleich lang, sodass eine Ländertypliste mit keiner oder zu wenigen Zählungen nichts sendet und niemals auf die Seite zurückfällt. |
| `ParaDrop.Aircraft=` | `GetParadropPlane @ 0x1001BCB0` (Feld `+0x154`): der Länderindex, es sei denn, es ist `-1` (nie gesetzt, oder `none`), dann ist es `+0x74` der Seite, dann `PDPLANE`. |
| `Parachute.Anim=` | `GetParachuteAnim @ 0x1001BBC0` (Feld `+0x158`): die Länderanimation, sonst der Getter der Seite bei `0x1002E0F0`, sonst das wörtliche `PARACH`. Der Fallschirmhaken erreicht ihn nur, wenn der Typ keinen eigenen Fallschirm nennt. |

Jeder Schlüssel ist `Valueable`, nicht `Nullable`. Ein fehlender oder leerer Wert behält das Feld (ReadString gibt 0 zurück), ebenso wie ein unbekannter Typname; `none`/`<none>` löscht das Flugzeug und die Kabinenhaube, und ein Listenwert ersetzt die gesamte Liste. Es gibt kein `<default>`-Formular: Wenn Sie die Typliste leer lassen, wird auf die Seite verschoben. Der Block wird vom gemeinsamen Länderleser `0x1001C5D0` gelesen, der für jede INI (Regeln, Modus und Karte) direkt nach der One-Shot-Kopie `ParentCountry=` (`HouseTypeExt::InheritSettings @ 0x1001BDC0`) ausgeführt wird, sodass die eigenen Schlüssel eines Kindes überschreiben, was es erbt. Welche Einheiten ein Paradrop sendet, ist der Simulationsstatus, daher geben die Felder sowohl die beibehaltene Ländererweiterung als auch den Status-Hash unter `ares-country-paradrop-v1` ein.

## Superwaffenschlüssel <a id="superweapon-keys"></a>

SW_ParaDrop::LoadFromINI (`0x10073F70`) liest im Abschnitt der Superwaffe Flugzeuge für die Standardeinstellung (`ParaDrop`), jede Seite (`ParaDrop.<Side>`) und jedes Land (`ParaDrop.<Country>`), jeweils über GetParadropPlane (`0x100739E0`):

| Schlüssel | Auflösung |
| --- | --- |
| `<base>.Count=` | ReadInteger; Standardmäßig die aktuelle Größe der Liste oder für eine neue Liste 1 (Standard) die Standardgröße (Seite) oder die Seitengröße des Landes (Land). Bei einer negativen Zählung bleibt kein Flugzeug erhalten. |
| `<base>[.PlaneN].Aircraft=` | Ebene N (N > 1; Ebene 1 hat kein `.PlaneN`): `Valueable<AircraftTypeClass*>`, Finden; `none` löscht es. |
| `<base>[.PlaneN].Types=` | `ValueableVector<TechnoTypeClass*>`, Suchen, dann `remove_non_paradroppables`. |
| `<base>[.PlaneN].Num=` | Nur lesen, wenn `.Types` einen Wert hat; ein fehlendes `.Num` oder eines mit einer anderen Länge leert beide Listen dieser Ebene. |

Bei jedem Durchgang werden die gespeicherten Ebenen analysiert, sodass nicht gesetzte Schlüssel frühere Werte behalten. Initialisieren (`0x10073DC0`) gibt einem `AmerParaDrop` eine Standardebene von `[General] AmerParaDropInf=`/`AmerParaDropNum=`, da Rules sie beim ersten Lesen festhält. SendParadrop (`0x10074350`) fliegt so viele Flugzeuge wie die spezifischste der Länder-, Seiten- und Standardlisten hat; plane i beginnt mit den Fallbacks des Hauses (den Länderschlüsseln oben) und nimmt, von Ebene 1 und dann Ebene i der Standard-, Seiten- und Länderlisten in dieser Befehl, die Listen aller Flugzeuge, die beides haben, und die Flugzeuge aller Flugzeuge, die eines nennen. Jedes Flugzeug (SendPDPlane `0x100741A0`) trägt die Zählzeiten jedes aufgelisteten Infanterietyps und Einheitentyps. Die Flugzeuge leben im `AresSuperWeaponLaunch` der Superwaffe, das von den Metadaten der Superwaffe gehasht wird.

## Verbraucher <a id="consumers"></a>

`[TechnoType] Parachute.Anim=` wählt die eigene Kabinenhaube einer fallenden Infanterie, eines Fahrzeugs oder Flugzeugs vor dem Land und der Seite aus. Der Konstruktor von TechnoTypeExt initialisiert den Zeiger auf Null (`1003C884`) und sein Layer-Reader (`1003E385`, `Valueable::Read1000EB20`) behält fehlende, leere und unbekannte Namen bei. `none` oder `<none>` löscht den Zeiger und stellt den Länder-/Seiten-Fallback wieder her. Der `ObjectClass_SpawnParachuted_Animation`-Hook (`5F5ADD`, Ares.dll `10047C60`) ersetzt den standardmäßigen Rules+BBC-Ladevorgang und wird mit dieser Auswahl bei `5F5AE3` fortgesetzt. Der gemeinsame Baldachin-Asset-Abschluss bindet alle drei Ebenen für Simulation und Zeichnung. Der Schlüssel auf Typebene aktiviert auch sein Lese- und Ares-Verhalten, wenn er allein in einer Regel- oder Kartenebene bereitgestellt wird.

- `sim::superweapon::paradrop::ares_launch` (SW_ParaDrop::Activate `0x10073CD0`, durch die Ares-Weiterleitung in `superweapon::fire`) löst die Flugzeuge der Superwaffe über den Länder-, Seiten- und `[General]`-Listen des amtierenden Hauses auf, und das Flugzeug des Landes vor dem SideExt-Flugzeug und `PDPLANE`.
- `sim::aircraft::drop_payload` lässt einen Nicht-Infanterie-Passagier aus der Mitte der Zelle unter dem Flugzeug fallen (AircraftClass_Paradrop_Units `0x10048BA0`, Haken `0x415CA6`).
- `sim::movement::parachute_descent::attach_parachute_anim` beantwortet den Baldachinnamen durch der Befehl Typ → Land → Seite → Regeln.

## Reste <a id="residuals"></a>

- Ein Fallschirmabwurfflugzeug, das Put ablehnt, bleibt mit seinen Passagieren in der Schwebe, als Ares es verlässt. VERA bringt es auch nie zur Sprache.
- Ein nicht registrierter Name im `[General]` listet die Boards nicht auf (der Rest des unbekannten Namens in `sim::superweapon::paradrop`); Das Flugzeug trägt seine anderen Typen.
- Die Plane- und Canopy-Country-Adapter fahren mit den bereits getesteten Seitenketten; Die Regressionstests umfassen die Listenpriorität, die Antwort „Typen ohne Anzahl“ und die Lese-/Vererbungsregeln für alle vier Länderschlüssel.
