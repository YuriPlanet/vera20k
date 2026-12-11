<img src="../images/new-conscirpt-hero-image.png" alt="ภาพหน้าปก VERA20K" width="100%">

<p align="center" dir="ltr">
  <a href="README.vi.md" lang="vi">Tiếng Việt</a> · <a href="README.sv.md" lang="sv">Svenska</a> · <a href="README.zh-CN.md" lang="zh-CN">简体中文</a> · <a href="README.zh-TW.md" lang="zh-TW">繁體中文</a> · <a href="README.de.md" lang="de">Deutsch</a> · <a href="README.ar.md" lang="ar" dir="rtl"><img src="../images/readme-arabic.svg" height="24" align="top" alt="العربية"></a> · <a href="README.es.md" lang="es">Español</a> · <a href="README.ko.md" lang="ko">한국어</a> · <a href="README.ru.md" lang="ru">Русский</a> · <strong>ไทย</strong> · <a href="README.tr.md" lang="tr">Türkçe</a> · <a href="../../README.md" lang="en">English</a>
</p>
<p align="center" dir="ltr">
  <a href="https://discord.gg/kmjRUn5m5F"><img src="https://img.shields.io/badge/dynamic/xml?url=https://badgen.net/discord/online-members/kmjRUn5m5F&amp;query=substring-after%28/%2A/%40aria-label%2C%20%27%3A%20%27%29&amp;label=VERA20K%20Discord&amp;style=flat&amp;color=5865F2&amp;logo=discord&amp;logoColor=white&amp;cacheSeconds=3600" alt="เข้าร่วม Discord" height="23" align="middle"></a>
  <img src="https://img.shields.io/badge/VERA20K_QQ-1097193563-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="กลุ่ม QQ (VERA20K)" height="23" align="middle">
  <img src="https://img.shields.io/badge/RA20K.com_QQ-319832195-1EBAFC?style=flat&amp;logo=qq&amp;logoColor=white" alt="กลุ่ม QQ (RA20K.com)" height="23" align="middle">
  <a href="https://space.bilibili.com/3747591147752186"><img src="https://img.shields.io/badge/Bilibili-VERA20K-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="VERA20K บน Bilibili" height="23" align="middle"></a>
  <a href="https://space.bilibili.com/24957695"><img src="https://img.shields.io/badge/Bilibili-Rust%E7%BA%A2%E8%AD%A6-FB7299?style=flat&amp;labelColor=FB7299&amp;logo=bilibili&amp;logoColor=white" alt="Rust红警 บน Bilibili" height="23" align="middle"></a>
</p>

# VERA20K

VERA20K คือโครงการโอเพนซอร์สที่ขับเคลื่อนโดยชุมชนเพื่อสร้างเอนจินของ Red Alert 2: Yuri's Revenge ขึ้นใหม่ด้วยภาษา Rust
หากต้องการพัฒนาหรือเล่น คุณต้องมีสำเนาเกมของตัวเอง

VERA20K สร้างโดยเกมเมอร์ เพื่อเกมเมอร์ และเกมเมอร์คือผู้ตัดสินใจขั้นสุดท้ายว่าโครงการจะไปในทิศทางใด

<img src="../images/vera20k-screenshots.png" alt="หน้าตั้งค่าการต่อสู้และภาพขณะเล่น VERA20K" width="100%">

## ดาวน์โหลดและเล่น

1. ติดตั้ง Red Alert 2: Yuri's Revenge จาก Steam หรือแอป EA
2. ดาวน์โหลด VERA20K สำหรับระบบของคุณจาก[หน้ารุ่นที่เผยแพร่](https://github.com/YuriPlanet/vera20k/releases)
3. เปิดไฟล์ที่ดาวน์โหลดมา ระบบจะค้นหาเกมของคุณและติดตั้ง VERA20K ในโฟลเดอร์ของตัวเอง

ติดปัญหาอยู่ใช่ไหม ดูที่[หน้าช่วยเหลือ](https://vera20k.org/th/help)

เล่นบนมือถือหรือแท็บเล็ต Android ที่ใช้ชิป ARM 64 บิตใช่ไหม ตั้งแต่ v0.4.8 ดาวน์โหลด APK ได้จาก[หน้ารีลีส Android](https://github.com/YuriPlanet/vera20k-shell/releases)

เล่นบน Nintendo Switch ใช่ไหม ลองเล่น[เวอร์ชัน homebrew ที่ไม่เป็นทางการ](https://gitee.com/chumenzuoguai/vera20k-switch/releases)ของ chumenzuoguai

เล่นบนคอมพิวเตอร์ HarmonyOS ใช่ไหม ลองเล่น[เวอร์ชัน HRA20K ที่ไม่เป็นทางการ](https://github.com/IChuJianI/HRA20K/releases)ของ IChuJianI

## สถานะ

โหมด Skirmish และการเล่นผ่าน LAN หรือออนไลน์เล่นได้แล้ว และตอนนี้ VERA20K มีฟีเจอร์ที่เกมต้นฉบับไม่เคยมี เช่น คำสั่งจัดแถว การเปลี่ยนรูปภูมิประเทศ และโหมด RA2 ม็อดและแผนที่ยังใช้ [โมดูล Wasm](../en/wasm-modules/guide.md) เพิ่มโค้ดของตัวเองได้ด้วย แคมเปญยังไม่เสร็จ ต่อไปเราอยากทำแคมเปญให้เสร็จ ทำให้การรบขนาดใหญ่ลื่นไหลบนพีซีรุ่นเก่า และเพิ่มโหมดเกมและฟีเจอร์ใหม่ ๆ นอกจากนี้เรายังอยากแก้บั๊ก ปรับปรุงตัวสร้างแผนที่สุ่ม และทำ UI ให้ดีขึ้น โดยเฉพาะสำหรับการเล่นหลายคน

## ร่วมพัฒนา

**PR ที่เราให้ความสำคัญ** — การปรับโครงสร้างโค้ด, ประสิทธิภาพ, การหาเส้นทาง, UI/UX, เครื่องมือสร้างแผนที่แบบสุ่ม

ผู้ร่วมพัฒนาสามารถรับผิดชอบส่วนต่าง ๆ ของเอนจินได้ โดยมีอิสระอย่างมากในการเปลี่ยนแปลงที่ช่วยผลักดัน VERA20K ไปข้างหน้า

ผู้ดูแลโครงการจะช่วยในการรีวิว การผสานรวม และการเมิร์จ คุณจะได้รับเครดิตเต็มที่สำหรับผลงานของคุณ ดูเงื่อนไขการร่วมพัฒนาได้ที่ [CONTRIBUTING.md](../../CONTRIBUTING.md)

ผู้ดูแลระบบ: [Halvor Nikolai Rusten](https://github.com/hrusten), [Randerion(HaoJun0823)](https://github.com/HaoJun0823), [libi](https://github.com/libi), [Norrapat Nimmanee](https://github.com/icharge)

ผู้ดูแลโครงการ: [风雨声](https://github.com/996666925), [Kironix](https://github.com/EncoreAlpha), [zzzzzzzh321](https://github.com/zzzzzzzh321), [八音盒](https://github.com/1372704087), [hathlife](https://github.com/hathlife), [IronShock](https://github.com/IronShock)

การพูดคุยอยู่ใน [Discord](https://discord.gg/kmjRUn5m5F) และในกลุ่ม QQ (1097193563)

## สถาปัตยกรรม

เอนจินแบ่งเป็นสามส่วนหลัก:

- **การจำลอง:** ดูแลสถานะและตรรกะของเกม
- **การเรนเดอร์:** ใช้ GPU วาดภูมิประเทศ ยูนิต และสิ่งปลูกสร้างด้วยภาพจากเกมต้นฉบับ
- **แอปพลิเคชัน:** จัดการอินพุต เมนู เสียง และการทำงานร่วมกับแพลตฟอร์ม พร้อมเชื่อมระบบต่าง ๆ เข้าด้วยกัน

การแยกส่วนนี้ช่วยให้ผลการจำลองเกมคงที่เมื่อเริ่มจากสถานะและอินพุตเดียวกัน

ลูกศรแสดงการไหลของข้อมูล:

![แอปพลิเคชันส่งคำสั่งไปยังการจำลองและรับสถานะของโลกกลับมา แล้วส่งข้อมูลการวาดไปยังการเรนเดอร์](../images/architecture.th.png)

### เอนจินและเชลล์ของแพลตฟอร์ม

คลังโค้ดนี้คือเอนจิน สำหรับแต่ละแพลตฟอร์มจะมีเพียงจุดเริ่มต้นที่เขียนด้วย Rust และฝั่งเนทีฟของสะพานเชื่อมกับแพลตฟอร์ม ไม่มีแอปของแพลตฟอร์ม เชลล์ของแพลตฟอร์มทำหน้าที่สร้างแอปครอบเอนจิน ได้แก่ โปรเจกต์ของแพลตฟอร์ม โค้ดภาษาของแพลตฟอร์มที่เอนจินเรียกใช้ (Kotlin, Swift, ArkTS ฯลฯ) ไอคอนและทรัพยากรอื่นของแอป การแพ็กเกจ การเซ็นชื่อ และการออกรีลีสของแอป

- [vera20k-shell](https://github.com/YuriPlanet/vera20k-shell) เก็บเชลล์อย่างเป็นทางการ ตอนนี้มี Android และมีแผนสำหรับ iOS, HarmonyOS, Nintendo Switch และ Linux บน ARM
- แอปอื่นที่ฝังเอนจิน เช่น แอป Android ของตัวเปิดเกม VERA20K เป็นเชลล์ของตัวเองและบิลด์จากคลังโค้ดนี้โดยตรง

ตัวติดตั้งเดสก์ท็อปสำหรับ Windows, macOS และ Linux ยังคงบิลด์ที่นี่

## บิลด์และรัน

<p dir="ltr">
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml?query=branch%3Amain" title="การทดสอบไลบรารีบน Linux ครั้งล่าสุด (สั่งรันด้วยตนเอง)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/linux.yml/badge.svg?branch=main" alt="การทดสอบไลบรารีบน Linux" height="23" align="middle"></a>
  <a href="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml?query=branch%3Amain" title="การทดสอบไลบรารีบน Windows ครั้งล่าสุด (สั่งรันด้วยตนเอง)"><img src="https://github.com/YuriPlanet/vera20k/actions/workflows/windows.yml/badge.svg?branch=main" alt="การทดสอบไลบรารีบน Windows" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/" title="จำนวนบรรทัดโค้ด Rust"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-loc.svg" alt="จำนวนบรรทัดโค้ด Rust" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#pillars" title="เกรดสุขภาพโค้ด Rust โดย AI"><img src="https://yuriplanet.github.io/vera20k/stats/badges/rust-health.svg" alt="เกรดสุขภาพโค้ด Rust โดย AI" height="23" align="middle"></a>
  <a href="https://yuriplanet.github.io/vera20k/stats/#subsystems" title="หนี้ทางเทคนิคโดย AI"><img src="https://yuriplanet.github.io/vera20k/stats/badges/tech-debt.svg" alt="หนี้ทางเทคนิคโดย AI" height="23" align="middle"></a>
</p>

สิ่งที่ต้องมี:

- **Rust และ Git:** [Rust](https://rustup.rs/) 1.97 หรือใหม่กว่า ที่ติดตั้งผ่าน rustup และ [Git](https://git-scm.com/)
- **เครื่องมือบิลด์:** บน Windows ใช้ C++ build tools ของ Visual Studio ซึ่งตัวติดตั้ง Rust จะเสนอให้ติดตั้ง
  บน macOS รัน `xcode-select --install` บน Debian และ Ubuntu รัน `sudo apt install build-essential libasound2-dev libxkbcommon-x11-0 pkg-config`

```sh
git clone https://github.com/YuriPlanet/vera20k.git
cd vera20k
cp config.toml.example config.toml
# ก่อนรัน ให้แก้ไข config.toml และตั้งค่า ra2_dir เป็นโฟลเดอร์เกมของคุณ:
cargo run --release --bin vera20k
```

ตอนนี้เกมน่าจะเปิดขึ้นมาแล้ว ขอให้สนุกกับการพัฒนาและทดสอบเกม!

## วิธีทำงานของเรา

ผู้ร่วมพัฒนาสร้างและดูแล VERA20K โดยอาศัยเอเจนต์เขียนโค้ด AI ภายใต้การกำกับดูแลและการตรวจสอบของมนุษย์
เราศึกษาการทำงานของเกมต้นฉบับ สร้างกลไกและรูปแบบไฟล์ที่เข้ากันได้ขึ้นใหม่ในภาษา Rust และตรวจสอบความเข้ากันได้ด้วย[เครื่องมือเปรียบเทียบ](../../tools/native_oracle.md)และการทดลองเล่น
เอเจนต์ทำตาม [AGENTS.md](../../AGENTS.md)

<a href="https://yuriplanet.github.io/vera20k/stats/"><img src="https://yuriplanet.github.io/vera20k/stats/repo-stats.svg" alt="สถิติคลังโค้ด VERA20K: จำนวนบรรทัด Rust คุณภาพโค้ดโดย AI หนี้ทางเทคนิค และแนวโน้ม 150 วัน" width="100%"></a>

## การปรับแต่ง

คุณเพิ่มม็อด แผนที่ เพลง และอื่น ๆ ของคุณเองได้ โดยวางไว้ในโฟลเดอร์ VERA20K ซึ่งบน Windows คือโฟลเดอร์ที่ติดตั้งเกม บน macOS คือ `~/Library/Application Support/VERA20k` และบน Linux คือ `~/.local/share/VERA20k`

VERA20K ใช้กติกาของ Yuri's Revenge ภาคต้นฉบับเป็นค่าเริ่มต้น คุณปรับเสียง กราฟิก และการควบคุม หรือเปิดฟีเจอร์ของ VERA ได้ในเมนู **Options** เกมจะบันทึกการตั้งค่าไว้ใน `VERA.INI` โดยเก็บตัวเลือกเฉพาะของ VERA ไว้ในส่วน `[VERA]`

- **ม็อด:** ใน **Options → Mods** ปุ่ม **Add Mod** จะติดตั้งม็อดที่คุณดาวน์โหลดมา และ **New Mod** จะเริ่มม็อดของคุณเอง ม็อดแต่ละตัวมีโฟลเดอร์ของตัวเองใน `Mods`
- **แผนที่:** วางไฟล์ `.map` `.mpr` หรือ `.yrm` ไว้ใน `Maps` เพื่อเล่นในโหมด Skirmish แผนที่ที่ดาวน์โหลดจากออนไลน์ก็จะถูกบันทึกไว้ที่นั่นด้วย
- **เพลง:** วางไฟล์ WAV หรือ AUD ไว้ใน `musics` แล้วเพิ่มไฟล์ `music.ini` ไว้ในโฟลเดอร์นั้น โดยใส่ `enable=yes` ใต้ `[Music]` เพลงของคุณจะเล่นในแมตช์ร่วมกับเพลงของเกม ถ้าตั้ง `ExclusiveMode=yes` จะเล่นเฉพาะเพลงของคุณ
- **ภาพ HD:** [แพ็กภาพ HD](../en/hd-art.md) ติดตั้งและเลือกใช้แบบเดียวกับม็อด จากนั้นเปิด **HD art** ใน **Options**
- **ภาษา:** ไฟล์ `vera20k.<language>.ini` ใช้เพิ่มภาษาหรือเปลี่ยนข้อความในเกม ดู[คู่มือการแปล](../../src/i18n/README.md)

การตั้งค่าล็อบบี้ ม็อด และแผนที่สามารถเปลี่ยนกติกาของแต่ละแมตช์ได้ ม็อดและแผนที่เปิดใช้ฟีเจอร์ของ [Ares](../en/ares.md), [Phobos](../en/phobos.md) และ [Kratos](../en/kratos.md) ที่ VERA20K รองรับได้ผ่านไฟล์ INI ม็อดยังเปิดใช้ Ares ได้โดยใส่ไฟล์ `ares.mix` มาด้วย ฟีเจอร์บางอย่างของ Phobos ยังไม่มีในเกม เพราะยังไม่ได้พอร์ต

ถ้าอยากสร้างม็อดเอง เริ่มได้จาก[คู่มือการทำม็อด](../en/modding.md)

## สนับสนุนโครงการ

<a href="https://paypal.me/vera20k"><img src="https://img.shields.io/badge/Donate_via_PayPal-FFC439?style=flat&amp;logo=paypal&amp;logoColor=003087" alt="สนับสนุน VERA20K ผ่าน PayPal" height="23"></a>

เงินบริจาคทั้งหมดที่ได้รับจะจัดสรรให้
ผู้มีส่วนร่วมตาม[บัญชีบันทึกผลงาน TIBTRE](https://github.com/YuriPlanet/tibtre-ledger)

ผู้มีส่วนร่วมรับเงินได้ผ่าน:

<p><img src="https://img.shields.io/badge/PayPal-003087?style=flat&amp;logo=paypal&amp;logoColor=white" alt="PayPal" height="23"> <img src="https://img.shields.io/badge/China_UnionPay-E21836?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9Ii02IC02IDI2OCAxNzIiPjxwYXRoIGQ9Ik01MC4wNDE2MzEsMC4wMDA2Njc1NjMzMDUgTDExMy44MjAyMTEsMC4wMDA2Njc1NjMzMDUgQzEyMi43MjMxMjcsMC4wMDA2Njc1NjMzMDUgMTI4LjI2MDQzOCw3LjI1NzMxMzQ1IDEyNi4xODM1NTgsMTYuMTg5NzY1NyBMOTYuNDkwMDcxNSwxNDMuNjc1NDE2IEM5NC4zOTQ1MzY1LDE1Mi41NzY3NzcgODUuNDgwNzM5LDE1OS44Mzk2NDEgNzYuNTcxNjA1LDE1OS44Mzk2NDEgTDEyLjc5OTI0MzMsMTU5LjgzOTY0MSBDMy45MDg3NjQsMTU5LjgzOTY0MSAtMS42NDA5ODQ0NCwxNTIuNTc2Nzc3IDAuNDM1ODk2MjA4LDE0My42NzU0MTYgTDMwLjE0MTgxODYsMTYuMTg5NzY1NyBDMzIuMjE4Njk5Myw3LjI1NzMxMzQ1IDQxLjEyNzgzMzMsMC4wMDA2Njc1NjMzMDUgNTAuMDQxNjMxLDAuMDAwNjY3NTYzMzA1IiBmaWxsPSIjRTIxODM2IiBzdHJva2U9IiNmZmYiIHN0cm9rZS13aWR0aD0iOCIgc3Ryb2tlLWxpbmVqb2luPSJyb3VuZCIvPjxwYXRoIGQ9Ik0xMDguNTEzMjgzLDAuMDAwNjY3NTYzMzA1IEwxODEuODU3MDE4LDAuMDAwNjY3NTYzMzA1IEMxOTAuNzU4Mzc4LDAuMDAwNjY3NTYzMzA1IDE4Ni43NDQ1MjcsNy4yNTczMTM0NSAxODQuNjUwNTQ2LDE2LjE4OTc2NTcgTDE1NC45NjE3MjQsMTQzLjY3NTQxNiBDMTUyLjg3ODYyNSwxNTIuNTc2Nzc3IDE1My41Mjg0MjcsMTU5LjgzOTY0MSAxNDQuNjA4NDExLDE1OS44Mzk2NDEgTDcxLjI2NDY3NzUsMTU5LjgzOTY0MSBDNjIuMzQ0NjYxNSwxNTkuODM5NjQxIDU2LjgyNDQ0OTUsMTUyLjU3Njc3NyA1OC45MTk5ODUsMTQzLjY3NTQxNiBMODguNjA3MjUyNSwxNi4xODk3NjU3IEM5MC43MTUyMjQsNy4yNTczMTM0NSA5OS42MDU3MDM1LDAuMDAwNjY3NTYzMzA1IDEwOC41MTMyODMsMC4wMDA2Njc1NjMzMDUiIGZpbGw9IiMwMDQ0N0MiIHN0cm9rZT0iI2ZmZiIgc3Ryb2tlLXdpZHRoPSI4IiBzdHJva2UtbGluZWpvaW49InJvdW5kIi8%2BPHBhdGggZD0iTTE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSBMMjQyLjcyNjQwOSwwLjAwMDY2NzU2MzMwNSBDMjUxLjY0MTc2MiwwLjAwMDY2NzU2MzMwNSAyNTcuMTc5MDc0LDcuMjU3MzEzNDUgMjU1LjA4NTA5MywxNi4xODk3NjU3IEwyMjUuMzk2MjcxLDE0My42NzU0MTYgQzIyMy4zMDA3MzYsMTUyLjU3Njc3NyAyMTQuMzgwNzE5LDE1OS44Mzk2NDEgMjA1LjQ2NjkyMiwxNTkuODM5NjQxIEwxNDEuNzE3ODc5LDE1OS44Mzk2NDEgQzEzMi43OTc4NjMsMTU5LjgzOTY0MSAxMjcuMjY1MjE1LDE1Mi41NzY3NzcgMTI5LjM1NDUzMiwxNDMuNjc1NDE2IEwxNTkuMDQ4MDE3LDE2LjE4OTc2NTcgQzE2MS4xMjQ4OTksNy4yNTczMTM0NSAxNzAuMDI3ODE0LDAuMDAwNjY3NTYzMzA1IDE3OC45NDc4MywwLjAwMDY2NzU2MzMwNSIgZmlsbD0iIzAwN0I4NCIgc3Ryb2tlPSIjZmZmIiBzdHJva2Utd2lkdGg9IjgiIHN0cm9rZS1saW5lam9pbj0icm91bmQiLz48L3N2Zz4%3D" alt="China UnionPay" height="23"> <img src="https://img.shields.io/badge/Alipay-1677FF?style=flat&amp;logo=alipay&amp;logoColor=white" alt="Alipay" height="23"> <img src="https://img.shields.io/badge/Vipps-FF5B24?style=flat&amp;logo=data:image/svg%2Bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjQzLjUgMjEuNSAyNyAyNyI%2BPHBhdGggZD0iTTU3LjMsNDAuNmMzLjcsMCw1LjgtMS44LDcuOC00LjRjMS4xLTEuNCwyLjUtMS43LDMuNS0wLjlzMS4xLDIuMywwLDMuN2MtMi45LDMuOC02LjYsNi4xLTExLjMsNi4xIGMtNS4xLDAtOS42LTIuOC0xMi43LTcuN2MtMC45LTEuMy0wLjctMi43LDAuMy0zLjRzMi41LTAuNCwzLjQsMUM1MC41LDM4LjMsNTMuNSw0MC42LDU3LjMsNDAuNnogTTY0LjIsMjguM2MwLDEuOC0xLjQsMy0zLDMgcy0zLTEuMi0zLTNzMS40LTMsMy0zQzYyLjgsMjUuMyw2NC4yLDI2LjYsNjQuMiwyOC4zeiIgZmlsbD0iI2ZmZiIvPjwvc3ZnPg%3D%3D" alt="Vipps" height="23"> <img src="https://img.shields.io/badge/SEPA-2D4B9A?style=flat&amp;logo=sepa&amp;logoColor=white" alt="SEPA" height="23"> <img src="https://img.shields.io/badge/Bitcoin-F7931A?style=flat&amp;logo=bitcoin&amp;logoColor=white" alt="Bitcoin" height="23"></p>

## สื่อ

<p>
  <img src="../images/cnc-vietnam.webp" width="64" height="64" align="left" alt="Command &amp; Conquer Vietnam (YouTube)">
  ช่อง Command &amp; Conquer Vietnam นำเสนอ VERA20K<br>
  <a href="https://www.youtube.com/watch?v=njpQRCTZ_MY">1 ปะทะ AI ระดับ Brutal 29 ฝ่ายบน Arctic Circle 30</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=7r_z_7w0InA&amp;t=1440s">Survival Fortress 5.0</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=wHDX_ixacF0&amp;t=329s">FlyingZ Elite Survival Map</a><br clear="all">
</p>

<p>
  <img src="../images/haojun0823.webp" width="64" height="64" align="left" alt="HaoJun0823">
  ช่อง HaoJun0823 นำเสนอ VERA20K<br>
  <a href="https://www.youtube.com/watch?v=ucz-EiMeW88">Red Alert 2 ใน VERA20K 0.41</a>&nbsp;·
  <a href="https://www.youtube.com/watch?v=VSY0hmheC1Y">คู่มือการดาวน์โหลดและติดตั้ง พร้อมคำถามที่พบบ่อย</a><br clear="all">
</p>

## เครื่องมือแก้ไขแผนที่

<p>
  <a href="https://github.com/996666925/ra2-map-editor"><img src="https://ra2.diy/favicon.svg" width="64" height="64" align="left" alt="YR Map Editor"></a>
  <a href="https://github.com/996666925/ra2-map-editor">YR Map Editor</a><br>
  สร้างแผนที่สำหรับ Yuri’s Revenge แล้วทดลองเล่นใน VERA20K<br clear="all">
</p>

<p>
  <a href="https://play.thaira2.com/fa2/"><img src="https://play.thaira2.com/fa2/assets/fa2/logo.png" width="64" height="64" align="left" alt="RA2:YR web map editor"></a>
  <a href="https://play.thaira2.com/fa2/">RA2:YR web map editor</a> โดย THAI RA2 LOVERS<br>
  สร้างแผนที่สำหรับ Yuri’s Revenge ในเบราว์เซอร์ด้วยไฟล์เกมของคุณเอง<br clear="all">
</p>

<p>
  <a href="https://github.com/handama/FA2sp/releases"><img src="https://avatars.githubusercontent.com/u/55939089?s=128" width="64" height="64" align="left" alt="handama"></a>
  <a href="https://github.com/handama/FA2sp/releases">FA2sp HDM Edition</a> โดย handama<br>
  สร้างแผนที่สำหรับ Yuri’s Revenge บน Windows พร้อมเครื่องมือเสริมและการแก้ไขบั๊กมากมาย<br clear="all">
</p>

## เครดิตและข้อกฎหมาย

ขอบคุณ OpenRA, XCC Mixer, วิกิ ModEnc, Project Perfect Mod, EA ที่เผยแพร่ซอร์สโค้ดของ
Command & Conquer และ Red Alert ภายใต้ GPL, World-Altering Editor, Final Alert, YRpp, Ares, Phobos
และอีกหลายโครงการ

ลิขสิทธิ์ © 2026 Halvor Nikolai Rusten และผู้ร่วมพัฒนา VERA20K
VERA20K เป็นการสร้างเอนจินขึ้นใหม่อย่างอิสระด้วยภาษา Rust เพื่อให้ทำงานร่วมกับไฟล์เกมฉบับวางจำหน่ายของ Red Alert 2: Yuri's Revenge ได้
โครงการไม่ได้แจกจ่าย `gamemd.exe` หรือไฟล์เกมฉบับวางจำหน่ายอื่น ๆ ของ Yuri's Revenge ซอร์สโค้ดของ VERA20K เผยแพร่ภายใต้สัญญาอนุญาต [GPLv3](../../LICENSE-GPL) พร้อม[ข้อกำหนดเพิ่มเติม](../../LEGAL.md#additional-terms) ในส่วนที่มีผลบังคับใช้ (ดู [LEGAL.md](../../LEGAL.md)) นอกจากนี้ โครงการยังมีองค์ประกอบโอเพนซอร์สของบุคคลที่สามภายใต้สัญญาอนุญาตของแต่ละโครงการ รวมถึงที่ระบุเครดิตไว้ด้านล่าง งานภาพแบรนด์แบบแยกไฟล์ของ VERA20K สงวนลิขสิทธิ์ทั้งหมด (All Rights Reserved) และไม่ได้เผยแพร่ภายใต้สัญญาอนุญาต GPLv3 ทั้งนี้ GPLv3 ไม่ได้ให้สิทธิ์ใด ๆ ในเครื่องหมายการค้าหรืออัตลักษณ์แบรนด์ (ดู [LEGAL.md](../../LEGAL.md#vera20k-branding))

ผู้เล่นต้องใช้ไฟล์เกมจาก Red Alert 2: Yuri's Revenge ฉบับที่ตนเป็นเจ้าของ Command & Conquer, Red Alert และ Yuri's Revenge เป็นเครื่องหมายการค้าของ Electronic Arts Inc.
ไฟล์เกมฉบับวางจำหน่ายยังคงเป็นทรัพย์สินของ Electronic Arts และภาพหน้าจอรวมถึงไอคอนแอป (ดาวแดงของ Red Alert 2) แสดงงานภาพจากเกมที่เป็นของ Electronic Arts
VERA20K ไม่มีความเกี่ยวข้องกับ Electronic Arts และไม่ได้รับการรับรองจาก Electronic Arts

This product includes software developed by the [Ares Contributors](../../LICENSES/Ares.txt).

This product includes software developed by the [Phobos Developers](../en/phobos.md#original-project-and-authors).

This product includes software developed by the [Kratos Authors](../en/kratos.md#original-project-and-authors).

**โปรดอ่าน[ประกาศทางกฎหมาย](../../LEGAL.md)ก่อนแชร์ ขาย หรือ fork VERA20K**

## เอกสาร

- [แผนที่เอกสาร](https://yuriplanet.github.io/vera20k/atlas/): เรียกดูเอกสารทั้งหมดในเบราว์เซอร์ตามหัวข้อ: การเล่นเกม ส่วนขยาย การบิลด์ กฎ อินเทอร์เฟซ และการเล่นหลายผู้เล่น
- [สถิติเอนจินและสุขภาพโค้ด Rust](https://yuriplanet.github.io/vera20k/stats/): ขนาดฐานโค้ด แนวโน้ม 150 วัน และคุณภาพโค้ด Rust กับหนี้ทางเทคนิคที่ประเมินโดย AI
- [รุ่นทดลอง WebAssembly](../en/wasm.md): บิลด์สำหรับผู้เล่นคนเดียวแบบเลือกใช้ได้ ซึ่งทำงานในเบราว์เซอร์
- [คู่มือการทำม็อด](../en/modding.md): สิ่งที่ม็อดทำได้และทำไม่ได้ และ VERA20K แตกต่างจากเกมต้นฉบับอย่างไร
- [โปรไฟล์ INI](../en/ini-roots.md): การเลือกไฟล์กฎ ไฟล์ art และไฟล์ AI
- [Ares](../en/ares.md), [Phobos](../en/phobos.md), [Kratos](../en/kratos.md), [NPatch](../en/npatch.md) และ [VeraX](../en/verax.md): การรองรับส่วนขยายและข้อจำกัด
- [ภาพรวมของเอนจิน](../en/index.md): โครงสร้างโค้ดและการทำงานร่วมกันของส่วนต่าง ๆ ในเอนจิน
- [เครื่องมือสำหรับนักพัฒนา](../../tools/README.md): การบิลด์ การทดสอบ และการตรวจสอบทรัพยากรเกม
- [การทดสอบแผนที่](../../tools/map_observation.md): ฉากทดสอบที่ใช้สคริปต์ ภาพหน้าจอ และการสังเกตการณ์แมตช์
- [การเปรียบเทียบกับต้นฉบับ](../../tools/native_oracle.md): การเปรียบเทียบพฤติกรรมกับเกมต้นฉบับ

แปลจาก [README.md](../../README.md) โปรดปรับปรุงให้ตรงกับฉบับภาษาอังกฤษเสมอ
