---
layout: default
title: VERA20k-motorn
lang: sv
---

# VERA20k

[English](../en/) · [简体中文](../zh-CN/) · [Deutsch](../de/) · [العربية](../ar/) · [Русский](../ru/) · **Svenska** · [ไทย](../th/) · [Türkçe](../tr/)

[Kampanjmanifest](campaign-manifest.md)

Red Alert 2: Yuri's Revenge — omskrivet från grunden i Rust.

En kort karta över koden. Om den säger emot koden är det koden som gäller. Kommentaren `//!` i början av varje modul beskriver vad modulen gör och vad den får bero på.

## Koden

Sökvägarna nedan ligger under `src/`. Arbetsytan har två crates:

- `vera20k-core` (`src/Cargo.toml`) innehåller tillgångar, regler, kartor, simulering, nätverk, delade hjälpfunktioner och headless- och skirmish-ingångarna.
- `vera20k` (`Cargo.toml`) innehåller appen, renderaren, gränssnittet, ljudet, tillgångsverktygen och spelets körbara fil. Den exporterar corens moduler igen.

- `sim/` — allt speltillstånd och den deterministiska spellogiken.
- `render/` — renderaren, byggd på wgpu.
- `app/` — fönster, inmatning, laddning och sparning; kopplar ihop sim, render, ui, audio och net.
- `ui/` — menyer, dialogrutor, skärmar i spelet och sidopanelen.
- `audio/` — ljudeffekter och musik.
- `net/` — LAN och UDP-transport över nätet, tillförlitlig leverans och utbyte av synkroniserade kommandon. Hur LAN- och nätspel fungerar beskrivs i [Networking.md](../en/Networking.md).
- `rules/` — originalspelets INI-filer och deras lager.
- `map/` — kartor, miljöer (theaters), terräng, triggers och generatorn för slumpkartor.
- `assets/` — tolkar för originalets filformat (`.mix`, `.shp`, `.vxl`, `.pal`, Bink-video med mera).
- `util/`, `asset_tools/` och `bin/` — gemensamma hjälpfunktioner, resursinspektion och extra program.

## Hur delarna hänger ihop

Det föränderliga speltillståndet ägs av `Simulation` (`src/sim/world/mod.rs`). `SimRuntime` binder den till matchens resurser, och `SimRuntime::advance_frame()` går igenom bildrutans deterministiska faser.

Appen gör om spelarens inmatning till kommandon för simuleringen. Efter varje bildruta lämnar den det nya tillståndet till renderaren och spelar upp ljuden som bildrutan gav upphov till. Renderingen läser bara simuleringens tillstånd, och `sim/` är aldrig beroende av `render/`, `ui/`, `audio/` eller `net/`.

![Applikationen skickar kommandon till simuleringen, som returnerar världstillståndet; applikationen skickar renderingsdata till renderingen.](../images/architecture.sv.png)

## Determinism

Samma tillstånd, inmatning och slumpfrö måste ge samma resultat på varje plattform och processor.

- Simuleringens matematik använder helst fixpunktstypen `SimFixed` i stället för flyttal.
- Tre slumptalsströmmar motsvarar originalets tre generatorer. En dragning från fel ström ändrar varje senare dragning.
- Objekten turas om i originalets ordning för aktiva objekt.

Vanligt spel hashar hela tillståndet en gång var 15:e bildruta för sin diagnostiska replay-logg; tester och prestandamätningar kan hasha varje bildruta. Flerspelarläget använder en egen synkroniseringskontrollsumma per bildruta; beräkning, utbyte och jämförelse sköts av ägarna för simuleringens tillstånd, sessionen och nätverkskommandona.

## Funktionsdokumentation

- [Återuppspelning som video](../en/replay-video.md): rendera en inspelad match till MP4 med den riktiga renderaren och ffmpeg.
- [Kampanjmanifest](campaign-manifest.md) — etapper, roller, överfört tillstånd, lokala kontroller och rummets uppsättning.
- [Autoreparation](../en/auto-repair.md): kryssa i den i Inställningar så reparerar skadade byggnader sig själva.
- [Kampanjens spelningshastighet](../en/campaign-game-speed.md): Spelkontroller visar spelhastigheten i varje kampanjuppdrag, och omstart och nästa uppdrag behåller hastigheten du spelade med.
- [Autosparning](../en/autosave.md): `[VERA] AutosaveMinutes=` sparar en offlinematch med några minuters mellanrum.
- [Sparningskomprimering](../en/save-compression.md): `[VERA] SaveCompression=` komprimerar nya sparningar medan ladsidan fortfarande läser deras huvud.
- [Filmundertexter](../en/movie-subtitles.md): den åtgärdade klippningen av CJK-tecken, alternativet `[VERA] MovieSubtitleOutline=` och offline-renderaren `subtitle-preview`.
- [Färgseendefilter](../en/color-vision-config.md): klientalternativet `[VERA] ColorVisionMode=`, som daltoniserar hela vyn.
- [Bredbildsbilder](../en/widescreen.md): en mods eller spelares egna bilder för menyerna `[VERA] WideMainMenu=`, resultatsidor och laddningsskärmar.
- [HD-grafik](../en/hd-art.md): omkopplaren `[VERA] HdArtWithPack=`, AI-uppskalad grafik ovanpå slagfältet vid mushjulszoom och en HD-sidopanel (Page Up växlar den).
- [Opus-ljud och -musik](../en/opus-audio.md): en fil `<name>.opus` spelas i stället för ett ljud, ett musikspår eller en hån.
- [Skärmar vid spelets slut](../en/ini-end-game-screens.md): resultatkortet, dess tema och slutresultatskärmens egen grafik.
- [Färjeorder](../en/ferry.md): tryck J och klicka på en avlämningsplats så kör ett transportfordon enheter dit och kommer tillbaka efter fler.
- [Formationslinje](../en/formation-line.md): håll F och dra med vänster knapp för att rada upp en grupp längs en ritad linje.
- [Lägen för hälsopelare](../en/health-bars.md): klientalternativet `[VERA] HealthBars=`.
- [RA2-läge](../en/ra2-mode.md): kryssa i det i Inställningar för att spela originalspelet Red Alert 2 från nästa start.
- [Spelarfärger i lobbyn](../en/skirmish-colors.md): de trettio färger en lobby listar, och `[SkirmishColors]` för en mods egna.
- [Gränssnittslayout](../en/interface-layout.md): `veraui.ini`, en mods egna platser för sidopanelen, kommandofältet och sidopanelens delar.
- [Datorstyrda spelare väljer närmaste fiende](../en/ai-nearest-enemy.md): regelnyckeln `[General] AINearestEnemy=` som hindrar datorstyrda spelare i alla mot alla från att välja människan som sin fiende.
- [Jetpack landar intill en upptagen ruta](../en/jumpjet-land-nearby.md): regelnyckeln `[JumpjetControls] LandNearby=` som skickar en Nighthawk som nekas sin landningsruta till närmaste lediga ruta.
- [Mjuk jetpack-vändning](../en/jumpjet-smooth-facing.md): regelnyckeln `[JumpjetControls] SmoothFacing=` som hindrar Nighthawks kropp från att rycka till vid start och avlastning.
- [Höga brodäck](../en/level-bridge-decks.md): en hög bro håller en enda däckhöjd, så en karta kan dra den över en dal eller en sluttning.
- [Minimapmarksken](../en/minimap-beacons.md): kryssa i det i Inställningar, tryck B och klicka på minimap för att sätta ett märke långt bort.
- [Menyöversikt](../en/menu-reference.md): varje sida och meny en spelare kan öppna, i och utanför en match, och var varje inställning sparas.
- [Kartformat](../en/map-format.md): större kartor och kartor för upp till 30 spelare, för den som skriver kartredigerare och verktyg.
- [Byte av primär fabrik](../en/primary-rotation.md): markera flera fabriker och tryck I för att låta dem turas om att vara primära.
- [Slumpkartetillägg](../en/random-map-extras.md): delningskoder, förval och val som lägger till något i en genererad karta, och `RMGMD.INI [Extras]` för en mods egna.
- [Externa starter](../en/spawn.md): `vera20k --probe` och `--generate-map`, som ett startprogram kör före en `-SPAWN`-match, och webbläsarens `probe()` och `generate_map()`.
- [Relationsfärger](../en/relation-colours.md): tryck Alt+A för att rita din sida blå, dina allierade gröna och dina fiender röda.
- [SHP-byggnadstorn](../en/ini-shp-turret-anims.md): regelnycklarna för ett byggnadstorn som ritas som en 32-bilds animation.
- [Kolumner i sidopanelens bygglista](../en/sidebar-columns.md): listan i Inställningar som lägger tre till fem byggbilder på en rad inom sidopanelens egen bredd.
- [Fuskkoder i skirmish](../en/skirmish-cheats.md) låter dig ge krediter, avslöja kartan och skapa fordon i en offlinematch.
- [Terrängdeformation](../en/terrain-deformation.md): rutan i skirmishspelets spelinställningar som låter explosioner trycka ner marken och kärnvapen lämna kratrar.
- [Gräns för supervapen](../en/superweapon-limit.md): reglaget i skirmishspelets spelinställningar som tillåter upp till 20 av varje supervapen, var och en med egen laddning, och nyckeln `SuperWeaponPerBuilding=`.
- [Ingen automatisk attack mot skördetröskor](../en/no-harvester-auto-attack.md): rutan i spelinställningarna som hindrar enheter från att själva välja skördetröskor som mål, medan skördetröskor fortfarande tar skada.
- [Tiberian Sun-is](../en/ts-ice.md): Ice Lake, de medföljande istilarna för snökartor och Firestorms ismekanik.
- [Originalregler som retail lämnar avstängda](../en/dormant-stock-rules.md): `Assaulter=`, `CanDetonateTimeBomb=` och andra gamemd-nycklar som bara en mod eller karta slår på.
- [Tiberian Sun-jonkanonen](../en/ts-ion-cannon.md): `Type=IonCannon`, Tiberian Suns supervapen som skjuter en jonladdning mot en ruta, vilket en mod eller karta slår på genom att lista det.
- [Flera åskstormar samtidigt](../en/lightning-storm-concurrency.md): `[General] LightningStormMaxConcurrent=` låter en mod eller karta köra flera stormar på en gång; utan den spelar originalets enstormsspel vidare.
- [Tiberian Sun-limpeter](../en/ts-limpets.md): `LimpetFactor=`, `AV=`, `IsLimpetMine=` och `IsLimpetDrone=`, Firestorms limpetminor som saktar ner ett fordon och låter angriparen se genom det.
- [Tiberian Sun-skrottljud](../en/ts-anim-sounds.md): nycklarna `BounceSound=` och `ExpireSound=` som Yuri's Revenge tog bort, för studsande skrott och `[VoxelAnims]`.
- [Tiberian Sun-nät](../en/ts-webs.md): Firestorms `Webby=`-stridsspetsar som naglar fast infanteri, med `IsWebImmune=` och sekvensen `Struggle`.
