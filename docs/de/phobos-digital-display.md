---
layout: default
title: "Optionales Phobos DigitalDisplay"
lang: de
---

# Optionales Phobos DigitalDisplay <a id="optional-phobos-digitaldisplay"></a>

[English](../phobos-digital-display.md) · [简体中文](../zh-CN/phobos-digital-display.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um `[DigitalDisplayTypes]` zu registrieren und numerische Einheiteninformationen in der Nähe der Gesundheitsleiste anzuzeigen. Das Feature folgt Phobos `DigitalDisplayTypeClass` (`src/New/Type/DigitalDisplayTypeClass.{h,cpp}`) und `TechnoExt::ProcessDigitalDisplays`/`GetValuesForDisplay` (`src/Ext/Techno/Body.Visuals.cpp`), die innerhalb von `TechnoClass::DrawHealthBar` an den Hooks `0x6F65D1` (Gebäude) und `0x6F683C` (Mobile) laufen. Die Wertezuordnung befindet sich in `sim::digital_display`; Positionierung, Sichtbarkeit und Zeichnen live in `app::presentation::digital_display`.

Standard-Builds behalten die Standardzustandsleiste bei und registrieren den Abschnitt nicht. Für einen `phobos` Build muss der Client noch eingeschaltet sein:

```ini
; RA2MD.INI [Phobos], imported once into VERA.INI by the profile loader
[Phobos]
DigitalDisplay.Enable=yes
```

Der Schalter wird beim Start aus dem Spielerprofil gelesen (`VERA.INI`, beim ersten Start von `RA2MD.INI` gesetzt) ​​und ist standardmäßig auf `no` eingestellt. Eine Änderung erfordert einen Neustart, da Phobos einmal pro Start `RA2MD.INI` liest.

```ini
[DigitalDisplayTypes]
0=SOMEDIGITALDISPLAYTYPE

[AudioVisual]
Buildings.DefaultDigitalDisplayTypes=          ; List of DigitalDisplayTypes
Infantry.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Vehicles.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
Aircraft.DefaultDigitalDisplayTypes=           ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise=true      ; boolean

[SOMEDIGITALDISPLAYTYPE]
InfoType=Health                 ; Health|Shield|Ammo|MindControl|Spawns|Passengers|
                                ; Tiberium|Experience|Occupants|GattlingStage|ROF|
                                ; Reload|SpawnTimer|GattlingTimer|ProduceCash|
                                ; PassengerKill|AutoDeath|SuperWeapon|IronCurtain|
                                ; TemporalLife|FactoryProcess
InfoIndex=0                     ; integer
Offset=0,0                      ; x,y
Offset.ShieldDelta=             ; x,y
Align=right                     ; left|center/centre|right
Anchor.Horizontal=right         ; left|center/centre|right
Anchor.Vertical=top             ; top|center/centre|bottom
Anchor.Building=top             ; top|lefttop|leftbottom|bottom|rightbottom|righttop
Percentage=false                ; boolean
HideMaxValue=                   ; boolean; unset means yes for Infantry
VisibleToHouses=all             ; none|owner/self|allies/ally|team|enemies/enemy|
                                ; neutral|all
VisibleToHouses.Observer=true   ; boolean
VisibleInSpecialState=true      ; boolean
ValueScaleDivisor=              ; integer; unset means 1, or 15 with ValueAsTimer
ValueAsTimer=false              ; boolean
ShowType=cursorhover,selected   ; cursorhover|selected|idle|all
Text.Color=0,255,0              ; r,g,b
Text.Color.ConditionYellow=255,255,0
Text.Color.ConditionRed=255,0,0
Text.Background=false           ; boolean
Shape=                          ; .shp filename; unset draws game-font text
Palette=palette.pal             ; .pal filename for Shape
Shape.Spacing=                  ; x,y; unset means 4,-2 for buildings, 4,0 otherwise
Shape.PercentageFrame=false     ; boolean

[SOMETECHNO]
DigitalDisplay.Disable=false    ; boolean
DigitalDisplayTypes=            ; List of DigitalDisplayTypes
DigitalDisplay.Health.FakeAtDisguise= ; boolean; unset inherits [AudioVisual] (true)
```

## Wertquelle <a id="value-source"></a>

`sim::digital_display::values_for_display` ist der einzige Eigentümer der Zuordnung von einem Infotyp zu `(value, maximum)`; es liest nur den beibehaltenen Zustand. Die Präsentation überspringt eine Anzeige, wenn der Wert negativ oder das Maximum nicht positiv ist, passend zu Phobos.

- Health liest den Zustand der Entität und das `Strength` des Typs. `DigitalDisplay.Health.FakeAtDisguise` ersetzt das Maximum durch `Strength` des verschleierten Typs und skaliert den aktuellen Wert, wenn der Betrachter nicht mit dem Eigentümer verbündet ist.
- Shield liest die Phobos-Schildpunkte und gibt `Strength` ein; Ein kaputter, nicht wiederauflebender Schild zieht nichts.
- Munition, Passagiere, Tiberium, Insassen und Erfahrung lesen die vorhandenen Munitions-, Fracht-, Lager-, Garnisons- und Veteranenbesitzer (`VeteranRatio * Cost`, mit dem Doppelten als Maximum).
- MindControl liest die Zählung des Capture-Managers und `MaxControlNodes`.
- Spawns liest lebendige/angedockte/startende Zählungen. Der Start ist aktiv, jedoch nicht angedockt, die Kategorie Phobos `CountLaunchingSpawns`. SpawnTimer scannt die `Regenerating` Slots und behält die kleinste verbleibende Zeit ungleich Null bei.
- GattlingStage/GattlingTimer liest den gemeinsamen Gattling-Status und die `WeaponStages` Schwellenwerte des Typs (Elite-Stufentabelle, wenn Elite).
- ROF und Reload lesen die Wiederbewaffnungs- und Munitions-Nachlade-Timer. Das Neuladen fällt auf `Reload=`/`EmptyReload=` zurück, wenn der Timer keine Dauer hat.
- ProduceCash, SuperWeapon, IronCurtain und FactoryProcess können nur gebaut werden. SuperWeapon wählt `SuperWeapon`, `SuperWeapon2` oder die Ares-`SuperWeapons=`-Liste von `InfoIndex` aus und liest dann den Lade-Timer des Besitzers.
- TemporalLife liest `WarpRemaining` aus dem zeitlichen Glied des Kettenkopfes und verwendet `Strength * 10` als Maximum.
- `PassengerKill` und `AutoDeath` haben keinen Phobos-Besitzer in VERA und ziehen nie.

## Position und Zeichnung <a id="position-and-drawing"></a>

- Mobile Positionen verwenden `GetFootSelectBracketPosition`: ein 8-Pip-Infanterie- oder 17-Pip-Mobilrechteck, dann `Anchor.Horizontal`/`Anchor.Vertical`. Gebäude verwenden `GetBuildingSelectBracketPosition`: die projizierte Dimension2-Kante und den Sechseckscheitelpunkt von `Anchor.Building`.
- `PixelSelectionBracketDelta` und `BracketDelta` des Schildtyps gelten für beide Zweige. `Offset`, dann `Offset.ShieldDelta` (oder die Standardeinstellung des Schild-Infotyps `0,-10`), dann folgen die Gebäudeanpassungen `Top`/`LeftTop`.
- Der Text verwendet GAME.FNT, `FullShadow`, einen optionalen schwarzen Hintergrund und das grün/gelb/rote `Text.Color`-Triplett, ausgewählt durch das Gesundheitsverhältnis. Der obere Anker subtrahiert die native Texthöhe von 12 Pixel plus 4 Pixel, wenn ein Schild vorhanden ist.
- `Shape=` Ziffern verwenden rohe (nicht zentrierte) SHP-Zeichnungen. Ziffern sind die Frames 0-9 (grün), 10-19 (gelb) und 20-29 (rot); Trennzeichen beginnen am 30/32/34. Bei der rechten Ausrichtung werden der Befehl und der Abstand der Zeichen umgekehrt, wie es bei Phobos der Fall ist. `Shape.PercentageFrame=yes` zeichnet stattdessen einen aus dem Verhältnis zugeordneten Frame. Eine fehlende Form- oder Palettendatei protokolliert eine Warnung und greift auf Text zurück.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/digital_display.rs` – der `[DigitalDisplayTypes]` Katalog, Enum-Schreibweisen, Standardwerte und `[AudioVisual]` Globals.
- `rules/object_type.rs` – `DigitalDisplayTypes=`, `DigitalDisplay.Disable=` und `DigitalDisplay.Health.FakeAtDisguise=`.
- `rules/native_processing.rs` / `rules/ruleset.rs` – geordnetes Lesen pro Durchgang, unveränderliche Projektion, Konfigurations-Hash und Listenauflösung.
- `sim/digital_display.rs` – die schreibgeschützte Wertprojektion.
- `app/presentation/digital_display.rs` – CanShow, Anker, Formatierung und Text-/SHP-Ausgabe.
- `app/presentation/render/*` – Status-Run-Transport und die Schriftart-/benutzerdefinierten SHP-Materialien; `render/selection_overlay.rs` lädt die benutzerdefinierten SHPs einmal pro Spiel.
- `app/persistence/phobos_settings.rs` – der `[Phobos]` Client wechselt.
- `app/presentation/ui_overlays.rs` – die Gebäude-Gesundheitsleistengeometrie und die Fußauswahlhalterung, gemeinsam mit den Gesundheits- und Schildleisten.

Es wird kein Simulationsstatus hinzugefügt: Die Funktion besteht aus Regeln plus Zeichnung, sodass beim Speichern das vorhandene Layout vom neuen Katalog in der Prozessregelregistrierung getrennt bleibt. Der Katalog und jede Bindung pro Typ werden unter `phobos-digital-display-v1` gehasht.

## Reste <a id="residuals"></a>

- `HealthBar.Permanent=` ist nicht portiert. Sein `0x6F5E37` Hook führt die Verkleidungsprüfungen durch, fügt einen Shroud-Test hinzu und `HealthBar.Permanent.PipScale`; Bis das landet, werden nur schwebende oder ausgewählte Technos-Shows angezeigt und `ShowType=idle` zeichnet nie.
- `Shape=` erhält `.shp`, wenn der Name fehlt, wie es beim SHP-Reader von Phobos der Fall ist, aber ein späterer Durchgang, bei dem eine Datei benannt wird, die nicht geladen werden kann, ersetzt das frühere Bild, anstatt es beizubehalten.
- `PassengerKill` und `AutoDeath` haben keine Eigentümer in VERA; Diese Einträge werden nie gezeichnet, selbst wenn sie verfasst wurden.
- Nur Ares-`SuperWeapons=`-Namen sind nur in einem Spiel verfügbar, das nach der Ares-Art ([Ares](ares.md)) gelesen wird. `InfoIndex` 3+ zieht in keinem anderen Spiel ein Unentschieden.
- `FactoryProcess` zeigt die gebäudeeigene Fabrik. Der Phobos-Index 0 für ein nicht-primäres menschliches Gebäude liest die primäre Fabrik des Hauses und Index 2 wählt die separate primäre Verteidigung aus; VERA hat eine Primärseite pro Fabrikkategorie, daher zeichnen diese beiden Arme nichts anstelle des Fortschritts eines anderen Gebäudes.
- Bei den Tiberiumbeträgen handelt es sich um ganze Lagerballen von VERAs `Storage` Besitzer, nicht um native Float-Credit-Slots.
- Jede Textanzeige zeichnet ihren eigenen Hintergrund und dann ihre Glyphen in Listenreihenfolge. Alle SHP-Anzeigen eines übergeordneten Elements werden nach den Textanzeigen dieses übergeordneten Elements übermittelt, unabhängig von ihrer Befehl in `DigitalDisplayTypes=`. Nur überlappende Text/SHP-Paare konnten bemerkt werden.
- Der `VisibleToHouses`-Standard des Konstruktors ist `All`. Die mitgelieferte Phobos-Dokumentation zeigt in ihrem Beispiel `owner`, aber der Quellkonstruktor ist hier maßgeblich.
- Benutzerdefinierte `Shape=`-Rahmenursprünge werden wie gespeichert (nicht zentriert) angewendet und entsprechen `BlitterFlags::None`; Eine für zentrierte Zeichnungen erstellte Form kann anders aussehen.
- `ValueAsTimer` Formtrenner verwenden den Zeichenrahmen `%`: Phobos `ShapeTextPrinter::SignSequence` hat kein `:` und die Basis des zusätzlichen Rahmens wird nach Gesundheitsfarbe und nicht nach Symbol ausgewählt. Eine Form, die ein separates `:`-Band aus dem UI-Dokument reserviert, wird es nicht zeichnen. Für diese Eigenart ist die Quelle des Dokuments maßgeblich.
