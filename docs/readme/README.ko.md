<img src="../images/new-conscirpt-hero-image.png" alt="VERA20K 대표 이미지" width="100%">

<p align="center" dir="ltr">
  <a href="README.vi.md" lang="vi">Tiếng Việt</a> · <a href="README.sv.md" lang="sv">Svenska</a> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a> · <a href="README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="README.de.md" lang="de">Deutsch</a> · <a href="README.ar.md" lang="ar" dir="rtl"><img src="../images/readme-arabic.svg" height="24" align="top" alt="العربية"></a> · <a href="README.es.md" lang="es">Español</a> · <strong>한국어</strong> · <a href="README.ru.md" lang="ru">Русский</a> · <a href="README.th.md" lang="th">ไทย</a> · <a href="README.tr.md" lang="tr">Türkçe</a> · <a href="../../README.md" lang="en">English</a>
</p>
<p align="center" dir="ltr">
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="Discord 참여" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ 그룹 (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="QQ 그룹 (RA20K.com)" height="23" align="middle">
  <a href="https://space.bilibili.com/3747591147752186"><img src="https://img.shields.io/badge/Bilibili-VERA20K-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="Bilibili의 VERA20K" height="23" align="middle"></a>
  <a href="https://space.bilibili.com/24957695"><img src="https://img.shields.io/badge/Bilibili-Rust%E7%BA%A2%E8%AD%A6-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="Bilibili의 Rust红警" height="23" align="middle"></a>
</p>

<!-- Keep all translated READMEs in sync when changing the text below. -->

# VERA20K

VERA20K는 레드얼럿 2: 유리의 복수(Red Alert 2: Yuri's Revenge) 엔진을 Rust로 다시 구현하는 커뮤니티 주도의 오픈 소스 프로젝트입니다. 개발이나 플레이를 시작하려면 게임 사본을 직접 준비해 주세요.

VERA20K는 게이머가 만들고 게이머를 위해 만드는 프로젝트이며, 나아갈 방향을 최종적으로 결정하는 것도 게이머입니다.

<img src="../images/vera20k-screenshots.png" alt="VERA20K 스커미시 설정 화면과 인게임 화면" width="100%">

## 다운로드 및 플레이

1. Steam 또는 EA 앱에서 레드얼럿 2: 유리의 복수를 설치합니다.
2. [릴리스 페이지](https://github.com/YuriPlanet/vera20k/releases)에서 사용하는 운영체제에 맞는 VERA20K를 다운로드합니다.
3. 다운로드한 파일을 실행합니다. 게임을 자동으로 찾아 VERA20K를 전용 폴더에 설치합니다.

문제가 생겼다면 [도움말 페이지](https://vera20k.org/help)를 참고하세요.

64비트 ARM 칩을 쓰는 Android 휴대폰이나 태블릿이라면 v0.4.8부터 [Android 릴리스](https://github.com/YuriPlanet/vera20k-shell/releases)에서 APK를 받을 수 있습니다.

Nintendo Switch를 사용 중이라면 chumenzuoguai가 만든 비공식 [홈브류 포트](https://gitee.com/chumenzuoguai/vera20k-switch/releases)를 확인해 보세요.

HarmonyOS PC를 사용 중이라면 IChuJianI가 만든 비공식 [HRA20K 포트](https://github.com/IChuJianI/HRA20K/releases)를 확인해 보세요.

## 현재 상태

스커미시, LAN, 온라인 대전이 모두 동작하며, VERA20K에는 원작에 없던 대형 명령, 지형 변형, 레드얼럿 2 모드 같은 기능이 이미 포함되어 있습니다. 모드와 맵은 [Wasm 모듈](../en/wasm-modules/guide.md)을 통해 자체 코드를 추가할 수도 있습니다. 캠페인은 아직 완성되지 않았습니다. 앞으로 캠페인을 완성하고, 오래된 PC에서도 대규모 전투가 원활하게 실행되도록 개선하며, 새로운 게임 모드와 기능을 추가할 계획입니다. 버그 수정, 랜덤 맵 생성기 개선, 특히 멀티플레이를 위한 UI 개선도 계획하고 있습니다.

## 기여하기

**환영하는 기여 분야** — 리팩터링, 성능 개선, 경로 탐색, UI/UX, 랜덤 맵 생성기.

기여자는 엔진의 특정 영역을 맡을 수 있으며, VERA20K를 발전시키기 위해 폭넓은 재량으로 변경할 수 있습니다.

메인테이너가 리뷰, 통합, 병합을 도와드립니다. 기여에 대한 공로는 모두 본인에게 귀속됩니다. 기여 약관은 [CONTRIBUTING.md](../../CONTRIBUTING.md)를 참고하세요.

관리자: [Halvor Nikolai Rusten](https://github.com/hrusten), [Randerion(HaoJun0823)](https://github.com/HaoJun0823), [libi](https://github.com/libi), [Norrapat Nimmanee](https://github.com/icharge)

메인테이너: [风雨声](https://github.com/996666925), [Kironix](https://github.com/EncoreAlpha), [zzzzzzzh321](https://github.com/zzzzzzzh321), [八音盒](https://github.com/1372704087), [hathlife](https://github.com/hathlife), [IronShock](https://github.com/IronShock)

토론은 [Discord](https://discord.gg/kmjRUn5m5F)와 QQ 그룹(1097193563)에서 이루어집니다.

## 아키텍처

엔진은 크게 세 부분으로 구성됩니다.

- **시뮬레이션:** 게임플레이의 상태와 로직을 담당합니다.
- **렌더링:** 원작 게임의 아트 리소스를 사용하여 GPU로 지형, 유닛, 건물을 그립니다.
- **애플리케이션:** 입력, 메뉴, 오디오, 플랫폼 통합을 담당하며 각 시스템을 연결합니다.

이러한 분리 구조가 결정론적인 게임플레이를 지원합니다.

화살표는 데이터 흐름을 나타냅니다.

![애플리케이션이 시뮬레이션에 명령을 보내면 시뮬레이션이 월드 상태를 반환하고, 애플리케이션이 렌더링에 그리기 데이터를 보냅니다.](../images/architecture.png)

### 엔진과 플랫폼 셸

이 저장소는 엔진입니다. 각 플랫폼에 대해서는 Rust 진입점과 플랫폼 브리지의 네이티브 쪽 절반만 담고 있으며, 플랫폼 앱은 포함하지 않습니다. 플랫폼 셸은 엔진을 감싸 앱을 만듭니다. 플랫폼 프로젝트, 엔진이 호출하는 플랫폼 언어 코드(Kotlin, Swift, ArkTS 등), 아이콘 같은 앱 리소스, 패키징, 서명, 앱 릴리스가 셸에 속합니다.

- [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell)에는 공식 셸이 있습니다. 지금은 Android이며 iOS, HarmonyOS, Nintendo Switch, ARM Linux가 계획되어 있습니다.
- VERA20K 런처의 Android 앱처럼 엔진을 포함하는 다른 앱은 각자 독립된 셸이며 이 저장소를 바탕으로 직접 빌드합니다.

Windows, macOS, Linux용 데스크톱 설치 파일은 계속 이 저장소에서 빌드합니다.

## 빌드 및 실행

<p dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="최신 Linux 라이브러리 테스트 실행 결과 (수동 실행)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="Linux 라이브러리 테스트" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="최신 Windows 라이브러리 테스트 실행 결과 (수동 실행)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows 라이브러리 테스트" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/" title="Rust 코드 라인 수"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-loc.svg" alt="Rust 코드 라인 수" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#pillars" title="AI Rust 코드 건강 등급"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-health.svg" alt="AI Rust 코드 건강 등급" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#subsystems" title="AI 기술 부채 비율"><img src="https://yuriplanet.github.io/vera20k/stats/badges/tech-debt.svg" alt="AI 기술 부채 비율" height="23" align="middle"></a>
</p>

다음 항목이 필요합니다.

- **Rust와 Git:** rustup으로 설치한 [Rust](https://rustup.rs/) 1.97 이상과 [Git](https://git-scm.com/).
- **빌드 도구:** Windows에서는 Visual Studio C++ 빌드 도구(Rust 설치 프로그램에서 설치할 수 있음), macOS에서는 `xcode-select --install`, Debian 및 Ubuntu에서는 `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`.

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp config.toml.example config.toml
# 실행 전에 config.toml을 편집하여 ra2_dir을 게임 폴더로 설정하세요:
cargo run --release --bin vera20k
```

이제 게임이 시작됩니다. 개발과 테스트를 즐겨보세요!

## 작업 방식

기여자들은 사람의 지휘와 검토 아래 AI 코딩 에이전트의 도움을 받아 VERA20K를 개발하고 유지보수합니다. 원작 게임의 동작을 연구하여 호환되는 게임 메커니즘과 파일 형식을 Rust로 다시 구현하고, [비교 도구](../../tools/native_oracle.md)와 플레이테스트로 호환성을 검증합니다. 에이전트는 [AGENTS.md](../../AGENTS.md)를 따릅니다.

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="VERA20K 저장소 통계: Rust 코드 라인 수, AI 코드 품질, 기술 부채 및 150일 추세" width="100%"></a>

## 사용자 지정

나만의 모드, 맵, 음악 등을 추가할 수 있습니다. 이 파일들은 VERA20K 폴더에 넣습니다. Windows에서는 설치 폴더, macOS에서는 `~/Library/Application Support/VERA20k`, Linux에서는 `~/.local/share/VERA20k`입니다.

VERA20K는 기본적으로 유리의 복수 원작의 규칙을 사용합니다. **옵션**에서 사운드, 그래픽, 조작 설정을 변경하거나 VERA 고유 기능을 켤 수 있습니다. 게임은 설정을 `VERA.INI`에 저장하며, VERA 관련 항목은 `[VERA]` 섹션에 모여 있습니다.

- **모드:** **옵션 → 모드**에서 **모드 추가**로 다운로드한 모드를 설치하고, **새 모드**로 직접 모드를 만들 수 있습니다. 각 모드는 `Mods` 폴더 안에 별도의 폴더를 갖습니다.
- **맵:** `.map`, `.mpr`, `.yrm` 파일을 `Maps`에 넣으면 스커미시에서 플레이할 수 있습니다. 온라인에서 다운로드한 맵도 여기에 저장됩니다.
- **음악:** WAV 또는 AUD 파일을 `musics`에 넣고, 같은 폴더에 `[Music]` 아래 `enable=yes`를 적은 `music.ini`를 추가합니다. 그러면 게임 음악과 함께 대전 중에 곡이 재생되며, `ExclusiveMode=yes`로 설정하면 내 곡만 재생됩니다.
- **HD 그래픽:** [HD 그래픽 팩](../en/hd-art.md)은 모드와 같은 방식으로 설치하고 선택합니다. 그다음 **옵션**에서 **HD 그래픽**을 켭니다.
- **언어:** `vera20k.<language>.ini` 파일로 언어를 추가하거나 게임 문구를 변경할 수 있습니다. [번역 안내](../../src/i18n/README.md)를 참고하세요.

로비 설정, 모드, 맵에 따라 대전 규칙이 달라질 수 있습니다. 모드와 맵은 자체 INI 파일로 VERA20K가 지원하는 [Ares](../en/ares.md), [Phobos](../en/phobos.md), [Kratos](../en/kratos.md) 기능을 활성화할 수 있습니다. 모드에 `ares.mix`를 포함해도 Ares가 활성화됩니다. 일부 Phobos 기능은 아직 이식되지 않아 게임에 포함되어 있지 않습니다.

모드를 만들려면 [모드 제작 가이드](../en/modding.md)부터 시작하세요.

## 후원

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="PayPal로 VERA20K 후원" height="23"></a>

받은 후원금은 모두 [TIBTRE 기여 원장](https://github.com/YuriPlanet/tibtre-ledger)에 따라 기여자에게 분배됩니다.

기여자 후원금 지급 방법:

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## 미디어

<p>
  <img src="../images/cnc-vietnam.webp" width="64" height="64" align="left" alt="Command &amp; Conquer Vietnam (YouTube)">
  VERA20K가 Command &amp; Conquer Vietnam에서 소개되었습니다.<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">Arctic Circle 30에서 1대 29 Brutal AI</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="../images/haojun0823.webp" width="64" height="64" align="left" alt="HaoJun0823">
  VERA20K가 HaoJun0823에서 소개되었습니다.<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">VERA20K 0.41의 Red Alert 2</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">다운로드 및 설치 가이드와 FAQ</a><br clear="all">
</p>

## 맵 편집기

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  유리의 복수 맵을 만들고 VERA20K에서 플레이테스트하세요.<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  THAI RA2 LOVERS의 <a href="https://play.thaira2.com/fa2/">RA2:YR 웹 맵 편집기</a><br>
  브라우저에서 보유한 게임 파일로 유리의 복수 맵을 만드세요.<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  handama의 <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a><br>
  Windows에서 유리의 복수 맵을 만들 수 있으며, 다양한 추가 도구와 수정 사항이 포함되어 있습니다.<br clear="all">
</p>

## 감사의 글 및 법적 사항

OpenRA, XCC Mixer, ModEnc 위키, Project Perfect Mod, EA가 GPL로 공개한 Command & Conquer 및 Red Alert 소스 코드, World-Altering Editor, Final Alert, YRpp, Ares, Phobos를 비롯한 많은 프로젝트와 분들께 감사드립니다.

저작권 © 2026 Halvor Nikolai Rusten 및 VERA20K 기여자.
VERA20K는 정품 레드얼럿 2: 유리의 복수 게임 파일과 호환되도록 만든 독립적인 Rust 재구현 프로젝트입니다. `gamemd.exe`나 기타 정품 유리의 복수 파일은 배포하지 않습니다. VERA20K의 소스 코드는 [GPLv3](../../LICENSE-GPL) 라이선스에 따라 배포되며, 해당하는 경우 [추가 약관](../../LEGAL.md#additional-terms)이 적용됩니다([LEGAL.md](../../LEGAL.md) 참고). 이 프로젝트에는 아래에 명시된 프로젝트를 포함하여 각자의 라이선스가 적용되는 서드파티 오픈 소스 구성 요소도 포함되어 있습니다. VERA20K의 독립 브랜드 아트워크는 All Rights Reserved로 보호되며 GPLv3 라이선스가 적용되지 않고, GPLv3는 상표권이나 브랜드 사용권을 부여하지 않습니다([LEGAL.md](../../LEGAL.md#vera20k-branding) 참고).

플레이어는 직접 유리의 복수 게임 파일을 준비해야 합니다. Command & Conquer, Red Alert 및 Yuri's Revenge는 Electronic Arts Inc.의 상표입니다. 정품 게임 파일의 소유권은 Electronic Arts에 있으며, 스크린샷과 앱 아이콘(Red Alert 2의 붉은 별)에는 Electronic Arts가 소유한 게임 아트가 포함되어 있습니다. VERA20K는 Electronic Arts와 제휴 관계가 아니며 그 승인을 받은 것도 아닙니다.

This product includes software developed by the [Ares Contributors](../../LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](../en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](../en/kratos.md#original-project-and-authors).

**VERA20K를 공유, 판매 또는 포크하기 전에 [법적 고지](../../LEGAL.md)를 읽어보세요.**

## 문서

- [문서 아틀라스](https://yuriplanet.github.io/vera20k/atlas/): 브라우저에서 게임플레이, 확장, 빌드, 규칙, 인터페이스, 멀티플레이어 등 주제별로 모든 문서를 찾아보세요.
- [엔진 통계 및 Rust 코드 건강](https://yuriplanet.github.io/vera20k/stats/): 코드 규모, 150일 추세, AI가 평가한 Rust 코드 품질 및 기술 부채를 확인하세요.
- [WebAssembly 미리보기](../en/wasm.md): 브라우저에서 실행되는 싱글플레이 빌드(선택 사항).
- [모드 제작 가이드](../en/modding.md): 모드로 할 수 있는 일과 없는 일, 그리고 VERA20K가 원작과 어떻게 다른지.
- [INI 프로필](../en/ini-roots.md): 규칙, 아트, AI 파일 선택.
- [Ares](../en/ares.md), [Phobos](../en/phobos.md), [Kratos](../en/kratos.md), [NPatch](../en/npatch.md), [VeraX](../en/verax.md): 확장 기능 지원 범위와 제한 사항.
- [엔진 개요](../en/index.md): 코드 구조와 엔진의 구성 방식.
- [개발자 도구](../../tools/README.md): 빌드, 테스트, 게임 리소스 분석.
- [맵 테스트](../../tools/map_observation.md): 스크립트 시나리오, 스크린샷, 대전 관찰.
- [원작 엔진과의 비교](../../tools/native_oracle.md): 원작 게임과의 동작 비교.

이 문서는 [README.md](../../README.md)를 번역한 것입니다. 영문판에 맞춰 최신 상태로 유지해 주세요.
