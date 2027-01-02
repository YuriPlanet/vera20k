# Tiberiumfresser (`TiberiumEater.*`)

Phobos erlaubt einem Foot-Typ, während seiner Mission Tiberium aus umliegenden
Zellen zu fressen, dem Besitzer den Wert gutzuschreiben, eine schwebende
Geldanzeige anzuzeigen und Animationen zu erzeugen. Das Verhalten ist
`FootExt::UpdateTiberiumEater` (`Ext/Foot/Body.cpp:16-124`), aufgerufen am Ende
von `FootClass_AI` (`Ext/Techno/Hooks.cpp:42-47`, Hook `0x4DA54E`). Die native
Reihenfolge dort ist `UpdateWarpInDelay` (in VERA20K der Zeitprolog),
`UpdateTiberiumEater`, `AmmoAutoConvertActions`, dann
`HealthAutoConvertActions`.

## Schlüssel

| Schlüssel | Typ | Standard |
|---|---|---|
| `TiberiumEater.TransDelay=` | `Nullable<int>`-Selektor | ungesetzt (Objekt fehlt) |
| `TiberiumEater.CashMultiplier=` | `Valueable<float>` | `1.0` |
| `TiberiumEater.AmountPerCell=` | `Valueable<int>` | `0` |
| `TiberiumEater.Cell0=`, `Cell1`, ... | `Nullable<Vector2D<int>>`-Liste | eine `(0,0)`-Zelle |
| `TiberiumEater.Display=` | `Valueable<bool>` | `yes` |
| `TiberiumEater.Display.Houses=` | `Valueable<AffectedHouse>` | `all` |
| `TiberiumEater.Display.Offset=` | `Valueable<Point2D>` | `0,0` |
| `TiberiumEater.Anims=` | `ValueableVector<AnimTypeClass*>` | leer |
| `TiberiumEater.Anims.Tiberium0=` ... `Tiberium3=` | `NullableVector<AnimTypeClass*>` | ungesetzt |
| `TiberiumEater.AnimMove=` | `Valueable<bool>` | `yes` |
| `TiberiumEater.UnderEMP=` | `Valueable<bool>` | `no` |

`TechnoTypeExt::LoadFromINI` (`Ext/TechnoType/Body.cpp:1378-1392`) liest zuerst
das nullable `TransDelay` außerhalb des optionalen Objekts: Fehlen, Leerwert,
`<default>` und `none` lassen die Anwesenheit unverändert; ein expliziter Wert
`>= 0` legt ein Standardobjekt an, wenn keines existiert; ein expliziter Wert
`< 0` zerstört es. Bleibt das Objekt erhalten oder wird es angelegt, liest
`TiberiumEaterTypeClass::LoadFromINI`
(`src/New/Type/Affiliated/TiberiumEaterTypeClass.cpp:3-47`) alle übrigen
Schlüssel mit `Valueable`-Semantik: Fehlen oder ungültiges Lesen behält den
aktuellen Wert (ein neues Objekt beginnt mit den obigen Standards).

- `Cells` liest `Cell0`, `Cell1`, ... bis zum ersten ungesetzten Index hinter
  der aktuellen Vektorlänge. Ein gesetzter Eintrag wird in Leptons als
  `x * 256, y * 256` gespeichert; `<default>`, Leerwert, `none` und `<none>`
  lesen ungesetzt und überspringen einen vorhandenen Eintrag unverändert, ein
  ungesetzter Eintrag hinter dem Ende beendet den Scan. Der Konstruktor beginnt mit einem `(0,0)`-Eintrag.
- `Anims` ersetzt die Liste, wenn der Schlüssel vorhanden ist. Jedes
  `Anims.TiberiumN` ist ein nullable Vektor: Fehlen behält ihn, `<default>`
  setzt ihn zurück (die Laufzeit fällt auf `Anims` zurück), jeder andere Text
  speichert eine neue Liste, auch eine leere. Unbekannte Animationsnamen werden
  beim Auflösen der Liste verworfen.

VERA20K liest diese Schlüssel in
`rules::phobos_tiberium_eater::PhobosTiberiumEaterState::apply_pass` und stellt
das optionale Objekt über `ObjectType::phobos_tiberium_eater` bereit.

## Verhalten

- **Gate und Timer.** Der Hook benötigt `rules.phobos()` und das optionale
  Objekt des Typs. Bei `TransDelay != 0` kehrt ein laufender Countdown früh
  zurück; bei `TransDelay = 0` wird der Timer nie verwendet. In Limbo,
  deaktiviert oder unter EMP frisst das Objekt nicht; läuft ein Countdown und
  gilt `UnderEMP=no`, wird er um ein Frame verzögert (`StartTime++`).
  `UnderEMP=yes` ignoriert die Deaktiviert-/EMP-Sperre, aber nicht Limbo.
- **Zellscan.** Für jeden `Cell%d`-Offset fragt der Foot
  `TechnoExt::GetFLHAbsoluteCoords` (in VERA `laser_trail_coordinate`), bildet
  die Zelle und überspringt fehlende Zellen oder Zellen mit enthaltenem
  Tiberiumwert 0. `tiberiumAmount` ist der abgeschnittene Quotient
  `contained / Value`; `amount` ist `min(AmountPerCell, tiberiumAmount)` bei
  `AmountPerCell > 0`, sonst `tiberiumAmount`. Die Zelle wird über den
  vorhandenen Tiberium-Reduktionsbesitzer um `amount` reduziert.
- **Geld.** Der gutgeschriebene Wert ist
  `round(amount * tiberiumValue * (CashMultiplier * (1 + NumOrePurifiers *
  PurifierBonus)))` mit einpräziser Multiplikatorberechnung und Rundung von 0,5
  weg von null; der Besitzer erhält ihn über `TransactMoney`. Ein erfolgreiches
  Fressen setzt auch bei gerundetem Wert 0 das Aktiv-Flag.
- **Schwebende Anzeige.** Bei `Display=yes` und Sichtbarkeit für den lokalen
  Spieler zeigt `FlyingStrings::AddMoneyString` einen von null verschiedenen
  Wert an den Weltkoordinaten der Zelle mit `Z = max(object Z, cell Z)`,
  `TiberiumEater.Display.Houses` und `TiberiumEater.Display.Offset`. Die Simulation emittiert den geformten
  `BountyText` mit Hausfilter, Besitzer, Offset und Koordinaten; der
  Client-Kanal `FlyingCredits` wendet Nebel-, Hausfilter- und Hidden-Prüfungen
  an.
- **Animationen.** Die Liste ist `Anims.Tiberium<Tiberiumindex>`, wenn gesetzt,
  sonst `Anims`; unaufgelöste Namen werden verworfen. Eine leere Liste erzeugt
  nichts. Länge 1 wählt Element 0, Länge 8 wählt `[facing]` ohne RNG-Ziehung,
  wobei die native Ausrichtung
  `raw = PrimaryFacing.Current().GetFacing<8>(); facing = raw >= 7 ? 0 : raw + 1`
  lautet. Jede andere Länge zieht einmal
  `ScenarioClass::Random.RandomRanged(0, count - 1)`. Die Animation entsteht an
  den FLH-Koordinaten, gehört dem Besitzer des Fressers und erhält bei
  `AnimMove=yes` `SetOwnerObject`.
- **Neustart.** Nach dem Scan startet `active && TransDelay != 0` den Countdown
  über `TransDelay` Frames.

## Zuständigkeit in VERA20K

- `rules::phobos_tiberium_eater` hält `PhobosTiberiumEaterType` und den
  schichtübergreifenden `PhobosTiberiumEaterState`; `ObjectType::phobos_tiberium_eater`
  stellt das optionale Objekt bereit, und das Laden der Regeln leert es, wenn
  Phobos aus ist.
- `Simulation::phobos_update_tiberium_eater` in `sim::phobos_tiberium_eater`
  läuft in `Simulation::object_ai_visit_one_with_effects` nach `techno_ai_shell`
  (Phobos an, Nicht-Structure-Kategorien), vor den Munitions- und
  Gesundheits-Umwandlungszweigen.
- `Seldom::tiberium_eater_timer` speichert den Countdown im Entity-Save und wird
  nur bei Nichtstandard in den World-Hash gefaltet. Das Save-Layout
  `0xB5A1_0EB6` hängt `ProcessedType::phobos_tiberium_eater`,
  `Seldom::phobos_last_weapon_type`, `Seldom::phobos_drop_crate`,
  `Seldom::phobos_drop_crate_type` (beide mit `-1` gefüllt) und
  `Seldom::tiberium_eater_timer` (mit ungestartetem Timer gefüllt) an; ältere
  Saves migrieren mit ungesetztem optionalen Objekt, ohne letzte Waffe, mit
  ungesetzten Drop-Crate-Überschreibungen und ungestartetem Timer. Das
  zusammengeführte Layout `0xEA5A_0CDF` folgt sowohl diesem Writer als auch dem
  Phobos-Warhead-Writer; das aktuelle zusammengeführte Layout `0xBF13_C35D`
  verbindet es mit den vorgelagerten Brücken- und Deck-Befehls-Layouts.
- Der Digest-Teil `phobos-tiberium-eater-v1` hängt am Ende von `LATER_PARTS`
  unter dem aktuellen Layout `0xBF13_C35D`, nennt die `TiberiumEater.*`-Schlüssel
  und faltet jeden Typ mit optionalem Objekt, wenn Phobos spielt.
- Regressionstests: `rules::phobos_tiberium_eater_tests` (Feldlesen,
  Erzeugen/Zerstören, geschichtete Durchgänge, Zellwachstum und Animationslisten)
  und `sim::phobos_tiberium_eater::tests` (Gutschrift, Anzeige, Animationsauswahl
  und RNG, Timer und Sperren, Erzaufbereiter-Bonus, Gate und AI-Besuch-Hook).
