<img src="../images/new-conscirpt-hero-image.png" alt="VERA20K huvudbild" width="100%">

<p align="center" dir="ltr">
  <a href="README.vi.md" lang="vi">Tiếng Việt</a> · <strong>Svenska</strong> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a> · <a href="README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="README.de.md" lang="de">Deutsch</a> · <a href="README.ar.md" lang="ar" dir="rtl"><img src="../images/readme-arabic.svg" height="24" align="top" alt="العربية"></a> · <a href="README.es.md" lang="es">Español</a> · <a href="README.ko.md" lang="ko">한국어</a> · <a href="README.ru.md" lang="ru">Русский</a> · <a href="README.th.md" lang="th">ไทย</a> · <a href="README.tr.md" lang="tr">Türkçe</a> · <a href="../../README.md" lang="en">English</a>
</p>
<p align="center" dir="ltr">
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="Gå med i Discord-servern" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ-grupp (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ-grupp (RA20K.com)" height="23" align="middle">
  <a href="https://space.bilibili.com/3747591147752186"><img src="https://img.shields.io/badge/Bilibili-VERA20K-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="VERA20K på Bilibili" height="23" align="middle"></a>
  <a href="https://space.bilibili.com/24957695"><img src="https://img.shields.io/badge/Bilibili-Rust%E7%BA%A2%E8%AD%A6-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="Rust红警 på Bilibili" height="23" align="middle"></a>
</p>

# VERA20K

VERA20K är en communitydriven nyimplementation med öppen källkod av spelmotorn för Red Alert 2:
Yuri's Revenge i Rust. Ta med ditt eget exemplar av spelet för att utveckla eller spela.

VERA20K görs av spelare, för spelare, och det är spelarna som har sista ordet om vart projektet
ska gå.

<img src="../images/vera20k-screenshots.png" alt="VERA20K: inställningar för skirmish och bild från spelet" width="100%">

## Ladda ner och spela

1. Installera Red Alert 2: Yuri's Revenge från Steam eller EA-appen.
2. Ladda ner VERA20K för ditt system från [releasesidan](https://github.com/YuriPlanet/vera20k/releases).
3. Öppna filen du laddade ner. Den hittar ditt spel och installerar VERA20K i en egen mapp.

Fastnat? Läs [hjälpsidan](https://vera20k.org/sv/help).

Spelar du på en Android-telefon eller surfplatta med 64-bitars ARM? Från v0.4.8 hämtar du APK-filen från [Android-releaserna](https://github.com/YuriPlanet/vera20k-shell/releases).

Spelar du på en Nintendo Switch? Testa den inofficiella [homebrew-porten](https://gitee.com/chumenzuoguai/vera20k-switch/releases) av chumenzuoguai.

Spelar du på en HarmonyOS-dator? Testa den inofficiella [HRA20K-porten](https://github.com/IChuJianI/HRA20K/releases) av IChuJianI.

## Status

Skirmish och matcher över LAN och internet fungerar, och VERA20K har redan funktioner som originalet aldrig hade, till exempel formationsorder, terrängdeformation och ett RA2-läge. Moddar och kartor kan också lägga till egen kod med [Wasm-moduler](../en/wasm-modules/guide.md). Kampanjerna är inte klara än. Härnäst vill vi göra klart dem, få stora slag att gå smidigt på äldre datorer och lägga till nya spellägen och funktioner. Vi vill också fixa buggar, förbättra generatorn för slumpkartor och göra gränssnittet bättre, framför allt för multiplayer.

## Bidra

**Uppskattade PR:er** — refaktorering, prestanda, vägval för enheter, UI/UX, slumpkartgenerator.

Medverkande kan ta ansvar för delar av motorn, med stor frihet att göra ändringar som driver
VERA20K framåt.

Underhållarna hjälper till med granskning, integrering och sammanslagning. Du får fullt
erkännande för ditt bidrag. Se [CONTRIBUTING.md](../../CONTRIBUTING.md) för villkor för bidrag.

Administratörer: [Halvor Nikolai Rusten](https://github.com/hrusten), [Randerion(HaoJun0823)](https://github.com/HaoJun0823), [libi](https://github.com/libi), [Norrapat Nimmanee](https://github.com/icharge)

Underhållare: [风雨声](https://github.com/996666925), [Kironix](https://github.com/EncoreAlpha), [zzzzzzzh321](https://github.com/zzzzzzzh321), [八音盒](https://github.com/1372704087), [hathlife](https://github.com/hathlife), [IronShock](https://github.com/IronShock)

Diskussionen sker på [Discord](https://discord.gg/kmjRUn5m5F) och i QQ-gruppen (1097193563).

## Arkitektur

Motorn har tre huvuddelar:

- **Simulering:** Ansvarar för speltillstånd och spellogik.
- **Rendering:** Ritar upp terräng, enheter och byggnader med originalspelets grafik på GPU:n.
- **Applikation:** Hanterar inmatning, menyer, ljud och plattformsintegration och kopplar ihop systemen.

Denna uppdelning stöder deterministiskt spel.

Pilarna visar dataflödet:

![Applikationen skickar kommandon till simuleringen, som returnerar världstillståndet; applikationen skickar renderingsdata till renderingen.](../images/architecture.sv.png)

### Motor och plattformsskal

Det här repot är motorn. För varje plattform innehåller det bara Rust-ingångspunkten och den nativa halvan av bryggan till plattformen, ingen plattformsapp. Ett plattformsskal bygger appen runt motorn: plattformsprojektet, koden i plattformens språk som motorn anropar (Kotlin, Swift, ArkTS och så vidare), ikoner och andra apptillgångar, paketering, signering och appens releaser.

- [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell) innehåller de officiella skalen: Android i dag, med iOS, HarmonyOS, Nintendo Switch och Linux på ARM planerade.
- Andra appar som bäddar in motorn, till exempel VERA20K-launcherns Android-app, är egna skal och byggs direkt mot det här repot.

Skrivbordsinstallationerna för Windows, macOS och Linux byggs fortfarande här.

## Bygg och kör

<p dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="Senaste körningen av bibliotekstesterna för Linux (startas manuellt)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="Bibliotekstester för Linux" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="Senaste körningen av bibliotekstesterna för Windows (startas manuellt)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="Bibliotekstester för Windows" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/" title="Rader Rust-kod"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-loc.svg" alt="Rader Rust-kod" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#pillars" title="AI-betyg för Rust-kodhälsa"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-health.svg" alt="AI-betyg för Rust-kodhälsa" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#subsystems" title="Teknisk skuld (AI)"><img src="https://yuriplanet.github.io/vera20k/stats/badges/tech-debt.svg" alt="Teknisk skuld (AI)" height="23" align="middle"></a>
</p>

Du behöver:

- **Rust och Git:** [Rust](https://rustup.rs/) 1.97 eller senare, installerad med rustup, och
  [Git](https://git-scm.com/).
- **Byggverktyg:** på Windows Visual Studios C++-byggverktyg, som Rusts installationsprogram
  erbjuder sig att installera; på macOS `xcode-select --install`; på Debian och Ubuntu
  `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`.

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp config.toml.example config.toml
# Redigera config.toml och ange din spelmapp i ra2_dir innan du kör:
cargo run --release --bin vera20k
```

Nu borde spelet starta. Ha så kul med att utveckla och testa det!

## Så arbetar vi

Medverkande bygger och underhåller VERA20K med hjälp av AI-kodningsagenter under mänsklig ledning
och granskning. Vi studerar hur originalspelet beter sig, nyimplementerar kompatibel spelmekanik
och kompatibla filformat i Rust och kontrollerar kompatibiliteten med
[jämförelseverktyg](../../tools/native_oracle.md) och speltester. Agenterna följer
[AGENTS.md](../../AGENTS.md).

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="VERA20K-statistik: rader Rust-kod, AI-kodkvalitet, teknisk skuld och 150-dagarstrender" width="100%"></a>

## Anpassning

Du kan lägga till egna moddar, kartor, musik och mer. De läggs i VERA20K-mappen: installationsmappen
på Windows, `~/Library/Application Support/VERA20k` på macOS och `~/.local/share/VERA20k` på Linux.

VERA20K använder som standard samma spelregler som Yuri's Revenge. Under **Options** kan du
ändra inställningarna för ljud, grafik och kontroller eller slå på VERA-funktioner. Spelet
sparar dina inställningar i `VERA.INI`, med VERA:s egna alternativ i avsnittet `[VERA]`.

- **Moddar:** under **Options → Mods** installerar **Add Mod** en modd som du har laddat ner, och **New Mod** startar en egen. Varje modd får en egen mapp i `Mods`.
- **Kartor:** lägg `.map`-, `.mpr`- eller `.yrm`-filer i `Maps` för att spela dem i Skirmish. Kartor som du laddar ner online sparas där också.
- **Musik:** lägg WAV- eller AUD-filer i `musics` och lägg till en `music.ini` där med `enable=yes` under `[Music]`. Då spelas dina låtar i matcher tillsammans med spelets musik; med `ExclusiveMode=yes` spelas bara dina.
- **HD-grafik:** ett [HD-grafikpaket](../en/hd-art.md) installeras och väljs som en modd. Slå sedan på **HD art** under **Options**.
- **Språk:** en fil `vera20k.<language>.ini` lägger till ett språk eller ändrar spelets texter. Se [översättningsguiden](../../src/i18n/README.md).

Lobbyinställningar, moddar och kartor kan ändra reglerna för en match. Via sina INI-filer kan
moddar och kartor aktivera de funktioner i [Ares](../en/ares.md), [Phobos](../en/phobos.md) och [Kratos](../en/kratos.md)
som VERA20K stöder. En modd kan också aktivera Ares genom att inkludera `ares.mix`. Vissa
Phobos-funktioner finns ännu inte i spelet, eftersom de inte har porterats än.

Vill du skapa en egen modd kan du börja med [moddningsguiden](../en/modding.md).

## Stöd projektet

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="Stöd VERA20K via PayPal" height="23"></a>

Alla mottagna donationer fördelas till
medverkande enligt [TIBTRE:s bidragsregister](https://github.com/YuriPlanet/tibtre-ledger).

Utbetalningar till medverkande:

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## Media

<p>
  <img src="../images/cnc-vietnam.webp" width="64" height="64" align="left" alt="Command &amp; Conquer Vietnam (YouTube)">
  Command &amp; Conquer Vietnam visar upp VERA20K.<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">1 mot 29 AI-motståndare på nivån Brutal på Arctic Circle 30</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="../images/haojun0823.webp" width="64" height="64" align="left" alt="HaoJun0823">
  HaoJun0823 visar upp VERA20K.<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">Red Alert 2 i VERA20K 0.41</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">Nedladdnings- och installationsguide samt vanliga frågor</a><br clear="all">
</p>

## Kartredigerare

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  Skapa kartor för Yuri’s Revenge och provspela dem i VERA20K.<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  <a href="https://play.thaira2.com/fa2/">RA2:YR web map editor</a> av THAI RA2 LOVERS<br>
  Skapa kartor för Yuri’s Revenge i webbläsaren med dina egna spelfiler.<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a> av handama<br>
  Skapa kartor för Yuri’s Revenge i Windows, med många extra verktyg och rättelser.<br clear="all">
</p>

## Tack och juridisk information

Tack till OpenRA, XCC Mixer, ModEnc-wikin, Project Perfect Mod, EA:s GPL-utgåva av källkoden till
Command & Conquer och Red Alert, World-Altering Editor, Final Alert, YRpp, Ares, Phobos och
många andra.

Copyright © 2026 Halvor Nikolai Rusten och VERA20K:s bidragsgivare.
VERA20K är en fristående nyimplementation i Rust byggd för kompatibilitet med originalfilerna
till Red Alert 2: Yuri's Revenge. Projektet distribuerar inte `gamemd.exe` eller andra
originalfiler från Yuri's Revenge. VERA20K:s källkod är licensierad under [GPLv3](../../LICENSE-GPL) med
[ytterligare villkor](../../LEGAL.md#additional-terms) där de gäller (se [LEGAL.md](../../LEGAL.md)).
Projektet innehåller även tredjepartskomponenter med öppen källkod under sina respektive licenser,
inklusive de som anges nedan. VERA20K:s fristående varumärkesgrafik skyddas med alla rättigheter
förbehållna (All Rights Reserved) och licensieras inte under GPLv3, och GPLv3 ger inga varumärkes-
eller profilrättigheter (se [LEGAL.md](../../LEGAL.md#vera20k-branding)).

Du behöver spelfilerna från ditt eget exemplar av Red Alert 2: Yuri's Revenge. Command & Conquer,
Red Alert och Yuri's Revenge är varumärken som tillhör Electronic Arts Inc. Originalspelfilerna förblir
Electronic Arts egendom, och skärmbilderna och appikonen (Red Alert 2:s röda stjärna) visar
spelgrafik som ägs av Electronic Arts. VERA20K har ingen koppling till och stöds inte av
Electronic Arts.

This product includes software developed by the [Ares Contributors](../../LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](../en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](../en/kratos.md#original-project-and-authors).

**Läs [den juridiska informationen](../../LEGAL.md) innan du delar, säljer eller forkar VERA20K.**

## Dokumentation

- [Dokumentationsatlas](https://yuriplanet.github.io/vera20k/atlas/): bläddra bland all dokumentation i webbläsaren efter ämne: spelmekanik, tillägg, bygge, regler, gränssnitt och flerspelarläge.
- [Motorstatistik och Rust-kodhälsa](https://yuriplanet.github.io/vera20k/stats/): kodbasens storlek, 150-dagarstrender samt AI-bedömd Rust-kvalitet och teknisk skuld.
- [WebAssembly-förhandsversion](../en/wasm.md): ett valfritt enspelarbygge som körs i webbläsaren.
- [Moddningsguide](../en/modding.md): vad moddar kan och inte kan göra och hur VERA20K skiljer sig från originalspelet.
- [INI-profiler](../en/ini-roots.md): välja regel-, grafik- och AI-filer.
- [Ares](../en/ares.md), [Phobos](../en/phobos.md), [Kratos](../en/kratos.md), [NPatch](../en/npatch.md) och [VeraX](../en/verax.md): stöd för tilläggen och deras begränsningar.
- [Motoröversikt](../en/index.md): kodens upplägg och hur motorns delar hänger ihop.
- [Utvecklarverktyg](../../tools/README.md): byggen, tester och granskning av spelresurser.
- [Karttester](../../tools/map_observation.md): skriptade scenarier, skärmbilder och observationer av matcher.
- [Jämförelser med originalet](../../tools/native_oracle.md): jämföra beteendet med originalspelet.

Översättning av [README.md](../../README.md); håll den uppdaterad i takt med den engelska versionen.
