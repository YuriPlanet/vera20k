import type { InstallerDownloadProgress } from '../backend/tauriBridge';
import { renderFlagSvg, uiLangFlagCode } from './flags';
import { UI_LANG_OPTIONS, type UiLang } from '../i18n/translations';
import { esc } from '../state/store';

const LANGUAGES = [
  'en',
  'zh-CN',
  'zh-TW',
  'de',
  'es',
  'pt-BR',
  'ru',
  'ko',
  'ar',
  'th',
  'vi',
  'tr',
  'sv',
] as const satisfies readonly UiLang[];

type ChooserTextKey =
  | 'subtitle'
  | 'modernTag'
  | 'classicTag'
  | 'launcherTitle'
  | 'launcherDesc'
  | 'openLauncher'
  | 'classicTitle'
  | 'classicDesc'
  | 'launchClassic'
  | 'launchingClassic'
  | 'setupNeeded'
  | 'checkingInstall'
  | 'readyStatus'
  | 'engineMissingTitle'
  | 'engineMissingDetail'
  | 'installEngine'
  | 'installEngineVer'
  | 'locateEngine'
  | 'ra2MissingTitle'
  | 'ra2MissingDetail'
  | 'chooseFolder'
  | 'downloadingEngine'
  | 'verifyingEngine'
  | 'installingEngine'
  | 'cancel'
  | 'updateAvailable'
  | 'settings'
  | 'stockYr'
  | 'profileMods'
  | 'launchFailedTitle'
  | 'launchExitedCode'
  | 'invalidRa2Folder'
  | 'firstRunBadge'
  | 'firstRunTitle'
  | 'firstRunCopy'
  | 'stepEngineTitle'
  | 'stepEngineDetail'
  | 'getFromWebsite'
  | 'checkAgain'
  | 'stepRa2Done'
  | 'skipToLauncher';

const TEXT: Record<ChooserTextKey, readonly string[]> = {
  subtitle: [
    'Choose how you want to start today',
    '选择今天的启动方式',
    '選擇今天的啟動方式',
    'Wähle deine Oberfläche für heute',
    'Elige cómo quieres empezar hoy',
    'Escolha como deseja iniciar hoje',
    'Выберите интерфейс для запуска',
    '오늘 사용할 화면을 선택하세요',
    'اختر الواجهة التي تريد البدء بها اليوم',
    'เลือกหน้าตาที่ต้องการเริ่มเล่นวันนี้',
    'Chọn giao diện bạn muốn bắt đầu hôm nay',
    'Bugün nasıl başlamak istediğini seç',
    'Välj vilket gränssnitt du vill starta med',
  ],
  modernTag: [
    'Modern Lobby',
    '现代大厅',
    '現代大廳',
    'Moderne Lobby',
    'Sala moderna',
    'Lobby moderno',
    'Современное лобби',
    '모던 로비',
    'لوبي حديث',
    'ล็อบบี้สมัยใหม่',
    'Sảnh hiện đại',
    'Modern lobi',
    'Modern lobby',
  ],
  classicTag: [
    'Classic Menu',
    '原版经典菜单',
    '原版經典選單',
    'Klassisches Menü',
    'Menú clásico',
    'Menu clássico',
    'Классическое меню',
    '클래식 메뉴',
    'القائمة الكلاسيكية',
    'เมนูคลาสสิก',
    'Menu cổ điển',
    'Klasik menü',
    'Klassisk meny',
  ],
  launcherTitle: [
    'VERA20K Launcher',
    'VERA20K 启动器',
    'VERA20K 啟動器',
    'VERA20K Launcher',
    'Lanzador VERA20K',
    'Launcher VERA20K',
    'Лаунчер VERA20K',
    'VERA20K 런처',
    'مشغّل VERA20K',
    'ตัวเปิดเกม VERA20K',
    'Trình khởi chạy VERA20K',
    'VERA20K Başlatıcı',
    'VERA20K Startprogram',
  ],
  launcherDesc: [
    'Online lobby, Quick Match, 30-player rooms, mods, maps & replays.',
    '在线联机大厅、快速匹配、30 人房间、模组、地图库与录像回放。',
    '線上對戰大廳、快速配對、30 人房間、模組、地圖庫與錄影重播。',
    'Online-Lobby, Schnellspiel, 30-Spieler-Räume, Mods, Karten & Replays.',
    'Sala en línea, partida rápida, salas de 30 jugadores, mods, mapas y repeticiones.',
    'Lobby online, partida rápida, salas de 30 jogadores, mods, mapas e replays.',
    'Онлайн-лобби, быстрая игра, комнаты на 30 игроков, моды, карты и повторы.',
    '온라인 로비, 빠른 대전, 30인 방, 모드, 지도 라이브러리 및 리플레이.',
    'لوبي عبر الإنترنت، مباراة سريعة، غرف لـ 30 لاعبًا، تعديلات، خرائط وإعادات.',
    'ล็อบบี้ออนไลน์ แมตช์ด่วน ห้อง 30 ผู้เล่น ม็อด แผนที่ และรีเพลย์',
    'Sảnh trực tuyến, Đấu nhanh, phòng 30 người chơi, mod, bản đồ & replay.',
    'Çevrimiçi lobi, Hızlı Maç, 30 oyunculu odalar, modlar, haritalar ve tekrarlar.',
    'Onlinelobby, snabbmatch, 30-spelarerum, moddar, kartor och repriser.',
  ],
  openLauncher: [
    'Enter Launcher',
    '进入启动器',
    '進入啟動器',
    'Launcher öffnen',
    'Entrar al lanzador',
    'Abrir launcher',
    'Открыть лаунчер',
    '런처 열기',
    'فتح المشغّل',
    'เข้าสู่ตัวเปิดเกม',
    'Vào trình khởi chạy',
    'Başlatıcıyı aç',
    'Öppna startprogram',
  ],
  classicTitle: [
    'Original RA2 UI',
    '原版红警界面',
    '原版紅警介面',
    'Original-RA2-Menü',
    'Interfaz original de RA2',
    'Interface original do RA2',
    'Оригинальный интерфейс RA2',
    '원본 RA2 화면',
    'واجهة RA2 الأصلية',
    'หน้าตา RA2 ต้นฉบับ',
    'Giao diện RA2 gốc',
    'Orijinal RA2 arayüzü',
    'Originalets RA2-meny',
  ],
  classicDesc: [
    'Jump straight into the classic Yuri’s Revenge main menu, skirmish & campaigns.',
    '直接进入熟悉的《尤里的复仇》经典主菜单、遭遇战与战役。',
    '直接進入熟悉的《尤里的復仇》經典主選單、遭遇戰與戰役。',
    'Direkt ins klassische Yuris-Rache-Hauptmenü für Gefechte & Kampagnen.',
    'Entra directo al menú clásico de Yuri’s Revenge, escaramuzas y campañas.',
    'Vá direto para o menu clássico de Yuri’s Revenge, escaramuças e campanhas.',
    'Прямой запуск классического меню Yuri’s Revenge, схваток и кампаний.',
    '익숙한 유리의 복수 클래식 메인 메뉴, 전투 및 캠페인으로 바로 이동합니다.',
    'انتقل مباشرة إلى قائمة Yuri’s Revenge الكلاسيكية والمناوشات والحملات.',
    'เข้าสู่เมนูหลักของ Yuri’s Revenge แบบดั้งเดิม การปะทะ และแคมเปญทันที',
    'Vào thẳng menu chính Yuri’s Revenge cổ điển, giao tranh & chiến dịch.',
    'Klasik Yuri’s Revenge ana menüsüne, çatışmaya ve seferlere doğrudan geç.',
    'Gå direkt till den klassiska menyn i Yuri’s Revenge, skärmytsling och kampanj.',
  ],
  launchClassic: [
    'Launch Original UI',
    '启动原版界面',
    '啟動原版介面',
    'Originalmenü starten',
    'Abrir interfaz original',
    'Abrir interface original',
    'Запустить классический UI',
    '원본 UI 실행',
    'تشغيل الواجهة الأصلية',
    'เปิดหน้าตาต้นฉบับ',
    'Chạy giao diện gốc',
    'Orijinal arayüzü başlat',
    'Starta originalmenyn',
  ],
  launchingClassic: [
    'Starting VERA20K…',
    '正在启动 VERA20K…',
    '正在啟動 VERA20K…',
    'VERA20K wird gestartet…',
    'Iniciando VERA20K…',
    'Iniciando VERA20K…',
    'Запуск VERA20K…',
    'VERA20K 실행 중…',
    'جارٍ تشغيل VERA20K…',
    'กำลังเปิด VERA20K…',
    'Đang khởi chạy VERA20K…',
    'VERA20K başlatılıyor…',
    'Startar VERA20K…',
  ],
  setupNeeded: [
    'Finish setup to launch',
    '完成设置后即可启动',
    '完成設定後即可啟動',
    'Zum Starten erst einrichten',
    'Completa la configuración',
    'Conclua a configuração',
    'Сначала завершите настройку',
    '실행 전 설정 필요',
    'أكمل الإعداد أولًا',
    'ตั้งค่าให้เสร็จก่อนเริ่ม',
    'Hoàn tất thiết lập trước',
    'Önce kurulumu tamamla',
    'Slutför installationen först',
  ],
  checkingInstall: [
    'Checking installation…',
    '正在检测游戏安装…',
    '正在偵測遊戲安裝…',
    'Installation wird geprüft…',
    'Comprobando instalación…',
    'Verificando instalação…',
    'Проверка установки…',
    '설치 확인 중…',
    'جارٍ فحص التثبيت…',
    'กำลังตรวจสอบการติดตั้ง…',
    'Đang kiểm tra cài đặt…',
    'Kurulum denetleniyor…',
    'Kontrollerar installation…',
  ],
  readyStatus: [
    'Engine {ver} · Ready',
    '引擎 {ver} · 已就绪',
    '引擎 {ver} · 已就緒',
    'Engine {ver} · Bereit',
    'Motor {ver} · Listo',
    'Engine {ver} · Pronto',
    'Движок {ver} · Готов',
    '엔진 {ver} · 준비됨',
    'المحرك {ver} · جاهز',
    'เอนจิน {ver} · พร้อมแล้ว',
    'Engine {ver} · Sẵn sàng',
    'Motor {ver} · Hazır',
    'Motor {ver} · Redo',
  ],
  engineMissingTitle: [
    'VERA20K engine not installed yet',
    '尚未检测到 VERA20K 游戏引擎',
    '尚未偵測到 VERA20K 遊戲引擎',
    'VERA20K-Engine noch nicht installiert',
    'Motor VERA20K aún no instalado',
    'Engine VERA20K ainda não instalada',
    'Движок VERA20K ещё не установлен',
    'VERA20K 엔진이 아직 설치되지 않았습니다',
    'محرك VERA20K غير مثبّت بعد',
    'ยังไม่ได้ติดตั้งเอนจิน VERA20K',
    'Chưa cài đặt VERA20K Engine',
    'VERA20K motoru henüz kurulu değil',
    'VERA20K-motorn är inte installerad ännu',
  ],
  engineMissingDetail: [
    'Install the signed VERA20K engine once to play in either interface.',
    '只需安装一次官方签名引擎，即可在两种界面中随时切换游玩。',
    '只需安裝一次官方簽章引擎，即可在兩種介面中隨時切換遊玩。',
    'Installiere die signierte VERA20K-Engine einmalig für beide Oberflächen.',
    'Instala el motor oficial de VERA20K una sola vez para usar ambas interfaces.',
    'Instale a engine oficial do VERA20K uma vez para usar ambas as interfaces.',
    'Установите официальный движок VERA20K один раз для обоих интерфейсов.',
    '공식 VERA20K 엔진을 한 번만 설치하면 두 화면 모두에서 플레이할 수 있습니다.',
    'ثبّت محرك VERA20K الرسمي مرة واحدة للعب عبر أي من الواجهتين.',
    'ติดตั้งเอนจิน VERA20K ทางการครั้งเดียว เล่นได้ทั้งสองหน้าตา',
    'Cài đặt VERA20K Engine chính thức một lần để chơi trên cả hai giao diện.',
    'Her iki arayüzde de oynamak için imzalı VERA20K motorunu bir kez kur.',
    'Installera VERA20K-motorn en gång för att spela i båda gränssnitten.',
  ],
  installEngine: [
    'Install Engine',
    '一键安装引擎',
    '一鍵安裝引擎',
    'Engine installieren',
    'Instalar motor',
    'Instalar engine',
    'Установить движок',
    '엔진 설치',
    'تثبيت المحرك',
    'ติดตั้งเอนจิน',
    'Cài đặt Engine',
    'Motoru kur',
    'Installera motor',
  ],
  installEngineVer: [
    'Install Engine ({ver})',
    '安装引擎 ({ver})',
    '安裝引擎 ({ver})',
    'Engine installieren ({ver})',
    'Instalar motor ({ver})',
    'Instalar engine ({ver})',
    'Установить ({ver})',
    '엔진 설치 ({ver})',
    'تثبيت المحرك ({ver})',
    'ติดตั้งเอนจิน ({ver})',
    'Cài đặt Engine ({ver})',
    'Motoru kur ({ver})',
    'Installera ({ver})',
  ],
  locateEngine: [
    'Locate…',
    '手动定位…',
    '手動定位…',
    'Suchen…',
    'Buscar…',
    'Localizar…',
    'Указать…',
    '위치 찾기…',
    'تحديد…',
    'เลือกไฟล์…',
    'Chọn tệp…',
    'Konum seç…',
    'Bläddra…',
  ],
  ra2MissingTitle: [
    'Select your Red Alert 2: Yuri’s Revenge folder',
    '请选择《红警2：尤里的复仇》游戏文件夹',
    '請選擇《紅警2：尤里的復仇》遊戲資料夾',
    'Wähle deinen Ordner von Alarmstufe Rot 2: Yuris Rache',
    'Selecciona tu carpeta de Red Alert 2: Yuri’s Revenge',
    'Selecione a pasta do Red Alert 2: Yuri’s Revenge',
    'Выберите папку Red Alert 2: Yuri’s Revenge',
    '레드얼럿 2: 유리의 복수 폴더를 선택하세요',
    'اختر مجلد Red Alert 2: Yuri’s Revenge',
    'เลือกโฟลเดอร์ Red Alert 2: Yuri’s Revenge',
    'Chọn thư mục Red Alert 2: Yuri’s Revenge',
    'Red Alert 2: Yuri’s Revenge klasörünü seç',
    'Välj din mapp för Red Alert 2: Yuri’s Revenge',
  ],
  ra2MissingDetail: [
    'Choose the folder containing ra2.mix and ra2md.mix.',
    '请选择包含 ra2.mix 和 ra2md.mix 的原版游戏目录。',
    '請選擇包含 ra2.mix 與 ra2md.mix 的原版遊戲資料夾。',
    'Wähle den Ordner mit ra2.mix und ra2md.mix.',
    'Elige la carpeta que contiene ra2.mix y ra2md.mix.',
    'Escolha a pasta que contém ra2.mix e ra2md.mix.',
    'Укажите папку, содержащую ra2.mix и ra2md.mix.',
    'ra2.mix와 ra2md.mix가 들어 있는 폴더를 선택하세요.',
    'اختر المجلد الذي يحتوي على ra2.mix وra2md.mix.',
    'เลือกโฟลเดอร์ที่มีไฟล์ ra2.mix และ ra2md.mix',
    'Chọn thư mục chứa tệp ra2.mix và ra2md.mix.',
    'ra2.mix ve ra2md.mix dosyalarını içeren klasörü seç.',
    'Välj mappen som innehåller ra2.mix och ra2md.mix.',
  ],
  chooseFolder: [
    'Choose Folder…',
    '选择文件夹…',
    '選擇資料夾…',
    'Ordner wählen…',
    'Elegir carpeta…',
    'Escolher pasta…',
    'Выбрать папку…',
    '폴더 선택…',
    'اختر مجلدًا…',
    'เลือกโฟลเดอร์…',
    'Chọn thư mục…',
    'Klasör seç…',
    'Välj mapp…',
  ],
  downloadingEngine: [
    'Downloading VERA20K Engine…',
    '正在下载 VERA20K 引擎…',
    '正在下載 VERA20K 引擎…',
    'VERA20K-Engine wird geladen…',
    'Descargando motor VERA20K…',
    'Baixando engine VERA20K…',
    'Загрузка движка VERA20K…',
    'VERA20K 엔진 다운로드 중…',
    'جارٍ تنزيل محرك VERA20K…',
    'กำลังดาวน์โหลดเอนจิน VERA20K…',
    'Đang tải VERA20K Engine…',
    'VERA20K motoru indiriliyor…',
    'Hämtar VERA20K-motorn…',
  ],
  verifyingEngine: [
    'Verifying signature…',
    '正在校验数字签名…',
    '正在驗證數位簽章…',
    'Signatur wird geprüft…',
    'Verificando firma…',
    'Verificando assinatura…',
    'Проверка подписи…',
    '서명 확인 중…',
    'جارٍ التحقق من التوقيع…',
    'กำลังตรวจสอบลายเซ็น…',
    'Đang xác minh chữ ký…',
    'İmza doğrulanıyor…',
    'Verifierar signatur…',
  ],
  installingEngine: [
    'Installing VERA20K Engine…',
    '正在安装 VERA20K 引擎…',
    '正在安裝 VERA20K 引擎…',
    'VERA20K-Engine wird installiert…',
    'Instalando motor VERA20K…',
    'Instalando engine VERA20K…',
    'Установка движка VERA20K…',
    'VERA20K 엔진 설치 중…',
    'جارٍ تثبيت محرك VERA20K…',
    'กำลังติดตั้งเอนจิน VERA20K…',
    'Đang cài đặt VERA20K Engine…',
    'VERA20K motoru kuruluyor…',
    'Installerar VERA20K-motorn…',
  ],
  cancel: [
    'Cancel',
    '取消',
    '取消',
    'Abbrechen',
    'Cancelar',
    'Cancelar',
    'Отмена',
    '취소',
    'إلغاء',
    'ยกเลิก',
    'Hủy',
    'İptal',
    'Avbryt',
  ],
  updateAvailable: [
    'Update {ver}',
    '更新 {ver}',
    '更新 {ver}',
    'Update {ver}',
    'Actualizar {ver}',
    'Atualizar {ver}',
    'Обновить {ver}',
    '업데이트 {ver}',
    'تحديث {ver}',
    'อัปเดต {ver}',
    'Cập nhật {ver}',
    'Güncelle {ver}',
    'Uppdatera {ver}',
  ],
  settings: [
    'Settings…',
    '设置…',
    '設定…',
    'Einstellungen…',
    'Ajustes…',
    'Configurações…',
    'Настройки…',
    '설정…',
    'الإعدادات…',
    'ตั้งค่า…',
    'Cài đặt…',
    'Ayarlar…',
    'Inställningar…',
  ],
  stockYr: [
    'Stock YR',
    '原版尤里',
    '原版尤里',
    'Original YR',
    'YR original',
    'YR original',
    'Оригинал YR',
    '원본 YR',
    'YR الأصلي',
    'YR ต้นฉบับ',
    'YR gốc',
    'Orijinal YR',
    'Original YR',
  ],
  profileMods: [
    'Profile mods',
    '配置文件模组',
    '設定檔模組',
    'Profil-Mods',
    'Mods del perfil',
    'Mods do perfil',
    'Моды профиля',
    '프로필 모드',
    'تعديلات الملف الشخصي',
    'ม็อดจากโปรไฟล์',
    'Mod theo hồ sơ',
    'Profil modları',
    'Profilmoddar',
  ],
  launchFailedTitle: [
    'Could not start Original RA2 UI',
    '无法启动原版红警界面',
    '無法啟動原版紅警介面',
    'Original-RA2-Menü konnte nicht gestartet werden',
    'No se pudo abrir la interfaz original',
    'Não foi possível abrir a interface original',
    'Не удалось запустить классический интерфейс',
    '원본 RA2 화면을 시작하지 못했습니다',
    'تعذّر تشغيل واجهة RA2 الأصلية',
    'ไม่สามารถเปิดหน้าตา RA2 ต้นฉบับได้',
    'Không thể khởi chạy giao diện RA2 gốc',
    'Orijinal RA2 arayüzü başlatılamadı',
    'Kunde inte starta originalmenyn',
  ],
  launchExitedCode: [
    'VERA20K exited with code {code}.',
    'VERA20K 已退出（退出码 {code}）。',
    'VERA20K 已結束（結束碼 {code}）。',
    'VERA20K wurde mit Code {code} beendet.',
    'VERA20K se cerró con el código {code}.',
    'VERA20K encerrou com o código {code}.',
    'VERA20K завершился с кодом {code}.',
    'VERA20K가 코드 {code}(으)로 종료되었습니다.',
    'أُغلق VERA20K بالرمز {code}.',
    'VERA20K ปิดตัวลงด้วยรหัส {code}',
    'VERA20K đã thoát với mã {code}.',
    'VERA20K {code} koduyla kapandı.',
    'VERA20K avslutades med kod {code}.',
  ],
  invalidRa2Folder: [
    'That folder does not contain ra2.mix and ra2md.mix.',
    '所选文件夹中未找到 ra2.mix 和 ra2md.mix。',
    '所選資料夾中找不到 ra2.mix 與 ra2md.mix。',
    'Dieser Ordner enthält nicht ra2.mix und ra2md.mix.',
    'Esa carpeta no contiene ra2.mix y ra2md.mix.',
    'Essa pasta não contém ra2.mix e ra2md.mix.',
    'В этой папке нет файлов ra2.mix и ra2md.mix.',
    '선택한 폴더에 ra2.mix와 ra2md.mix가 없습니다.',
    'هذا المجلد لا يحتوي على ra2.mix وra2md.mix.',
    'ไม่พบไฟล์ ra2.mix และ ra2md.mix ในโฟลเดอร์ที่เลือก',
    'Thư mục đó không chứa ra2.mix và ra2md.mix.',
    'Bu klasörde ra2.mix ve ra2md.mix bulunamadı.',
    'Mappen saknar ra2.mix och ra2md.mix.',
  ],
  firstRunBadge: [
    'First-Time Setup',
    '首次使用设置',
    '首次使用設定',
    'Ersteinrichtung',
    'Configuración inicial',
    'Configuração inicial',
    'Первичная настройка',
    '처음 설정',
    'الإعداد الأولي',
    'ตั้งค่าครั้งแรก',
    'Thiết lập lần đầu',
    'İlk kurulum',
    'Första installationen',
  ],
  firstRunTitle: [
    'Install the VERA20K game engine first',
    '请先安装 VERA20K 游戏引擎',
    '請先安裝 VERA20K 遊戲引擎',
    'Installiere zuerst die VERA20K-Spielengine',
    'Instala primero el motor de juego VERA20K',
    'Instale primeiro a engine do jogo VERA20K',
    'Сначала установите игровой движок VERA20K',
    '먼저 VERA20K 게임 엔진을 설치하세요',
    'ثبّت محرك لعبة VERA20K أولًا',
    'ติดตั้งเอนจินเกม VERA20K ก่อนเริ่มใช้งาน',
    'Hãy cài đặt VERA20K Engine trước',
    'Önce VERA20K oyun motorunu kurun',
    'Installera spelmotorn VERA20K först',
  ],
  firstRunCopy: [
    'This launcher needs the VERA20K engine so you can choose between the Launcher and Original RA2 UI each time you play. Install it directly below or download it from vera20k.org.',
    '本启动器需要配合 VERA20K 游戏引擎使用，安装后每次启动都能自由选择进入启动器或原版红警界面。可在下方一键安装，或前往 vera20k.org 下载。',
    '本啟動器需要搭配 VERA20K 遊戲引擎使用，安裝後每次啟動都能自由選擇進入啟動器或原版紅警介面。可在下方一鍵安裝，或前往 vera20k.org 下載。',
    'Dieser Launcher benötigt die VERA20K-Engine, damit du bei jedem Start zwischen Launcher und Original-RA2-Menü wählen kannst. Installiere sie direkt unten oder lade sie auf vera20k.org herunter.',
    'Este lanzador necesita el motor VERA20K para elegir cada vez entre el lanzador y la interfaz original de RA2. Instálalo abajo o descárgalo en vera20k.org.',
    'Este launcher precisa da engine VERA20K para escolher entre o launcher e a interface original do RA2 sempre que jogar. Instale abaixo ou baixe em vera20k.org.',
    'Для работы лаунчера нужен движок VERA20K — после установки вы сможете каждый раз выбирать лаунчер или классический интерфейс RA2. Установите его ниже или скачайте на vera20k.org.',
    '이 런처는 매번 런처와 원본 RA2 화면 중 선택해 실행하기 위해 VERA20K 엔진이 필요합니다. 아래에서 바로 설치하거나 vera20k.org에서 다운로드하세요.',
    'يحتاج هذا المشغّل إلى محرك VERA20K لتتمكن في كل مرة من الاختيار بين المشغّل وواجهة RA2 الأصلية. ثبّته مباشرة أدناه أو نزّله من vera20k.org.',
    'ตัวเปิดเกมนี้ต้องใช้เอนจิน VERA20K เพื่อเลือกสลับระหว่างตัวเปิดเกมและหน้าตา RA2 ต้นฉบับได้ทุกครั้ง ติดตั้งด้านล่างหรือดาวน์โหลดจาก vera20k.org',
    'Trình khởi chạy cần VERA20K Engine để bạn có thể chọn giữa Trình khởi chạy và giao diện RA2 gốc mỗi lần chơi. Cài đặt ngay bên dưới hoặc tải từ vera20k.org.',
    'Bu başlatıcı, her açılışta Başlatıcı ile Orijinal RA2 arayüzü arasında seçim yapabilmen için VERA20K motoruna ihtiyaç duyar. Aşağıdan kur veya vera20k.org adresinden indir.',
    'Startprogrammet behöver VERA20K-motorn så att du kan välja mellan startprogrammet och originalets RA2-meny varje gång. Installera nedan eller ladda ner från vera20k.org.',
  ],
  stepEngineTitle: [
    'VERA20K game engine',
    'VERA20K 游戏引擎',
    'VERA20K 遊戲引擎',
    'VERA20K-Spielengine',
    'Motor de juego VERA20K',
    'Engine do jogo VERA20K',
    'Игровой движок VERA20K',
    'VERA20K 게임 엔진',
    'محرك لعبة VERA20K',
    'เอนจินเกม VERA20K',
    'VERA20K Game Engine',
    'VERA20K oyun motoru',
    'Spelmotorn VERA20K',
  ],
  stepEngineDetail: [
    'Download the official signed release directly, or get it from vera20k.org.',
    '可直接一键下载安装官方签名版本，或前往 vera20k.org 获取。',
    '可直接一鍵下載安裝官方簽章版本，或前往 vera20k.org 取得。',
    'Lade die offiziell signierte Version direkt herunter oder hol sie auf vera20k.org.',
    'Descarga la versión oficial directamente o consíguela en vera20k.org.',
    'Baixe a versão oficial diretamente ou obtenha em vera20k.org.',
    'Скачайте официальную версию напрямую или загрузите с vera20k.org.',
    '공식 서명 버전을 바로 설치하거나 vera20k.org에서 다운로드하세요.',
    'نزّل الإصدار الرسمي الموقّع مباشرة، أو احصل عليه من vera20k.org.',
    'ดาวน์โหลดรุ่นทางการที่ลงนามแล้วโดยตรง หรือรับได้จาก vera20k.org',
    'Tải trực tiếp bản chính thức có chữ ký số, hoặc tải tại vera20k.org.',
    'İmzalı resmi sürümü doğrudan indir veya vera20k.org adresinden edin.',
    'Hämta den officiella signerade versionen direkt eller från vera20k.org.',
  ],
  getFromWebsite: [
    'vera20k.org ↗',
    '前往 vera20k.org ↗',
    '前往 vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
    'vera20k.org ↗',
  ],
  checkAgain: [
    'Check again',
    '重新检测',
    '重新偵測',
    'Erneut prüfen',
    'Comprobar de nuevo',
    'Verificar novamente',
    'Проверить снова',
    '다시 확인',
    'تحقق مجددًا',
    'ตรวจสอบอีกครั้ง',
    'Kiểm tra lại',
    'Tekrar kontrol et',
    'Kontrollera igen',
  ],
  stepRa2Done: [
    'Yuri’s Revenge folder detected',
    '已检测到《尤里的复仇》目录',
    '已偵測到《尤里的復仇》資料夾',
    'Yuris-Rache-Ordner erkannt',
    'Carpeta de Yuri’s Revenge detectada',
    'Pasta de Yuri’s Revenge detectada',
    'Папка Yuri’s Revenge найдена',
    '유리의 복수 폴더 확인됨',
    'تم العثور على مجلد Yuri’s Revenge',
    'ตรวจพบโฟลเดอร์ Yuri’s Revenge แล้ว',
    'Đã nhận diện thư mục Yuri’s Revenge',
    'Yuri’s Revenge klasörü bulundu',
    'Yuri’s Revenge-mappen hittades',
  ],
  skipToLauncher: [
    'Browse Launcher anyway',
    '暂不安装，先进入启动器',
    '暫不安裝，先進入啟動器',
    'Trotzdem zum Launcher',
    'Explorar el lanzador',
    'Abrir launcher mesmo assim',
    'Открыть лаунчер без движка',
    '엔진 없이 런처 둘러보기',
    'تصفّح المشغّل على أي حال',
    'เข้าสู่ตัวเปิดเกมไปก่อน',
    'Vào trình khởi chạy trước',
    'Yine de başlatıcıyı aç',
    'Öppna startprogrammet ändå',
  ],
};

export function chooserText(lang: UiLang, key: ChooserTextKey, vars?: Record<string, string>): string {
  const idx = LANGUAGES.indexOf(lang);
  let out = TEXT[key][idx >= 0 ? idx : 0] ?? TEXT[key][0];
  if (vars) {
    for (const [k, v] of Object.entries(vars)) {
      out = out.replaceAll(`{${k}}`, v);
    }
  }
  return out;
}

export interface StartupChooserSnapshot {
  lang: UiLang;
  installKnown: boolean;
  veraBin: string | null;
  ra2Dir: string | null;
  ra2Valid: boolean;
  engineVersion: string | null;
  activeMod: string | null;
  latestEngineTag: string | null;
  hasEngineUpdate: boolean;
  hasLauncherUpdate: boolean;
  updateBadgeLabel: string;
  downloadingEngine: boolean;
  installingEngine: boolean;
  downloadProgress: InstallerDownloadProgress | null;
  downloadError: string | null;
  launchingClassic: boolean;
  launchError: string | null;
  classicMenuPreviewUrl: string | null;
}

export interface StartupChooserHandlers {
  onEnterLauncher: () => void;
  onLaunchClassic: () => void;
  onInstallEngine: () => void;
  onOpenWebsite: () => void;
  onRecheckInstall: () => void;
  onCancelDownload: () => void;
  onLocateEngine: () => void;
  onPickRa2Folder: () => void;
  onOpenSettings: () => void;
  onOpenUpdate: () => void;
  onToggleLangMenu: (anchor: HTMLElement) => void;
}

function formatBytesMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function shortVersion(raw: string | null): string {
  if (!raw) return 'VERA20K';
  const match = raw.match(/v?\d+\.\d+\.\d+/i);
  if (match) {
    return match[0].startsWith('v') || match[0].startsWith('V')
      ? `v${match[0].slice(1)}`
      : `v${match[0]}`;
  }
  return raw.trim().slice(0, 20);
}

let wiredContainer: WeakSet<HTMLElement> = new WeakSet();
let latestHandlers: StartupChooserHandlers | null = null;

function renderNoticeHtml(snap: StartupChooserSnapshot): string {
  const { lang } = snap;
  if (snap.downloadingEngine || snap.installingEngine) {
    const p = snap.downloadProgress;
    const isVerify = p?.phase === 'verifying';
    const title = snap.installingEngine
      ? chooserText(lang, 'installingEngine')
      : isVerify
        ? chooserText(lang, 'verifyingEngine')
        : chooserText(lang, 'downloadingEngine');
    const pct = snap.installingEngine ? 100 : Math.min(100, Math.max(0, Math.round(p?.percent ?? 0)));
    const detail =
      p && p.totalBytes > 0
        ? `${formatBytesMb(p.downloadedBytes)} / ${formatBytesMb(p.totalBytes)} (${pct}%)`
        : p?.filename || 'VERA20K';
    return `
      <div class="sc-notice" id="sc-download-notice">
        <div class="sc-notice-copy">
          <span class="sc-notice-title" id="sc-download-title">${esc(title)}</span>
          <span class="sc-notice-detail" id="sc-download-detail">${esc(detail)}</span>
          <div class="sc-progress-track">
            <div class="sc-progress-fill" id="sc-download-bar" style="width:${pct}%"></div>
          </div>
        </div>
        ${
          snap.downloadingEngine
            ? `<div class="sc-notice-actions">
                <button type="button" data-sc-action="cancel-download" class="sc-notice-btn btn-steel">${esc(chooserText(lang, 'cancel'))}</button>
              </div>`
            : ''
        }
      </div>
    `;
  }

  if (snap.launchError) {
    return `
      <div class="sc-notice sc-notice--error" role="alert">
        <div class="sc-notice-copy">
          <span class="sc-notice-title">${esc(chooserText(lang, 'launchFailedTitle'))}</span>
          <span class="sc-notice-detail">${esc(snap.launchError)}</span>
        </div>
        <div class="sc-notice-actions">
          <button type="button" data-sc-action="open-settings" class="sc-notice-btn btn-steel">${esc(chooserText(lang, 'settings'))}</button>
        </div>
      </div>
    `;
  }

  if (snap.installKnown && snap.veraBin && !snap.ra2Valid) {
    return `
      <div class="sc-notice sc-notice--amber">
        <div class="sc-notice-copy">
          <span class="sc-notice-title">${esc(chooserText(lang, 'ra2MissingTitle'))}</span>
          <span class="sc-notice-detail">${esc(chooserText(lang, 'ra2MissingDetail'))}</span>
        </div>
        <div class="sc-notice-actions">
          <button type="button" data-sc-action="pick-ra2" class="sc-notice-btn btn-amber">${esc(chooserText(lang, 'chooseFolder'))}</button>
        </div>
      </div>
    `;
  }

  return '';
}

function formatModChipLabel(lang: UiLang, activeMod: string | null): string {
  if (!activeMod) return chooserText(lang, 'stockYr');
  if (activeMod === '/profile') return chooserText(lang, 'profileMods');
  return activeMod;
}

function renderFirstRunSetupHtml(snap: StartupChooserSnapshot): string {
  const { lang } = snap;
  const busy = snap.downloadingEngine || snap.installingEngine;
  const p = snap.downloadProgress;
  const pct = snap.installingEngine
    ? 100
    : Math.min(100, Math.max(0, Math.round(p?.percent ?? 0)));
  const engineBtnLabel = snap.latestEngineTag
    ? chooserText(lang, 'installEngineVer', { ver: snap.latestEngineTag })
    : chooserText(lang, 'installEngine');

  const engineTitle = snap.installingEngine
    ? chooserText(lang, 'installingEngine')
    : snap.downloadingEngine
      ? p?.phase === 'verifying'
        ? chooserText(lang, 'verifyingEngine')
        : chooserText(lang, 'downloadingEngine')
      : chooserText(lang, 'stepEngineTitle');

  const engineDetail = busy
    ? p && p.totalBytes > 0
      ? `${formatBytesMb(p.downloadedBytes)} / ${formatBytesMb(p.totalBytes)} (${pct}%)`
      : p?.filename || 'VERA20K'
    : snap.launchError || snap.downloadError || chooserText(lang, 'stepEngineDetail');

  const ra2Done = Boolean(snap.ra2Dir && snap.ra2Valid);

  return `
    <main class="sc-setup" aria-label="${esc(chooserText(lang, 'firstRunTitle'))}">
      <div class="sc-setup-head">
        <span class="sc-setup-eyebrow">${esc(chooserText(lang, 'firstRunBadge'))}</span>
        <h1 class="sc-setup-title">${esc(chooserText(lang, 'firstRunTitle'))}</h1>
        <p class="sc-setup-copy">${esc(chooserText(lang, 'firstRunCopy'))}</p>
      </div>

      <div class="sc-setup-steps">
        <div class="sc-step sc-step--primary" id="sc-download-notice">
          <div class="sc-step-main">
            <span class="sc-step-badge" aria-hidden="true">1</span>
            <div class="sc-step-copy">
              <span class="sc-step-title" id="sc-download-title">${esc(engineTitle)}</span>
              <span class="sc-step-detail" id="sc-download-detail">${esc(engineDetail)}</span>
              ${
                busy
                  ? `<div class="sc-progress-track">
                      <div class="sc-progress-fill" id="sc-download-bar" style="width:${pct}%"></div>
                    </div>`
                  : ''
              }
            </div>
          </div>
          <div class="sc-step-actions">
            ${
              snap.downloadingEngine
                ? `<button type="button" data-sc-action="cancel-download" class="sc-step-btn btn-steel">${esc(chooserText(lang, 'cancel'))}</button>`
                : snap.installingEngine
                  ? ''
                  : `<button type="button" id="sc-install-engine-btn" data-sc-action="install-engine" class="sc-step-btn btn-amber">${esc(engineBtnLabel)}</button>
                     <button type="button" data-sc-action="open-website" class="sc-step-btn btn-steel">${esc(chooserText(lang, 'getFromWebsite'))}</button>
                     <button type="button" data-sc-action="locate-engine" class="sc-step-btn btn-steel">${esc(chooserText(lang, 'locateEngine'))}</button>`
            }
          </div>
        </div>

        <div class="sc-step${ra2Done ? ' sc-step--done' : ''}">
          <div class="sc-step-main">
            <span class="sc-step-badge" aria-hidden="true">${ra2Done ? '✓' : '2'}</span>
            <div class="sc-step-copy">
              <span class="sc-step-title">${esc(
                ra2Done ? chooserText(lang, 'stepRa2Done') : chooserText(lang, 'ra2MissingTitle')
              )}</span>
              <span class="sc-step-detail"${ra2Done ? ' dir="ltr"' : ''}>${esc(
                ra2Done ? snap.ra2Dir || '' : chooserText(lang, 'ra2MissingDetail')
              )}</span>
            </div>
          </div>
          <div class="sc-step-actions">
            ${
              ra2Done
                ? `<button type="button" data-sc-action="recheck-install" class="sc-step-btn btn-steel">${esc(chooserText(lang, 'checkAgain'))}</button>`
                : `<button type="button" data-sc-action="pick-ra2" class="sc-step-btn btn-steel">${esc(chooserText(lang, 'chooseFolder'))}</button>`
            }
          </div>
        </div>
      </div>
    </main>
  `;
}

export function renderStartupChooser(
  container: HTMLElement,
  snap: StartupChooserSnapshot,
  handlers: StartupChooserHandlers
): void {
  latestHandlers = handlers;
  const { lang } = snap;
  const arrow = lang === 'ar' ? '←' : '→';
  const needsEngineSetup = snap.installKnown && !snap.veraBin;
  const readyForClassic = Boolean(snap.installKnown && snap.veraBin && snap.ra2Dir && snap.ra2Valid);
  const langMeta = UI_LANG_OPTIONS.find((o) => o.code === lang) ?? UI_LANG_OPTIONS[0];
  const langMenuOpen = Boolean(document.getElementById('lang-menu-popover'));

  // Preserve keyboard focus across background re-renders (e.g., update check completion).
  const activeEl = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const focusedInChooser = Boolean(activeEl && container.contains(activeEl));
  const prevFocusId = focusedInChooser ? activeEl?.id || null : null;
  const prevFocusAction = focusedInChooser ? activeEl?.dataset.scAction || null : null;

  container.setAttribute(
    'aria-label',
    chooserText(lang, needsEngineSetup ? 'firstRunTitle' : 'subtitle')
  );

  const statusDotClass =
    snap.downloadingEngine || snap.installingEngine || !snap.installKnown
      ? 'sc-status-dot--busy'
      : readyForClassic
        ? 'sc-status-dot--ready'
        : 'sc-status-dot--warn';

  const statusLabel = !snap.installKnown
    ? chooserText(lang, 'checkingInstall')
    : readyForClassic
      ? chooserText(lang, 'readyStatus', { ver: shortVersion(snap.engineVersion) })
      : !snap.veraBin
        ? chooserText(lang, 'engineMissingTitle')
        : chooserText(lang, 'ra2MissingTitle');

  const classicCtaLabel = snap.launchingClassic
    ? chooserText(lang, 'launchingClassic')
    : !snap.installKnown
      ? chooserText(lang, 'checkingInstall')
      : readyForClassic
        ? chooserText(lang, 'launchClassic')
        : chooserText(lang, 'setupNeeded');

  const showUpdatePill =
    !needsEngineSetup &&
    !snap.downloadingEngine &&
    !snap.installingEngine &&
    Boolean(snap.veraBin) &&
    (snap.hasEngineUpdate || snap.hasLauncherUpdate) &&
    Boolean(snap.updateBadgeLabel);

  const cardsDisabledForBoot = !snap.installKnown;

  const bodyHtml = needsEngineSetup
    ? renderFirstRunSetupHtml(snap)
    : `
    ${renderNoticeHtml(snap)}

    <main class="sc-grid" aria-label="${esc(chooserText(lang, 'subtitle'))}">
      <button
        type="button"
        id="sc-enter-launcher-btn"
        data-sc-action="enter-launcher"
        class="sc-card sc-card--launcher"
        ${cardsDisabledForBoot || snap.launchingClassic ? 'disabled' : ''}
      >
        <div class="sc-card-art">
          <img src="/assets/chooser-launcher-planet.webp" alt="" class="sc-card-img sc-card-img--planet" />
        </div>
        <div class="sc-card-body">
          <span class="sc-card-pill">${esc(chooserText(lang, 'modernTag'))}</span>
          <h2 class="sc-card-title">${esc(chooserText(lang, 'launcherTitle'))}</h2>
          <p class="sc-card-desc">${esc(chooserText(lang, 'launcherDesc'))}</p>
          <div class="sc-card-cta-row">
            <span class="sc-card-cta">
              <span>${esc(chooserText(lang, 'openLauncher'))}</span>
              <span aria-hidden="true">${arrow}</span>
            </span>
            <kbd class="sc-kbd" aria-hidden="true">1</kbd>
          </div>
        </div>
      </button>

      <button
        type="button"
        id="sc-launch-classic-btn"
        data-sc-action="launch-classic"
        class="sc-card sc-card--classic${readyForClassic ? '' : ' sc-card--needs-setup'}"
        ${cardsDisabledForBoot || snap.launchingClassic || snap.downloadingEngine || snap.installingEngine ? 'disabled' : ''}
      >
        <div class="sc-card-art" id="sc-classic-card-art">
          ${
            snap.classicMenuPreviewUrl
              ? `<img id="sc-classic-preview-img" src="${esc(snap.classicMenuPreviewUrl)}" alt="" class="sc-card-img sc-card-img--classic" />`
              : `<div id="sc-classic-preview-fallback" class="sc-classic-fallback" aria-hidden="true">
                  <div class="sc-classic-fallback-radar"></div>
                  <div class="sc-classic-fallback-bar">
                    <span></span><span></span><span></span><span></span>
                  </div>
                </div>`
          }
        </div>
        <div class="sc-card-body">
          <span class="sc-card-pill">${esc(chooserText(lang, 'classicTag'))}</span>
          <h2 class="sc-card-title">${esc(chooserText(lang, 'classicTitle'))}</h2>
          <p class="sc-card-desc">${esc(chooserText(lang, 'classicDesc'))}</p>
          <div class="sc-card-cta-row">
            <span class="sc-card-cta">
              <span>${esc(classicCtaLabel)}</span>
              ${snap.launchingClassic || cardsDisabledForBoot ? '' : `<span aria-hidden="true">${arrow}</span>`}
            </span>
            <kbd class="sc-kbd" aria-hidden="true">2</kbd>
          </div>
        </div>
      </button>
    </main>
  `;

  const headerHeading = needsEngineSetup
    ? `<p class="sc-subtitle">${esc(chooserText(lang, 'firstRunBadge'))}</p>`
    : `<h1 class="sc-subtitle">${esc(chooserText(lang, 'subtitle'))}</h1>`;

  container.innerHTML = `
    <header class="sc-header">
      <div class="sc-brand">
        <img src="/assets/title_logo.png" alt="VERA20K" class="brand-logo-aurora" />
        <span class="sc-brand-divider" aria-hidden="true"></span>
        ${headerHeading}
      </div>
      <div class="sc-header-actions">
        <button
          id="chooser-lang-btn"
          type="button"
          data-sc-action="lang"
          class="sc-lang-btn btn-steel"
          aria-haspopup="menu"
          aria-expanded="${langMenuOpen ? 'true' : 'false'}"
          title="${esc(langMeta.nativeLabel)}"
        >
          ${renderFlagSvg(uiLangFlagCode(lang), { width: 18, height: 12 })}
          <span>${esc(langMeta.shortLabel)}</span>
        </button>
      </div>
    </header>

    ${bodyHtml}

    <footer class="sc-footer">
      <div class="sc-status-group">
        <span class="sc-status-pill">
          <span class="sc-status-dot ${statusDotClass}" aria-hidden="true"></span>
          <span>${esc(statusLabel)}</span>
        </span>
        ${
          readyForClassic
            ? `<span class="sc-mod-chip">${esc(formatModChipLabel(lang, snap.activeMod))}</span>`
            : ''
        }
      </div>
      <div class="sc-footer-actions">
        ${
          needsEngineSetup
            ? `<button type="button" data-sc-action="enter-launcher" class="sc-skip-btn" ${snap.launchingClassic ? 'disabled' : ''}>${esc(chooserText(lang, 'skipToLauncher'))} ${arrow}</button>`
            : ''
        }
        ${
          showUpdatePill
            ? `<button type="button" data-sc-action="update" class="sc-update-pill" ${snap.launchingClassic ? 'disabled' : ''}>${esc(
                chooserText(lang, 'updateAvailable', {
                  ver: snap.updateBadgeLabel.replace(/^↑\s*/, ''),
                })
              )}</button>`
            : ''
        }
        <button type="button" data-sc-action="open-settings" class="sc-settings-btn" ${snap.launchingClassic ? 'disabled' : ''}>
          ${esc(chooserText(lang, 'settings'))}
        </button>
      </div>
    </footer>
  `;

  if (prevFocusId) {
    const restored = container.querySelector<HTMLElement>(`#${CSS.escape(prevFocusId)}`);
    if (restored && !restored.hasAttribute('disabled')) {
      restored.focus({ preventScroll: true });
    }
  } else if (prevFocusAction) {
    const restored = container.querySelector<HTMLElement>(
      `[data-sc-action="${CSS.escape(prevFocusAction)}"]`
    );
    if (restored && !restored.hasAttribute('disabled')) {
      restored.focus({ preventScroll: true });
    }
  }

  if (!wiredContainer.has(container)) {
    wiredContainer.add(container);
    container.addEventListener('click', (ev) => {
      const target = (ev.target as HTMLElement | null)?.closest<HTMLElement>('[data-sc-action]');
      if (!target || !latestHandlers || target.hasAttribute('disabled')) return;
      const action = target.dataset.scAction;
      if (action === 'enter-launcher') latestHandlers.onEnterLauncher();
      else if (action === 'launch-classic') latestHandlers.onLaunchClassic();
      else if (action === 'install-engine') latestHandlers.onInstallEngine();
      else if (action === 'open-website') latestHandlers.onOpenWebsite();
      else if (action === 'recheck-install') latestHandlers.onRecheckInstall();
      else if (action === 'cancel-download') latestHandlers.onCancelDownload();
      else if (action === 'locate-engine') latestHandlers.onLocateEngine();
      else if (action === 'pick-ra2') latestHandlers.onPickRa2Folder();
      else if (action === 'open-settings') latestHandlers.onOpenSettings();
      else if (action === 'update') latestHandlers.onOpenUpdate();
      else if (action === 'lang') latestHandlers.onToggleLangMenu(target);
    });
  }
}

export function patchClassicMenuPreviewDom(
  container: HTMLElement,
  previewUrl: string | null
): void {
  const art = container.querySelector<HTMLElement>('#sc-classic-card-art');
  if (!art) return;
  const existingImg = art.querySelector<HTMLImageElement>('#sc-classic-preview-img');
  if (previewUrl) {
    if (existingImg) {
      if (existingImg.getAttribute('src') !== previewUrl) {
        existingImg.src = previewUrl;
      }
      return;
    }
    const img = document.createElement('img');
    img.id = 'sc-classic-preview-img';
    img.src = previewUrl;
    img.alt = '';
    img.className = 'sc-card-img sc-card-img--classic';
    const fallback = art.querySelector('#sc-classic-preview-fallback');
    if (fallback) fallback.replaceWith(img);
    else art.prepend(img);
  } else if (existingImg) {
    const fallback = document.createElement('div');
    fallback.id = 'sc-classic-preview-fallback';
    fallback.className = 'sc-classic-fallback';
    fallback.setAttribute('aria-hidden', 'true');
    fallback.innerHTML =
      '<div class="sc-classic-fallback-radar"></div><div class="sc-classic-fallback-bar"><span></span><span></span><span></span><span></span></div>';
    existingImg.replaceWith(fallback);
  }
}

export function updateChooserDownloadProgressDom(
  progress: InstallerDownloadProgress,
  lang: UiLang
): void {
  const titleEl = document.getElementById('sc-download-title');
  const detailEl = document.getElementById('sc-download-detail');
  const barEl = document.getElementById('sc-download-bar');
  if (!titleEl || !detailEl || !barEl) return;
  const pct = Math.min(100, Math.max(0, Math.round(progress.percent)));
  titleEl.textContent =
    progress.phase === 'verifying'
      ? chooserText(lang, 'verifyingEngine')
      : chooserText(lang, 'downloadingEngine');
  detailEl.textContent =
    progress.totalBytes > 0
      ? `${formatBytesMb(progress.downloadedBytes)} / ${formatBytesMb(progress.totalBytes)} (${pct}%)`
      : progress.filename || 'VERA20K';
  barEl.style.width = `${pct}%`;
}
