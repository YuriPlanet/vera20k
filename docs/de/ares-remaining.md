---
layout: default
title: "Ares 3.0: verbleibende Arbeit"
lang: de
---

# Ares 3.0: verbleibende Arbeit <a id="ares-30-remaining-work"></a>

[English](../ares-remaining.md) · [简体中文](../zh-CN/ares-remaining.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Diese Seite listet auf, was der Ares 3.0-Portierung noch fehlt, und für jede Lücke die GameMD-Logik, von der sie abhängt. Die unterstützten Ketten sind in [ares.md](ares.md) aufgeführt; Die Adressen, Dispositionen und kleineren Residuen jeder Kette befinden sich in ihrem eigenen `docs/ares-*.md`, und die absichtlich übersprungenen Hooks befinden sich in [ares-skipped-hooks.md](ares-skipped-hooks.md).

## Wo es steht <a id="where-it-stands"></a>

- Alles ist in jedem Build enthalten und wird gespielt, wenn das Spiel Ares ([ares.md](ares.md)) spielt; Andere Spiele behalten ihr Verhalten. Die einzige bewusste Änderung für jedes Spiel: Gebäude und Flugzeuge werden nicht länger von `Cloakable=` getarnt (native Vanilla tat dies nie; siehe [ares-bugfixes.md](ares-bugfixes.md)).
- INI-Schlüssel: Die wiederhergestellte Ares-Quelle liest 684 verschiedene Schlüssel. Die Engine liest jeden Gameplay-Schlüssel unter ihnen. Die noch ungelesenen Schlüssel sind UI- und Frontend-Schlüssel (uimd.ini `[UISettings]`, Kampagne `HoverSound`, die Filmliste, `DebugKeysEnabled`, `DirectX.Force`) und die Präsentationsschlüssel `DamageSmokeParticleSystems` / `DamageSparksParticleSystems`. Ares 3.0 selbst lädt niemals `[RadiationTypes]` oder `AttachEffect.Damage`/`.DamageDelay` (kein Reader in der DLL; siehe [ares-radiation.md](ares-radiation.md) und [ares-attach-effect.md](ares-attach-effect.md)). `ares-src/report/ini_coverage.tsv` ist nicht erschöpfend; Verwenden Sie den Schlüsselscan unter Extras.
- Hooks: Ares 3.0 installiert 1448 (`report/hooks.tsv` listet auch 234 0.A-Hooks auf, die 3.0 entfernt hat). Die Motorquelle zitiert 1060; Die Kettendokumente geben 384 weitere Dispositionen an (an anderer Stelle portiert, gleichwertig, nicht anwendbar, übersprungen oder Rest); 4 sind unberührt, am Ende aufgeführt. Eine Restdisposition ist immer noch eine Lücke: Alle Reste in den Kettendokumenten sind auf dieser Seite gesammelt, die Gameplay-Dokumente unter [Smaller gameplay residuals](#smaller-gameplay-residuals).
- Tests beim Commit, der diese Seite hinzufügt, als Ares noch eine Build-Funktion war (RA2_DIR war auf eine Einzelhandelsinstallation eingestellt): Abgesehen von einer später behobenen Fixture-Erwartung (dem WithConst-Test) waren die Fehler nur umgebungsbedingt: Die lokale Einzelhandelsinstallation ist traditionelles Chinesisch, daher werden `rules::campaign_loading::tests::campaign_mission_names_use_physical_mission_and_csf_inputs` und sechs Client-CSF-Tests (selection_navigation x4, `messages::trigger_message_csf_labels_match_original_lookup_through_retail_archive_reader`, `tooltips::retail_ifv_tip_names_its_turret_or_passenger`) mit englischem Text verglichen. Sie versagen auf der Hauptseite auf die gleiche Weise.

## Lagerlücke im Vorbeigehen gefunden <a id="stock-gap-found-in-passing"></a>

Ohne Ares-Abhängigkeit: Generate_Starting_Units (0x5D6D80) stoppt für jedes spätere Haus, wenn ein Haus keine Kandidaten für die Starteinheit hat; VERA überspringt nur dieses Haus.

## Ares-Mechanismen teilweise portiert <a id="ares-mechanisms-ported-in-part"></a>

| Mechanismus | Was fehlt | Wo |
|---|---|---|
| `CanMakeStuffUp` | Die Regelzüge und die 90-Frame-Infanterie-Panik werden portiert und die geschriebenen Werte werden in `AresMadeUpRules` gespeichert, aber noch nichts liest sie: 28 Regelfelder mit etwa 110 Lesestellen, viele davon in freien Funktionen ohne Simulation | [ares-warhead-residuals.md](ares-warhead-residuals.md) |
| EMP | Neuberechnung des Zauns eines LaserFencePost (0x4533A0, VERA baut keine Zaunabschnitte) | [ares-emp.md](ares-emp.md) |
| Raffinerielager | Der Weeder-Store, der keepTiberium-Arm von Removed_From_Game, ein fünfter Tiberium-Slot, die Speicher-Pips (0x44D755, 0x709B4E) und der `Message.SilosNeeded`-Text (erfordert ein Sim-to-Client-Nachrichtenereignis) | [ares-tiberium.md](ares-tiberium.md) |
| Grabendurchquerung | Nur eine reine Gebäudeauswahl erhält den Cursor und klickt; Strg+Alt über einem verbündeten Graben behält seine Standardantwort; `GarrisonedIn` wird nicht beibehalten | [ares-building-hooks.md](ares-building-hooks.md) |
| Feuersturmzonen | Andere Neuberechnungsschreiber als das Umschalten (eine Überlagerungsänderung, Auslöseaktion 40) und das Platzieren eines Abschnitts während eines Feuersturms behalten die alte Zonenklasse | bei [ares-firestorm.md](ares-firestorm.md) |
| DropPod | Eine negative Zählung (native Schleifen etwa 2^32 Versuche), SetDestinations Prolog und Teleporter-Arm, der eigene Bewegungsapparat des Fußes antwortet, während die Kapsel fliegt, eine Landung nach dem Ende von `DropPod=` | [ares-superweapon-types.md](ares-superweapon-types.md) |
| HunterSeeker | Die Röhrenkoordinate eines Ziels in einem Tunnel; Die Ausrichtungsumrechnung kann sich um eine binäre Winkeleinheit | unterscheiden [ares-hunter-seeker.md](ares-hunter-seeker.md) |
| Geländebrand | Finish_Fire_Deaths Zerfall eines Baums ohne Gesundheit (ein tödlicher Treffer entfernt zuerst den Baum), die Ausbreitung läuft nach dem Animationsschritt | [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md) |

## Kleinere Spielreste <a id="smaller-gameplay-residuals"></a>

Die anderen Gameplay-Reste der Kette dokumentieren. Sie benötigen einen Mod-Key oder sind auf Einzelhandelsdaten angewiesen.

| Rest | Haken | Wo |
|---|---|---|
| Fliegende Träger: Gespawnte Flugzeuge behalten ihr Start-Z und der Spawn-Manager richtet sie auf seine Zelle | `0x414338`, `0x6B783B` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| Capture Manager und Parasit auf jedem Waffenslot (TechnoClass Init_1), mit den Parasiten-Slot-Hooks | `0x6F407D`, `0x629804`, `0x62A020`, `0x62A7B1` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| Gunner zeitlicher Tausch | `0x74642C`, `0x74653C` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| Schwebe `DeployToLand` Landung | `0x513EAA`, `0x514A21`, `0x514DFE` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| Ablauf des Ziels „Occupier + VehicleThief“ | `0x4D9A83` | [ares-techno-hooks.md](ares-techno-hooks.md) |
| Der PermaDisguise-Arm von `InfantryClass::ClearDisguise` hat keinen Rust-Aufrufer | `0x5227A3` | [ares-combat-sim-hooks.md](ares-combat-sim-hooks.md) |
| `GarrisonedIn` wird nicht beibehalten: Die übersprungene Todesanimation eines in Garnison stationierten Infanteristen, seine Veröffentlichung auf Limbo und Unlimbo | `0x518434`, `0x51DF38`, `0x51DFFD` | [ares-building-house-hooks.md](ares-building-house-hooks.md) |
| Ein neu gepackter MCV, der noch nicht platziert ist, überspringt das Konvertierungsende | `0x449FF8` | [ares-bugfixes.md](ares-bugfixes.md) |
| UnInit kündigt den Ablauf nur an, wenn Limbo fehlschlägt; VERA behält beide Sendungen und deren Befehl | `0x5F6612` | [ares-bugfixes.md](ares-bugfixes.md) |
| Abgelaufene Flamer/Scorch-Animationen erzeugen keine SmallFire/LargeFire-Animationen (benötigt `MapClass::GetRandomCoordsNear`); Einzelhandel setzt weder Schlüssel | `0x4250C9`, `0x42511B`, `0x42513F` | [ares-anim-particles.md](ares-anim-particles.md) |
| In den Einzelhandelsdaten ruhend: Doggie, der `DeathAnims=`-Besitzer, das Superwaffentor von Mission_Guard, der Ares-Nuke-Typ der Interkontinentalraketenkiste, der MakeInfantryOwner einer Kugelschadenanimation außerhalb von Phobos | `0x51F628`, `0x518CB3`, `0x51ABD7`, `0x5200C1`, `0x51849A`, `0x449716`, `0x6CEEB0`, `0x469C4E` | [ares-building-house-hooks.md](ares-building-house-hooks.md) |
| Superwaffengeld: Lade-Entlade-Aktivierung mit `Money.Amount` | keine | [ares-superweapon-money.md](ares-superweapon-money.md) |
| AttachEffect: `TemporalHidesAnim` und die luftgestützte Halbstreckensammlung | keine | [ares-attach-effect.md](ares-attach-effect.md) |
| Landkraftwerke: Ein Haus ohne Kandidaten ist von Natur aus ein fataler Fehler (`0x1001DEF6`); VERA verbindet nichts | keine | [ares-country-powerplants.md](ares-country-powerplants.md) |
| Auch bei Phobos: Phobos `SuperWeaponSidebar.*Houses` behält den 0x80-Puffer | `0x4750EC`, `0x475107` | [ares-bugfixes.md](ares-bugfixes.md) |

Äquivalenznotizen, die keinen Port benötigen, bleiben in ihren Kettendokumenten: INI `+` Nummerierung und Abschnitts-Caching ([ares-ini-syntax.md](ares-ini-syntax.md)), der städtische Empfänger und die Hauptzüge der Zufallskarte ([ares-rmg.md](ares-rmg.md)), die Länderauswahl und -flaggen ([ares-country-presentation.md](ares-country-presentation.md)) und das Nebenthema und Dialog-Caching ([ares-side-defaults.md](ares-side-defaults.md)).

## WaterImage-indexierte Waffen <a id="waterimage-indexed-guns"></a>

`WaterImage=` wird portiert: der Read (`715320`, Body `10041DC0`) in `rules::native_processing::pass_techno`, der VXL-Draw (`73B4A0`, Body `100481E0`) in `app::presentation::instances::units` und der SHP-Draw (`73C5FC`, `73C655`, `73C69D`, `73C702`) in `app::presentation::instances::shp`.

Offen: ein Paar, dessen zwei Typen sich in TurretCount oder IsGattling unterscheiden. Native verwendet TurretCount/IsGattling des tatsächlichen Typs, um die Basis- oder indizierten Geschützslots des gezeichneten Modells auszuwählen, während die Atlas-Schlüssel sie vom gezeichneten Modell ableiten, sodass ein solches Paar ein anderes oder kein Geschütz anzeigen kann. Um das Problem zu beheben, sind separate physische Slot-Identitäten über den Voxelkatalog und den Atlas erforderlich. Die bisher gescannten Mods (die neun Paare von Red Resurrection) haben kein solches Paar.

[Ares WaterImage specification](https://ares-developers.github.io/Ares-docs/restored/amphibiousimagechanges.html)

## Präsentation und Benutzeroberfläche nicht portiert <a id="presentation-and-ui-not-ported"></a>

- Für die Einheitengrafik sind weiterhin die oben genannten gemischten Schusswaffen-Ziehungen erforderlich. Der Turm einer `Turret=yes` NoSpawnAlt-Einheit über ihrem WO-Körper (`0x73B6E3`) ist ein Rest in [ares-techno-hooks.md](ares-techno-hooks.md).
- Technos: die Schadensfunken- und Rauchpartikelsystemlisten (`DamageSparksParticleSystems`, `DamageSmokeParticleSystems`; `0x6FAD49`, `0x702894`). Siehe [ares-techno-hooks.md](ares-techno-hooks.md).
- Seitenleiste und Bildschirme: das Beobachter-Strip-Art (`0x6AA0CA`, `0x6AA164`; [ares-country-presentation.md](ares-country-presentation.md)), der Tooltip der Geld-Superwaffe (`0x6A932B`).
- Paletten: `Palette` (`0x62D015`) eines Partikeltyps. Siehe [ares-anim-particles.md](ares-anim-particles.md) und [ares-bugfixes.md](ares-bugfixes.md).
- Audio: der Bewegungssound unter einem Magnetron (`0x4DAA68`, `0x7101CF`), der amphibische Wassersound (`0x51D799`) sowie lose WAV-Samples und zusätzliche Audiotaschen (`0x4016F0`).
- Das Ares-Kampagnenmenü (uimd.ini `[UISettings]` `CampaignList`, `Campaign1`..`Campaign4`, die Kampagnenschlüssel `DebugOnly`/`HoverSound`/`Summary`) und unbegrenzte Spielerfarben (`[Colors] Count` über 8). Die Standardeinstellungen von Ares stimmen mit der Engine überein. Siehe [ares-sidebar-ui-hooks.md](ares-sidebar-ui-hooks.md).
- Ares' MapSnapshot-Tastaturbefehl (Hook `0x533058`); FPSCounter, TogglePower und die Debug-Befehle befinden sich in [ares-commands.md](ares-commands.md).
- Die Front-End-Hooks gehören zu den unberührten unten: die Skirmish-MultiEngineer-Option und die uimd.ini-Einstellungen. Die DLL-Installation (Prüfsummen, Speicherstrom, Kopierschutz, Protokoll, Swizzling, Start und Befehlszeile) befindet sich in [ares-skipped-hooks.md](ares-skipped-hooks.md).
- Overlay-Radarfarben (OverlayTypeClass_GetRadarColor, `1006ACC0`, Hook `0x5FED00`): Ares gibt das `RadarColor`-Feld des OverlayType zurück, in dem VERA die SHP-Frame-Header-Farbe für die Kartenvorschau liest. Der Rest von `Misc/RMG.cpp` ist in [ares-rmg.md](ares-rmg.md).

## So geht es weiter <a id="how-to-continue"></a>

Beweise, in dieser Autoritätsreihenfolge: `ares-src/decompiled/functions/<addr>.c` (Ghidra C der echten 3.0-DLL), `ares-src/reference/gamemd_hooks/<addr>.c` (die Gamemd-Funktion um jeden Haken, markierte Hakenlinie), die mit Anmerkungen versehene Gamemd-Ghidra-Datenbank und `ares-src/src` (wiederhergestellte Quelle, zur Orientierung; wenn sie und die DLL nicht übereinstimmen, gewinnt die DLL). Diese befinden sich nicht im Repository.

Für jeden Artikel:
- Portieren Sie den genauen INI-Lesevorgang (Abschnitt, Schlüssel, Konstruktorstandard, Valueable/Nullable, Parser, Find vs. FindOrAllocate, Lesereihenfolge) mit den `read_ares_*`-Helfern in den `src/rules/ares_*.rs`-Reader der Erweiterung.
- Portieren Sie den Hook beim einzigen Besitzer der Engine der eingehängten GameMD-Funktion hinter dem Schalter des Spiels, `RuleSet::ares` (`RuleSet::ares_form`, wo nur Daten benötigt werden. Regeln lesen die Ares-Methode (halten), unter Angabe der Ares.dll-Funktion und der GameMD-Hook-Adresse.
- Der neue Simulationsstatus wird gespeichert (Standardeinstellung) und in einer Eigentümerstruktur mit Vorgängen mit Regelnamen weltweit gehasht. Die Architekturwächter überprüfen dies.
- Ein bis drei gezielte Tests pro Mechanismus. Ein Standard-Oracle-Test, bei dem ein installierter Ares-Hook seine Erwartungen in einem Spiel ohne Ares ändert, behält seine Erwartungen bei, und ein Ares-Fall erhält die Ares-Erwartungen unter Berufung auf den Hook.
- Verschieben Sie die Zeile des Elements von dieser Seite in sein Kettendokument und fügen Sie die Kette zu [ares.md](ares.md) hinzu.

## Werkzeuge <a id="tools"></a>

Ares INI-Schlüssel, die die Engine nicht zitiert (neben `ares-src/` und `vera20k/` ausführen):

```python
import os, re
pat = re.compile(r'(?:Read\w*|Get\w*|\.Read)\s*\(\s*(?:exINI|exArtINI|pINI|pArtINI|INI)?\s*,?\s*'
                 r'(?:pSection|section|pID|pArtSection|sec\w*|pKey|"[^"]+")\s*,\s*"([A-Za-z][A-Za-z0-9_.%]*)"')
keys = {m.group(1) for r, _, fs in os.walk('ares-src/src') for f in fs if f.endswith('.cpp')
        for m in pat.finditer(open(os.path.join(r, f), encoding='latin-1').read())}
src = '\n'.join(open(os.path.join(r, f), encoding='utf-8', errors='replace').read()
                for r, _, fs in os.walk('vera20k/src') for f in fs if f.endswith('.rs')).lower()
quoted = lambda k: ('"' + k.lower().split('%')[0]) in src if '%' in k else ('"' + k.lower() + '"') in src
print(sorted(k for k in keys if not quoted(k)))
```

Ares 3.0-Hooks, die weder in der Engine noch in einem Kettendokument zitiert werden:

```python
import os, re
def tokens(paths):
    text = '\n'.join(open(p, encoding='utf-8', errors='replace').read() for p in paths).upper()
    return {t.lstrip('0') for t in re.findall(r'[0-9A-F]{5,8}', text)}
src = tokens(os.path.join(r, f) for r, _, fs in os.walk('vera20k/src') for f in fs if f.endswith('.rs'))
docs = tokens(os.path.join('vera20k/docs', f) for f in os.listdir('vera20k/docs')
              if f.startswith('ares') and f != 'ares-remaining.md')
dll = {p[0].upper().lstrip('0'): p[3].upper().lstrip('0')
       for p in (l.rstrip('\n').split('\t') for l in open('ares-src/symbols/hooks_30.tsv', encoding='latin-1')) if len(p) > 3}
rows = [r for r in (l.rstrip('\n').split('\t') for l in open('ares-src/report/hooks.tsv', encoding='latin-1'))][1:]
rows = [r for r in rows if r[2] != 'removed_in_3.0']
keys = lambda r: {r[0].upper().lstrip('0'), dll.get(r[0].upper().lstrip('0'), '')} - {''}
print(sum(bool(keys(r) & src) for r in rows), 'cited in src of', len(rows))
for r in rows:
    if not keys(r) & src and not keys(r) & docs:
        print(r[0], r[1], r[3])
```

gamemd-Decompiler: ein kopfloses Ghidra-Projekt über der kommentierten Datenbank außerhalb des Repositorys. Importieren Sie einmal (analyzeHeadless <dir>/ghidra-gamemd gamemd -import gamemd-annotated-2026-11-03.gzf) und dekompilieren Sie dann die Funktion, die jede Adresse enthält, mit einem Postskript, das DecompInterface.decompileFunction(getFunctionContaining(addr), 120, monitor) aufruft.

Einzelhandels-INIs für Einzelhandelstests: Führen Sie `extract-ini` des Repos in `ini/` aus und legen Sie `RA2_DIR` fest.

## Unberührte Haken <a id="untouched-hooks"></a>

Diese 4 Ares 3.0-Hooks werden weder in der Engine noch in einem anderen Chain-Dokument zitiert (das Hook-Skript oben überspringt diese Seite).

| Haken | Ares.dll | Name | Quelle |
|---|---|---|---|
| `0x69801A` | `1006AF40` | Game_GetGameTypePrefs_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x699043` | `1006AF00` | GameMode_SaveGameSettings_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x6AEE6A` | `1006B070` | Skirmish_InitializeDialog_MultiEngineer | `Misc/Skirmish.cpp` |
| `0x5FACDF` | `10006030` | Options_LoadFromINI | `Ares.UISettings.cpp` |
