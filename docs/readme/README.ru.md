<img src="../images/new-conscirpt-hero-image.png" alt="Заглавное изображение VERA20K" width="100%">

<p align="center" dir="ltr">
  <a href="README.vi.md" lang="vi">Tiếng Việt</a> · <a href="README.sv.md" lang="sv">Svenska</a> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a> · <a href="README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="README.de.md" lang="de">Deutsch</a> · <a href="README.ar.md" lang="ar" dir="rtl"><img src="../images/readme-arabic.svg" height="24" align="top" alt="العربية"></a> · <a href="README.es.md" lang="es">Español</a> · <a href="README.ko.md" lang="ko">한국어</a> · <strong>Русский</strong> · <a href="README.th.md" lang="th">ไทย</a> · <a href="README.tr.md" lang="tr">Türkçe</a> · <a href="../../README.md" lang="en">English</a>
</p>
<p align="center" dir="ltr">
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="Присоединиться к Discord" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ-группа (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ-группа (RA20K.com)" height="23" align="middle">
  <a href="https://space.bilibili.com/3747591147752186"><img src="https://img.shields.io/badge/Bilibili-VERA20K-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="VERA20K на Bilibili" height="23" align="middle"></a>
  <a href="https://space.bilibili.com/24957695"><img src="https://img.shields.io/badge/Bilibili-Rust%E7%BA%A2%E8%AD%A6-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="Rust红警 на Bilibili" height="23" align="middle"></a>
</p>

# VERA20K

VERA20K — открытая реализация движка Red Alert 2: Yuri's Revenge на Rust, которую развивает
сообщество. Чтобы разрабатывать или играть, понадобится собственная копия игры.

VERA20K делают игроки для игроков, и последнее слово в том, куда движется проект, остаётся за
игроками.

<img src="../images/vera20k-screenshots.png" alt="VERA20K: настройки схватки и кадр из игры" width="100%">

## Скачать и играть

1. Установи Red Alert 2: Yuri's Revenge через Steam или приложение EA.
2. Скачай VERA20K для своей системы со [страницы выпусков](https://github.com/YuriPlanet/vera20k/releases).
3. Открой скачанный файл. Он найдёт игру и установит VERA20K в отдельную папку.

Что-то не получается? Загляни на [страницу помощи](https://vera20k.org/ru/help).

Играешь на Android-смартфоне или планшете с 64-битным ARM? Начиная с v0.4.8, APK можно скачать на [странице Android-релизов](https://github.com/YuriPlanet/vera20k-shell/releases).

Играешь на Nintendo Switch? Попробуй неофициальный [homebrew-порт](https://gitee.com/chumenzuoguai/vera20k-switch/releases) от chumenzuoguai.

Играешь на ПК с HarmonyOS? Попробуй неофициальный [порт HRA20K](https://github.com/IChuJianI/HRA20K/releases) от IChuJianI.

## Состояние

Схватки и матчи по локальной сети и через интернет работают, а у VERA20K уже есть возможности, которых не было в оригинале, например приказы построения, деформация местности и режим RA2. Моды и карты также могут добавлять собственный код через [модули Wasm](../en/wasm-modules/guide.md). Кампании пока не готовы. Дальше мы хотим их доделать, добиться, чтобы большие сражения хорошо шли на старых ПК, и добавить новые режимы игры и возможности. Также мы хотим исправить ошибки, улучшить генератор случайных карт и сделать интерфейс удобнее, прежде всего для сетевой игры.

## Как помочь

**PR, которые мы ценим** — рефакторинг, производительность, поиск пути, UI/UX, генератор случайных карт.

Участники могут брать на себя ответственность за отдельные части движка и с большой свободой
вносить изменения, которые двигают VERA20K вперёд.

Мейнтейнеры помогут с ревью, интеграцией и слиянием. Авторство вклада полностью остаётся
за тобой. Условия участия см. в [CONTRIBUTING.md](../../CONTRIBUTING.md).

Администраторы: [Halvor Nikolai Rusten](https://github.com/hrusten), [Randerion(HaoJun0823)](https://github.com/HaoJun0823), [libi](https://github.com/libi), [Norrapat Nimmanee](https://github.com/icharge)

Мейнтейнеры: [风雨声](https://github.com/996666925), [Kironix](https://github.com/EncoreAlpha), [zzzzzzzh321](https://github.com/zzzzzzzh321), [八音盒](https://github.com/1372704087), [hathlife](https://github.com/hathlife), [IronShock](https://github.com/IronShock)

Обсуждение идёт в [Discord](https://discord.gg/kmjRUn5m5F) и в QQ-группе (1097193563).

## Архитектура

Движок состоит из трёх основных частей:

- **Симуляция:** Отвечает за состояние игры и игровую логику.
- **Рендеринг:** Отрисовывает местность, юниты и здания на GPU, используя графику оригинальной игры.
- **Приложение:** Обрабатывает ввод, меню, звук и интеграцию с платформой, связывая системы между собой.

Такое разделение поддерживает детерминированный игровой процесс.

Стрелки показывают поток данных:

![Приложение передаёт команды симуляции и получает состояние мира; данные отрисовки передаются рендерингу.](../images/architecture.ru.png)

### Движок и платформенные оболочки

Этот репозиторий — движок. Для каждой платформы в нём есть только точка входа на Rust и нативная половина моста к платформе, но не само приложение. Платформенная оболочка собирает приложение вокруг движка: проект платформы, код на языке платформы, который вызывает движок (Kotlin, Swift, ArkTS и т. д.), значки и другие ресурсы приложения, упаковку, подпись и релизы приложения.

- В [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell) лежат официальные оболочки: пока Android, в планах iOS, HarmonyOS, Nintendo Switch и Linux на ARM.
- Другие приложения со встроенным движком, например Android-приложение лаунчера VERA20K, — отдельные оболочки, которые собираются напрямую на основе этого репозитория.

Установщики для Windows, macOS и Linux по-прежнему собираются здесь.

## Сборка и запуск

<p dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="Последний запуск тестов библиотеки на Linux (запускаются вручную)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="Тесты библиотеки на Linux" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="Последний запуск тестов библиотеки на Windows (запускаются вручную)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="Тесты библиотеки на Windows" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/" title="Строки кода на Rust"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-loc.svg" alt="Строки кода на Rust" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#pillars" title="ИИ-оценка качества кода Rust"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-health.svg" alt="ИИ-оценка качества кода Rust" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#subsystems" title="Технический долг (ИИ)"><img src="https://yuriplanet.github.io/vera20k/stats/badges/tech-debt.svg" alt="Технический долг (ИИ)" height="23" align="middle"></a>
</p>

Понадобится:

- **Rust и Git:** [Rust](https://rustup.rs/) 1.97 или новее, установленный через rustup, и
  [Git](https://git-scm.com/).
- **Инструменты сборки:** на Windows — C++ Build Tools из Visual Studio, которые предложит
  установить установщик Rust; на macOS — `xcode-select --install`; в Debian и Ubuntu —
  `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`.

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp config.toml.example config.toml
# Перед запуском отредактируй config.toml и укажи папку с игрой в ra2_dir:
cargo run --release --bin vera20k
```

Теперь игра должна запуститься. Удачи в разработке и тестировании!

## Как мы работаем

Участники разрабатывают и поддерживают VERA20K с помощью ИИ-агентов для программирования под
руководством и контролем людей. Мы изучаем, как ведёт себя оригинальная игра, заново реализуем
совместимые механики и форматы файлов на Rust и проверяем совместимость
[инструментами сравнения](../../tools/native_oracle.md) и игровыми тестами. Агенты следуют
[AGENTS.md](../../AGENTS.md).

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="Статистика репозитория VERA20K: строки кода Rust, ИИ-оценка качества, технический долг и динамика за 150 дней" width="100%"></a>

## Настройка

Можно добавлять свои моды, карты, музыку и не только. Их кладут в папку VERA20K: в Windows это
папка установки, в macOS — `~/Library/Application Support/VERA20k`, в Linux — `~/.local/share/VERA20k`.

По умолчанию в VERA20K действуют правила оригинальной Yuri's Revenge. В меню **Options** можно
настроить звук, графику и управление или включить функции VERA. Игра сохраняет настройки в
`VERA.INI`. Параметры самой VERA находятся в разделе `[VERA]`.

- **Моды:** в **Options → Mods** кнопка **Add Mod** устанавливает скачанный мод, а **New Mod** создаёт новый. У каждого мода своя папка в `Mods`.
- **Карты:** положи файлы `.map`, `.mpr` или `.yrm` в `Maps`, чтобы играть на них в схватке. Карты, скачанные онлайн, тоже сохраняются туда.
- **Музыка:** положи файлы WAV или AUD в `musics` и добавь туда `music.ini` с `enable=yes` в разделе `[Music]`. Тогда твои треки будут звучать в матчах вместе с музыкой игры, а с `ExclusiveMode=yes` — только они.
- **HD-графика:** [пакет HD-графики](../en/hd-art.md) устанавливается и выбирается как мод. Затем включи **HD art** в **Options**.
- **Языки:** файл `vera20k.<language>.ini` добавляет язык или меняет тексты игры. Подробнее — в [руководстве по переводу](../../src/i18n/README.md).

Настройки лобби, моды и карты могут менять правила матча. Через свои INI-файлы моды и карты
могут включать поддерживаемые функции [Ares](../en/ares.md), [Phobos](../en/phobos.md) и [Kratos](../en/kratos.md).
Мод также может включить Ares, если в его состав входит `ares.mix`. Некоторые функции
Phobos пока недоступны в игре: их ещё предстоит перенести.

Если хочешь сделать свой мод, начни с [руководства по созданию модов](../en/modding.md).

## Поддержка проекта

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="Поддержать VERA20K через PayPal" height="23"></a>

Все полученные пожертвования
распределяются между участниками проекта согласно
[журналу вкладов TIBTRE](https://github.com/YuriPlanet/tibtre-ledger).

Участники получают выплаты через:

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## Медиа

<p>
  <img src="../images/cnc-vietnam.webp" width="64" height="64" align="left" alt="Command &amp; Conquer Vietnam (YouTube)">
  Канал Command &amp; Conquer Vietnam показал VERA20K.<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">1 против 29 ИИ уровня Brutal на Arctic Circle 30</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="../images/haojun0823.webp" width="64" height="64" align="left" alt="HaoJun0823">
  Канал HaoJun0823 показал VERA20K.<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">Red Alert 2 в VERA20K 0.41</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">Руководство по скачиванию и установке, а также FAQ</a><br clear="all">
</p>

## Редакторы карт

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  Создавайте карты для Yuri’s Revenge и тестируйте их в VERA20K.<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  <a href="https://play.thaira2.com/fa2/">RA2:YR web map editor</a> от THAI RA2 LOVERS<br>
  Создавайте карты для Yuri’s Revenge в браузере с помощью своих файлов игры.<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a> от handama<br>
  Создавайте карты для Yuri’s Revenge в Windows с множеством дополнительных инструментов и исправлений.<br clear="all">
</p>

## Благодарности и правовая информация

Спасибо OpenRA, XCC Mixer, вики ModEnc, Project Perfect Mod, EA за публикацию исходного кода
Command & Conquer и Red Alert под GPL, World-Altering Editor, Final Alert, YRpp, Ares,
Phobos и многим другим.

© 2026 Halvor Nikolai Rusten и участники проекта VERA20K.
VERA20K — независимая реализация на Rust, созданная для совместимости с файлами оригинальной
Red Alert 2: Yuri's Revenge. Проект не распространяет `gamemd.exe` или другие файлы оригинальной
Yuri's Revenge. Исходный код VERA20K распространяется под лицензией [GPLv3](../../LICENSE-GPL) с
[дополнительными условиями](../../LEGAL.md#additional-terms), где они применимы (см. [LEGAL.md](../../LEGAL.md)).
Проект также включает сторонние компоненты с открытым исходным кодом под их собственными
лицензиями, включая указанные ниже. Все права на отдельные фирменные графические материалы VERA20K
защищены (All Rights Reserved), они не распространяются под лицензией GPLv3, а сама GPLv3 не
предоставляет прав на товарные знаки или фирменную символику (см.
[LEGAL.md](../../LEGAL.md#vera20k-branding)).

Для игры нужны файлы из собственной копии Red Alert 2: Yuri's Revenge. Command & Conquer,
Red Alert и Yuri's Revenge — товарные знаки Electronic Arts Inc. Файлы оригинальной игры остаются собственностью
Electronic Arts, а на скриншотах и значке приложения (красной звезде из Red Alert 2) показана
игровая графика, принадлежащая Electronic Arts. VERA20K не связан с Electronic Arts и не одобрен
компанией.

This product includes software developed by the [Ares Contributors](../../LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](../en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](../en/kratos.md#original-project-and-authors).

**Прочитай [юридическое уведомление](../../LEGAL.md), прежде чем распространять, продавать или форкать VERA20K.**

## Документация

- [Атлас документации](https://yuriplanet.github.io/vera20k/atlas/): просматривайте всю документацию в браузере по темам: геймплей, расширения, сборка, правила, интерфейс и сетевая игра.
- [Статистика движка и качество кода Rust](https://yuriplanet.github.io/vera20k/stats/): объём кодовой базы, динамика за 150 дней и ИИ-оценка качества Rust и технического долга.
- [Предварительная версия на WebAssembly](../en/wasm.md): необязательная однопользовательская сборка, которая работает в браузере.
- [Руководство по созданию модов](../en/modding.md): что моды могут и чего не могут и чем VERA20K отличается от оригинальной игры.
- [Профили INI](../en/ini-roots.md): выбор файлов правил, графики и ИИ.
- [Ares](../en/ares.md), [Phobos](../en/phobos.md), [Kratos](../en/kratos.md), [NPatch](../en/npatch.md) и [VeraX](../en/verax.md): поддержка расширений и её ограничения.
- [Обзор движка](../en/index.md): структура кода и то, как части движка работают вместе.
- [Инструменты разработчика](../../tools/README.md): сборки, тесты и изучение игровых ресурсов.
- [Тестирование карт](../../tools/map_observation.md): сценарии на скриптах, скриншоты и наблюдения за матчами.
- [Сравнение с оригиналом](../../tools/native_oracle.md): сравнение поведения с оригинальной игрой.

Перевод [README.md](../../README.md); поддерживайте его в соответствии с английской версией.
