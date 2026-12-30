---
layout: default
title: Kampanjserier
lang: sv
---

# Kampanjserier

En serie ligger i `campaigns/<serie>/campaign.ini`. Varje uppdrag anger en karta och kan ange regler, roller, vägar och det tillstånd som följer med till nästa uppdrag. Spelarna kan styra en gemensam fraktion eller ha olika roller.

Kör `asset campaign-check` för att testa ett uppdrag utan att öppna ett rum. Skapa ett LAN-rum för att spela tillsammans. Internetrum kräver också lobbystöd. Den vanliga menyn **Kampanj** använder spelets kampanjlista i `battlemd.ini`.

[Nyckelöversikt](campaign-manifest-keys.md) listar tillåtna värden, standardvärden och läsplatser för varje avsnitt.

## Börja med ett uppdrag

Börja med den här seriestrukturen.

```text
campaigns/broken-line/
  campaign.ini
  maps/opening.map
```

```ini
[Stage Opening]
Map=maps/opening.map
```

Som standard styr alla spelare i rummet fraktionen i kartans `[Basic] Player` och delar på enheter, byggnader och pengar. Den lokala kontrollen simulerar en spelare.

Kartan behöver inte ändras. Sätt `MinPlayers=2` och `MaxPlayers=4` under `[Stage Opening]` för två till fyra spelare. Ange `MaxPlayers=1` för en ensam spelare.

Spara `campaign.ini` som UTF-8 och håll den inom 64 KiB. Semikolon börjar en kommentar. Avsnittsnamn, nycklar samt uppdrags-, roll- och väg-ID:n jämförs utan hänsyn till ASCII-skiftläge. ID:n använder ASCII-bokstäver, siffror, understreck och bindestreck. Kartsökvägen är relativ till seriemappen och använder snedstreck. Både manifestet och dess kartor måste upplösas inom serien. Använd vanliga filnamn, utan enhetsbokstäver, överordnade katalogsegment eller reserverade Windows-enhetsnamn som `CON` och `COM1`.

Titelsökningen använder exakt språkvariant, sedan basspråket och sedan `Title`. Till exempel går `Title.zh-CN` före `Title.zh`. Listorna i inställningen sorteras efter den upplösta titeln. Leverera ett manifest med alla översättningar. Manifestets digest omfattar kommentarer och radslut, och rummet jämför det tillsammans med kartans exakta SHA-256 och digesten för kartan efter att inkluderingarna expanderats.

## Kör författarkontrollen

```text
asset campaign-check campaigns/broken-line/campaign.ini Opening 120 --ra2-dir "/path/to/Yuri's Revenge"
```

Använd uppdrags-ID:t och ett positivt bildantal. Verktyget laddar den författade kartan och kontrollerar varje refererad fraktion. Det kör uppdraget på Normal med ett fast seed, bygger upp det från den diagnostiska inspelningen och kontrollerar varje begärd bild. Resultatet är JSON med `stage`, `manifest_sha256`, `map_sha256`, `checked_frames` och `final_state_hash`. Kör kontrollen för varje mål, med ett bildantal som uppdraget kan nå.

Ett manifestfel anger fil, avsnitt, nyckel, radnummer och en föreslagen rättelse. För felet **ett beviljande namnger en odeklarerad roll** kontrollerar du delen före punkten mot `[Roles <id>]`. För en okänd fraktion kontrollerar du kartans faktiska `[Houses]`-ID:n. Vid en filavvikelse i rummet jämför du de två digestarna och kontrollerar de inkluderade kartans INI-filer. Kör en LAN-session för att kontrollera faktiskt rollval, mellanspel och vägomröstningar.

## Lägg till roller och ett andra uppdrag

Kartorna för öppning och final i det här exemplet behöver vardera `Americans` och `Russians` i `[Houses]`. Båda uppdragen har två spelplatser. Lägg till matchande roller för varje mål som spelarna kan nå.

```ini
[Campaign]
Title=Broken Line
Title.zh-CN=断线

[Stage Opening]
Map=maps/opening.map
Title=Breakthrough
Title.zh-CN=突破
MinPlayers=2
MaxPlayers=2

[Roles Opening]
Lead=Americans
Support=Americans

[Grants Opening]
Lead.Russians=FullControl
Support.Russians=UnitsOnly

[Rules Opening]
NetworkDiplomacyBriefing=Yes

[Routes Opening]
Coast=Finale

[CarryOver Opening]
Globals=Yes
Countdown=Yes
House.Americans=Credits,Difficulty
House.Russians=Credits

[Stage Finale]
Map=maps/finale.map
MinPlayers=2
MaxPlayers=2

[Roles Finale]
Lead=Americans
Support=Americans
```

`Lead` och `Support` har full behörighet över sin primära fraktion `Americans`. `Lead` får också ge taktiska order och kommandon som kräver full kontroll över `Russians`. `Support` får ge taktiska order för `Russians`. En extra behörighet tillhör sin roll för det uppdraget. Deklarera den igen i finalen om rollen behöver den där.

Resultatskärmen märker varje gren med målets titel. Den inbyggda **Försök igen** använder det aktuella uppdraget och dess inkommande överföring. Namnet Försök igen är reserverat för det aktuella uppdraget. Utelämna det för att använda den inbyggda åtgärden. Använd ett annat gren-ID för en väg som visas under **Fortsätt**. En sluten slinga kan återbesöka ett uppdrag och tillämpa den utgående posten.

`Globals`, `Countdown` och `MapStage` accepterar booleska värden och standardvärdet är `No`. `House.<id>` tar `Credits`, `Difficulty` eller båda som en kommaseparerad lista. Varje mottagande karta måste innehålla de överförda fraktions-ID:na. Dess `[Basic] CarryOverMoney` skalar kreditökningen och `CarryOverCap` begränsar den. Använd `CarryOverMoney=100%` och `CarryOverCap=-1` för att lägga hela det överförda beloppet till den mottagande fraktionens budget. Ange `TimerInherit=Yes` i den mottagande kartan för att acceptera en sparad nedräkning.

### Regelöverstyrningar

Ange `NetworkDiplomacyBriefing=Yes` för att visa uppdraget och den skrivskyddade roll- och behörighetsöversikten under **Diplomati**. Lägg briefingen i `[Basic] Briefing` eller scenariots briefing i `MISSIONMD.INI`. Använd `@` för radbrytning i karttext.

## Installera och öppna ett rum

Lägg serien under `campaigns/<serie>/` i spelmappen eller den aktiva moden. Varje spelare behöver samma spelsbuild, regler och kampanjfiler. Behåll katalogstrukturen, inklusive alla filer som kartorna inkluderar. Om båda platserna innehåller en serie med samma namn levererar den aktiva moden den.

1. Skapa ett LAN-rum. I lägeslistan finns installerade kampanjer och egna serier. Välj en installerad kampanj och karta direkt utan att packa upp kartan eller skapa en `campaign.ini`.
2. Välj uppdrag och svårighetsgrad. Med **Gemensam fraktion** styr alla fraktionen i `[Basic] Player`. Flera spelare kan dela en roll och dess behörigheter. Ett `+` visar att någon redan har rollen. Rummet delar ut lediga roller först och ger sedan ytterligare spelare den första rollen. Kontrollera fördelningen före start.
3. Starta när rummet är redo. En saknad roll, avvikande filer eller ett spelarantal utanför uppdragets gränser hindrar matchen från att starta. Om en start avbryts innan uppdraget börjar, till exempel för att en dator inte kunde ladda det, kommer rummet tillbaka med samma uppdrag, samma svårighetsgrad och det överförda tillståndet. Värden kan då starta det igen.

Internetrum kräver en WOL-lobby som annonserar `campaign_rooms` och vidarebefordrar kampanjalternativen vid inträde, vid start och till skådare. Använd LAN om internetlobbyn rapporterar att kampanjrum inte är tillgängliga. [Nätverksöversikt](../en/Networking.md#multiplayer-campaign-rooms)

En roll kan få taktisk behörighet över andra fraktioner. En författare kan lägga en skrivskyddad briefing och rollöversikt på knappen **Diplomati** i spelet. Kolumnen **Roll** är för spelare. Skådare på anslutningsnivå har ingen roll och räknas inte mot uppdragets kapacitet. Om värden har placerat åskådare i de vanliga lobbyraderna rensar du dessa rader före kampanjstart. Använd lobbyns åtgärd **Bevaka** där den finns.

Ett mellanspel i spelet kan hålla matchen tills spelarna når samma punkt. Online fortsätter de andra efter ungefär en halv minut utan en spelare som tappat anslutningen, och den spelaren kommer ikapp när hen är tillbaka. På resultatskärmen startar **Försök igen** uppdraget från dess inträdespost. **Annan väg** cyklar genom de tillgängliga målen. **Fortsätt** röstar på det visade målet och överför det utgående uppdragets valda tillstånd. Varje spelare i resultatomröstningen måste välja samma åtgärd. Online väntar omröstningen inte på en spelare som tappat anslutningen. Skådare får lämna under omröstningen.

## Spela upp ett spelat uppdrag

Använd spelsbuilden och tillgångarna som matchar inspelningen. Behåll kartan på dess inspelade sökväg under `campaigns/<serie>/`. En diagnostisk inspelning innehåller de accepterade rollerna, behörigheterna och överföringen samt de simuleringsparametrar som användes under mellanspelen.

```text
vera20k --replay replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
vera20k --replay-verify replays/session.json --ra2-dir "/path/to/Yuri's Revenge"
```

Det första kommandot öppnar uppspelningen. Det andra verifierar den utan fönster eller lobbyanslutning och skriver ut det slutliga tillståndets hash. Den huvudlösa verifieraren använder originalets regler. Skapa en ny diagnostisk inspelning om spelet rapporterar en inkompatibel version. [Format för diagnostisk uppspelning](../en/Networking.md#diagnostic-replays)
