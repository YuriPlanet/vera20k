<img src="../images/new-conscirpt-hero-image.png" alt="الصورة الرئيسية لمشروع VERA20K" width="100%">

<p align="center" dir="ltr">
  <a href="README.vi.md" lang="vi">Tiếng Việt</a> · <a href="README.sv.md" lang="sv">Svenska</a> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a> · <a href="README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="README.de.md" lang="de">Deutsch</a> · <strong lang="ar" dir="rtl"><picture><img src="../images/readme-arabic.svg#current" height="24" align="top" alt="العربية"></picture></strong> · <a href="README.es.md" lang="es">Español</a> · <a href="README.ko.md" lang="ko">한국어</a> · <a href="README.ru.md" lang="ru">Русский</a> · <a href="README.th.md" lang="th">ไทย</a> · <a href="README.tr.md" lang="tr">Türkçe</a> · <a href="../../README.md" lang="en">English</a>
</p>
<p align="center" dir="ltr">
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="انضم إلى Discord" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="مجموعة QQ (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="مجموعة QQ (RA20K.com)" height="23" align="middle">
  <a href="https://space.bilibili.com/3747591147752186"><img src="https://img.shields.io/badge/Bilibili-VERA20K-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="VERA20K على Bilibili" height="23" align="middle"></a>
  <a href="https://space.bilibili.com/24957695"><img src="https://img.shields.io/badge/Bilibili-Rust%E7%BA%A2%E8%AD%A6-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="Rust红警 على Bilibili" height="23" align="middle"></a>
</p>

<div dir="rtl">

# VERA20K

VERA20K هو إعادة تنفيذ مفتوحة المصدر بلغة Rust لمحرك Red Alert 2: Yuri's Revenge، يقودها المجتمع. أحضر نسختك الخاصة من اللعبة للتطوير أو اللعب.

مشروع VERA20K من صنع اللاعبين ومن أجلهم، وللاعبين الكلمة الأخيرة في تحديد مساره.

<img src="../images/vera20k-screenshots.png" alt="شاشة إعداد المناوشات ومشهد من اللعب في VERA20K" width="100%">

## التنزيل واللعب

1. ثبّت Red Alert 2: Yuri's Revenge من Steam أو تطبيق EA.
2. نزّل VERA20K لنظامك من [صفحة الإصدارات](https://github.com/YuriPlanet/vera20k/releases).
3. افتح الملف الذي نزّلته. سيعثر على لعبتك ويثبّت VERA20K في مجلد خاص به.

هل واجهتك مشكلة؟ راجع [صفحة المساعدة](https://vera20k.org/ar/help).

هل تلعب على هاتف أو جهاز لوحي بنظام Android بمعالج ARM ‏64 بت؟ بدءًا من الإصدار v0.4.8، نزّل ملف APK من [صفحة إصدارات Android](https://github.com/YuriPlanet/vera20k-shell/releases).

هل تلعب على Nintendo Switch؟ جرّب [نسخة homebrew غير رسمية](https://gitee.com/chumenzuoguai/vera20k-switch/releases) من chumenzuoguai.

هل تلعب على حاسوب بنظام HarmonyOS؟ جرّب [نسخة HRA20K غير الرسمية](https://github.com/IChuJianI/HRA20K/releases) من IChuJianI.

## الحالة

يعمل طور المناوشات ومباريات الشبكة المحلية والإنترنت، وفي VERA20K بالفعل ميزات لم تكن في اللعبة الأصلية، مثل أوامر التشكيل وتشوّه التضاريس ووضع RA2. ويمكن للتعديلات والخرائط أيضًا إضافة شيفرتها الخاصة عبر [وحدات Wasm](../en/wasm-modules/guide.md). أما الحملات فلم تكتمل بعد. نريد بعد ذلك إكمالها، وجعل المعارك الكبيرة تعمل جيدًا على الأجهزة الأقدم، وإضافة أطوار لعب وميزات جديدة. ونريد أيضًا إصلاح الأخطاء، وتحسين مولّد الخرائط العشوائية، وتطوير الواجهة، خاصةً للعب الجماعي.

## المساهمة

**طلبات الدمج التي نقدّرها** — إعادة هيكلة الكود، تحسين الأداء، إيجاد المسارات، واجهة المستخدم وتجربة الاستخدام، مولّد الخرائط العشوائية.

يمكن للمساهمين تولي مسؤولية أجزاء من المحرك، مع حرية واسعة لإجراء تغييرات تدفع VERA20K إلى الأمام.

سيساعد القائمون على المشروع في المراجعة والتكامل والدمج، وسيُنسب إليك الفضل كاملًا في مساهمتك. راجع [CONTRIBUTING.md](../../CONTRIBUTING.md) لمعرفة شروط المساهمة.

المديرون: [Halvor Nikolai Rusten](https://github.com/hrusten)، [Randerion(HaoJun0823)](https://github.com/HaoJun0823)، [libi](https://github.com/libi)، [Norrapat Nimmanee](https://github.com/icharge)

القائمون على المشروع: [风雨声](https://github.com/996666925)، [Kironix](https://github.com/EncoreAlpha)، [zzzzzzzh321](https://github.com/zzzzzzzh321)، [八音盒](https://github.com/1372704087)، [hathlife](https://github.com/hathlife)، [IronShock](https://github.com/IronShock)

النقاش يجري على [Discord](https://discord.gg/kmjRUn5m5F) وفي مجموعة QQ (1097193563).

## البنية المعمارية

يتكون المحرك من ثلاثة أجزاء رئيسية:

- **المحاكاة:** تتولى إدارة حالة اللعب ومنطقه.
- **التصيير:** يرسم التضاريس والوحدات والمباني على معالج الرسوميات باستخدام رسومات اللعبة الأصلية.
- **التطبيق:** يتولى الإدخال والقوائم والصوت والتكامل مع المنصة، ويربط الأنظمة ببعضها.

يدعم هذا الفصل حتمية اللعب.

توضح الأسهم تدفق البيانات:

![يرسل التطبيق الأوامر إلى المحاكاة التي تعيد حالة العالم، ويرسل بيانات الرسم إلى التصيير.](../images/architecture.ar.png)

### المحرك وأغلفة المنصات

هذا المستودع هو المحرك. لكل منصة يحتوي فقط على نقطة الدخول المكتوبة بلغة Rust والنصف الأصلي (native) من الجسر مع المنصة، ولا يحتوي على تطبيق المنصة. يبني غلاف المنصة التطبيق حول المحرك: مشروع المنصة، والشيفرة بلغة المنصة التي يستدعيها المحرك (Kotlin وSwift وArkTS وغيرها)، والأيقونات وموارد التطبيق الأخرى، والتحزيم، والتوقيع، وإصدارات التطبيق.

- يضم [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell) الأغلفة الرسمية: Android حاليًا، مع خطط لدعم iOS وHarmonyOS وNintendo Switch وLinux على ARM.
- التطبيقات الأخرى التي تضمّن المحرك، مثل تطبيق Android لمشغّل VERA20K، أغلفة مستقلة تُبنى مباشرةً على هذا المستودع.

لا تزال مثبّتات سطح المكتب لأنظمة Windows وmacOS وLinux تُبنى هنا.

## البناء والتشغيل

<p dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="آخر تشغيل لاختبارات المكتبة على Linux (تُشغّل يدويًا)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="اختبارات المكتبة على Linux" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="آخر تشغيل لاختبارات المكتبة على Windows (تُشغّل يدويًا)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="اختبارات المكتبة على Windows" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/" title="عدد أسطر كود Rust"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-loc.svg" alt="عدد أسطر كود Rust" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#pillars" title="تقييم جودة كود Rust بالذكاء الاصطناعي"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-health.svg" alt="تقييم جودة كود Rust بالذكاء الاصطناعي" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#subsystems" title="الدين التقني (بالذكاء الاصطناعي)"><img src="https://yuriplanet.github.io/vera20k/stats/badges/tech-debt.svg" alt="الدين التقني (بالذكاء الاصطناعي)" height="23" align="middle"></a>
</p>

تحتاج إلى:

- **لغة Rust وأداة Git:** [Rust](https://rustup.rs/) 1.97 أو أحدث، مثبتًا عبر rustup، و[Git](https://git-scm.com/).
- **أدوات البناء:** على Windows أدوات بناء C++ من Visual Studio، ويعرض مثبّت Rust تثبيتها؛ وعلى macOS الأمر
  `xcode-select --install`؛ وعلى Debian وUbuntu الأمر `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`.

<div dir="ltr">

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp config.toml.example config.toml
# عدّل config.toml واضبط ra2_dir على مجلد اللعبة قبل التشغيل:
cargo run --release --bin vera20k
```

</div>

يُفترض أن تبدأ اللعبة الآن. استمتع بتطويرها واختبارها!

## كيف نعمل

يبني المساهمون VERA20K ويقومون بصيانته بمساعدة وكلاء برمجة بالذكاء الاصطناعي تحت توجيه بشري ومراجعة بشرية.
ندرس كيفية عمل اللعبة الأصلية، ونعيد تنفيذ الآليات وصيغ الملفات المتوافقة بلغة Rust، ونتحقق من
التوافق باستخدام [أدوات المقارنة](../../tools/native_oracle.md) واختبارات اللعب. يتبع الوكلاء [AGENTS.md](../../AGENTS.md).

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="إحصائيات مستودع VERA20K: عدد أسطر Rust، جودة الكود بالذكاء الاصطناعي، الدين التقني واتجاهات 150 يومًا" width="100%"></a>

## التخصيص

يمكنك إضافة تعديلاتك وخرائطك وموسيقاك وغير ذلك. توضع هذه الملفات في مجلد VERA20K: مجلد التثبيت
على Windows، و`~/Library/Application Support/VERA20k` على macOS، و`~/.local/share/VERA20k` على Linux.

يستخدم VERA20K قواعد لعبة Yuri's Revenge الأصلية افتراضيًا. من قائمة **Options** يمكنك ضبط
الصوت والرسوم وأدوات التحكم أو تفعيل ميزات VERA. تحفظ اللعبة تفضيلاتك في ملف `VERA.INI`،
وتضع الخيارات الخاصة بـ VERA في القسم `[VERA]`.

- **التعديلات:** من **Options → Mods** يثبّت **Add Mod** تعديلًا نزّلته، ويبدأ **New Mod** تعديلًا خاصًا بك. لكل تعديل مجلده الخاص داخل `Mods`.
- **الخرائط:** ضع ملفات `.map` أو `.mpr` أو `.yrm` في `Maps` لتلعبها في المناوشات. وتُحفظ هناك أيضًا الخرائط التي تنزّلها عبر الإنترنت.
- **الموسيقى:** ضع ملفات WAV أو AUD في `musics`، وأضف هناك ملف `music.ini` فيه `enable=yes` تحت `[Music]`. ستُعزف أغانيك في المباريات إلى جانب موسيقى اللعبة، ومع `ExclusiveMode=yes` تُعزف أغانيك وحدها.
- **الرسوم عالية الدقة:** تُثبَّت [حزمة الرسوم عالية الدقة](../en/hd-art.md) وتُختار مثل أي تعديل. ثم فعّل **HD art** من **Options**.
- **اللغات:** يضيف ملف `vera20k.<language>.ini` لغة جديدة أو يغيّر نصوص اللعبة. راجع [دليل الترجمة](../../src/i18n/README.md).

يمكن لإعدادات الردهة والتعديلات والخرائط تغيير قواعد المباراة. ويمكن للتعديلات والخرائط استخدام
ملفات INI لتفعيل ميزات [Ares](../en/ares.md) و[Phobos](../en/phobos.md) و[Kratos](../en/kratos.md) التي يدعمها VERA20K.
كما يمكن للتعديل تفعيل Ares بتضمين ملف `ares.mix`. ولا تزال بعض ميزات Phobos غير متوفرة
في اللعبة لأنها لم تُنقل بعد.

لإنشاء تعديل خاص بك، ابدأ بقراءة [دليل التعديلات](../en/modding.md).

## الدعم

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="ادعم VERA20K عبر PayPal" height="23"></a>

تُوزَّع جميع التبرعات المستلمة على
المساهمين وفقًا [لسجل مساهمات TIBTRE](https://github.com/YuriPlanet/tibtre-ledger).

تُرسل الدفعات إلى المساهمين عبر:

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## إعلام

<p>
  <img src="../images/cnc-vietnam.webp" width="64" height="64" align="right" alt="Command &amp; Conquer Vietnam (YouTube)">
  تسلّط قناة Command &amp; Conquer Vietnam الضوء على VERA20K.<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">1 ضد 29 خصمًا من مستوى Brutal على خريطة Arctic Circle 30</a>&rlm;&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&rlm;&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="../images/haojun0823.webp" width="64" height="64" align="right" alt="HaoJun0823">
  تسلّط قناة HaoJun0823 الضوء على VERA20K.<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">Red Alert 2 في VERA20K 0.41</a>&rlm;&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">دليل التنزيل والتثبيت والأسئلة الشائعة</a><br clear="all">
</p>

## محررات الخرائط

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  أنشئ خرائط Yuri’s Revenge وجرّب اللعب بها في VERA20K.<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  <a href="https://play.thaira2.com/fa2/">RA2:YR web map editor</a> من THAI RA2 LOVERS<br>
  أنشئ خرائط Yuri’s Revenge في متصفحك باستخدام ملفات لعبتك.<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a> من handama<br>
  أنشئ خرائط Yuri’s Revenge على Windows مع أدوات وإصلاحات إضافية كثيرة.<br clear="all">
</p>

## شكر ومعلومات قانونية

نشكر OpenRA وXCC Mixer وويكي ModEnc وProject Perfect Mod، وشركة EA على نشر الكود المصدري
للعبتي Command & Conquer وRed Alert تحت رخصة GPL، وكذلك World-Altering Editor وFinal Alert
وYRpp وAres وPhobos وكثيرين غيرهم.

حقوق النشر © 2026 Halvor Nikolai Rusten والمساهمون في VERA20K.
يُعد VERA20K إعادة تنفيذ مستقلة بلغة Rust صُممت للتوافق مع ملفات النسخة التجارية من
Red Alert 2: Yuri's Revenge. لا يوزّع المشروع ملف `gamemd.exe` أو أي ملفات أخرى من النسخة
التجارية لـ Yuri's Revenge. الكود المصدري الخاص بـ VERA20K مرخّص بموجب [GPLv3](../../LICENSE-GPL) مع
[شروط إضافية](../../LEGAL.md#additional-terms) حيثما تنطبق (راجع [LEGAL.md](../../LEGAL.md)). يضم المشروع
أيضًا مكونات مفتوحة المصدر تابعة لأطراف ثالثة بموجب تراخيصها الخاصة، بما في ذلك المذكورة أدناه.
تخضع الأعمال الفنية المستقلة الخاصة بالهوية البصرية لـ VERA20K لنظام جميع الحقوق محفوظة
(All Rights Reserved) وليست مرخّصة بموجب GPLv3، كما لا يمنح ترخيص GPLv3 أي حقوق للعلامة
التجارية أو الهوية البصرية (راجع [LEGAL.md](../../LEGAL.md#vera20k-branding)).

على اللاعبين توفير ملفات اللعبة من نسختهم الخاصة من Red Alert 2: Yuri's Revenge. تُعد
Command & Conquer وRed Alert وYuri's Revenge علامات تجارية لشركة Electronic Arts Inc. تبقى ملفات النسخة
التجارية للعبة ملكًا لشركة Electronic Arts، وتعرض لقطات الشاشة وأيقونة التطبيق (النجمة الحمراء
من Red Alert 2) رسومات من اللعبة تملكها Electronic Arts. لا يتبع VERA20K شركة Electronic Arts
ولا يحظى بتأييدها.

This product includes software developed by the [Ares Contributors](../../LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](../en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](../en/kratos.md#original-project-and-authors).

**اقرأ [الإشعار القانوني](../../LEGAL.md) قبل أن تشارك VERA20K أو تبيعه أو تنشئ نسخة متفرعة منه.**

## التوثيق

- [أطلس التوثيق](https://yuriplanet.github.io/vera20k/atlas/): تصفح جميع الوثائق في المتصفح حسب الموضوع: طريقة اللعب، الإضافات، البناء، القواعد، الواجهة واللعب الجماعي.
- [إحصائيات المحرك وجودة كود Rust](https://yuriplanet.github.io/vera20k/stats/): حجم الشيفرة البرمجية، اتجاهات آخر 150 يومًا، وتقييم جودة كود Rust والدين التقني بالذكاء الاصطناعي.
- [معاينة WebAssembly](../en/wasm.md): بنية اختيارية للعب الفردي تعمل في المتصفح.
- [دليل التعديلات](../en/modding.md): ما تستطيع التعديلات فعله وما لا تستطيعه، وكيف يختلف VERA20K عن اللعبة الأصلية.
- [ملفات تعريف INI](../en/ini-roots.md): اختيار ملفات القواعد والرسوم والذكاء الاصطناعي.
- [Ares](../en/ares.md) و[Phobos](../en/phobos.md) و[Kratos](../en/kratos.md) و[NPatch](../en/npatch.md) و[VeraX](../en/verax.md): دعم الإضافات وحدوده.
- [نظرة عامة على المحرك](../en/index.md): تنظيم الشيفرة وكيف تترابط أجزاء المحرك.
- [أدوات المطورين](../../tools/README.md): البناء والاختبارات وفحص موارد اللعبة.
- [اختبار الخرائط](../../tools/map_observation.md): سيناريوهات مبرمجة ولقطات شاشة وملاحظات عن المباريات.
- [المقارنة مع الأصل](../../tools/native_oracle.md): مقارنة السلوك مع اللعبة الأصلية.

ترجمة لـ [README.md](../../README.md)؛ يُرجى تحديثها مع النسخة الإنجليزية.

</div>
