import type { UiLang } from '../i18n/translations';
import { state } from '../state/store';

const languages = ['en', 'zh-CN', 'zh-TW', 'de', 'es', 'pt-BR', 'ru', 'ko', 'ar', 'th', 'vi', 'tr', 'sv'] as const satisfies readonly UiLang[];
const labels = {
  presets: ['Presets', '预设', '預設', 'Vorlagen', 'Ajustes', 'Predefinições', 'Наборы', '프리셋', 'إعدادات مسبقة', 'ชุดตั้งค่า', 'Bộ thiết lập', 'Hazır ayarlar', 'Förval'],
  name: ['Preset name', '预设名称', '預設名稱', 'Name der Vorlage', 'Nombre del ajuste', 'Nome da predefinição', 'Название набора', '프리셋 이름', 'اسم الإعداد', 'ชื่อชุดตั้งค่า', 'Tên bộ thiết lập', 'Ayar adı', 'Namn på förval'],
  save: ['Save', '保存', '儲存', 'Speichern', 'Guardar', 'Salvar', 'Сохранить', '저장', 'حفظ', 'บันทึก', 'Lưu', 'Kaydet', 'Spara'],
  remove: ['Delete', '删除', '刪除', 'Löschen', 'Eliminar', 'Excluir', 'Удалить', '삭제', 'حذف', 'ลบ', 'Xóa', 'Sil', 'Ta bort'],
  reset: ['Reset', '重置', '重設', 'Zurücksetzen', 'Restablecer', 'Redefinir', 'Сбросить', '초기화', 'إعادة ضبط', 'รีเซ็ต', 'Đặt lại', 'Sıfırla', 'Återställ'],
  restore: ['Restore defaults', '恢复默认值', '還原預設值', 'Standardwerte', 'Restaurar valores', 'Restaurar padrões', 'По умолчанию', '기본값 복원', 'استعادة الإعدادات الافتراضية', 'คืนค่าเริ่มต้น', 'Khôi phục mặc định', 'Varsayılana dön', 'Återställ standard'],
  cheats: ['Cheats', '作弊', '作弊', 'Cheats', 'Trucos', 'Trapaças', 'Читы', '치트', 'الغش', 'สูตรโกง', 'Gian lận', 'Hileler', 'Fusk'],
  yourRules: ['Your rules', '我的规则', '我的規則', 'Eigene Regeln', 'Tus reglas', 'Suas regras', 'Свои правила', '내 규칙', 'قواعدك', 'กฎของคุณ', 'Luật của bạn', 'Kuralların', 'Dina regler'],
  hostRules: ['Host rules', '房主规则', '房主規則', 'Host-Regeln', 'Reglas del anfitrión', 'Regras do anfitrião', 'Правила хоста', '방장 규칙', 'قواعد المضيف', 'กฎของเจ้าห้อง', 'Luật chủ phòng', 'Oda kuralları', 'Värdens regler'],
  offline: ['Offline rules', '单机规则', '單機規則', 'Offline-Regeln', 'Reglas sin conexión', 'Regras offline', 'Правила офлайн', '오프라인 규칙', 'قواعد اللعب دون اتصال', 'กฎออฟไลน์', 'Luật ngoại tuyến', 'Çevrimdışı kurallar', 'Offlineregler'],
  menu: ['In-game menu', '游戏内菜单', '遊戲內選單', 'Spielmenü', 'Menú del juego', 'Menu do jogo', 'Меню игры', '게임 메뉴', 'قائمة اللعبة', 'เมนูในเกม', 'Menu trong game', 'Oyun içi menü', 'Spelmeny'],
  find: ['Find a setting', '查找设置', '搜尋設定', 'Einstellung suchen', 'Buscar un ajuste', 'Buscar configuração', 'Найти настройку', '설정 검색', 'بحث في الإعدادات', 'ค้นหาการตั้งค่า', 'Tìm cài đặt', 'Ayar ara', 'Sök inställning'],
  noResults: ['No matches', '无匹配项', '無符合項目', 'Keine Treffer', 'Sin resultados', 'Sem resultados', 'Ничего не найдено', '결과 없음', 'لا توجد نتائج', 'ไม่พบผลลัพธ์', 'Không có kết quả', 'Eşleşme yok', 'Inga träffar'],
  advanced: ['Advanced', '高级', '進階', 'Erweitert', 'Avanzado', 'Avançado', 'Дополнительно', '고급', 'متقدم', 'ขั้นสูง', 'Nâng cao', 'Gelişmiş', 'Avancerat'],
  launcher: ['Launcher', '启动器', '啟動器', 'Launcher', 'Lanzador', 'Inicializador', 'Лаунчер', '런처', 'المشغّل', 'ตัวเปิดเกม', 'Trình khởi chạy', 'Başlatıcı', 'Startprogram'],
  setup: ['Game setup', '游戏安装', '遊戲安裝', 'Spiel einrichten', 'Configurar juego', 'Configurar jogo', 'Установка игры', '게임 설정', 'إعداد اللعبة', 'ตั้งค่าเกม', 'Thiết lập game', 'Oyun kurulumu', 'Spelinstallation'],
  back: ['Back', '返回', '返回', 'Zurück', 'Volver', 'Voltar', 'Назад', '뒤로', 'رجوع', 'กลับ', 'Quay lại', 'Geri', 'Tillbaka'],
  next: ['Next', '下一步', '下一步', 'Weiter', 'Siguiente', 'Próximo', 'Далее', '다음', 'التالي', 'ถัดไป', 'Tiếp', 'İleri', 'Nästa'],
  retry: ['Try again', '重试', '重試', 'Erneut versuchen', 'Reintentar', 'Tentar novamente', 'Повторить', '다시 시도', 'أعد المحاولة', 'ลองอีกครั้ง', 'Thử lại', 'Yeniden dene', 'Försök igen'],
  ready: ['Ready to play', '可以开始游戏', '可以開始遊戲', 'Spielbereit', 'Listo para jugar', 'Pronto para jogar', 'Всё готово', '플레이 준비 완료', 'جاهز للعب', 'พร้อมเล่น', 'Sẵn sàng chơi', 'Oynamaya hazır', 'Redo att spela'],
  remember: ['Saved for this mode', '仅为此模式保存', '僅為此模式儲存', 'Für diesen Modus gespeichert', 'Guardado para este modo', 'Salvo para este modo', 'Сохранено для режима', '이 모드에 저장됨', 'حُفظ لهذا النمط', 'บันทึกสำหรับโหมดนี้', 'Đã lưu cho chế độ này', 'Bu mod için kaydedildi', 'Sparat för detta läge'],
  settingsInMode: ['Change match settings in', '对局设置位于', '對戰設定位於', 'Spieleinstellungen unter', 'Ajustes de partida en', 'Ajustes de partida em', 'Настройки матча в', '대전 설정 위치', 'تغيير إعدادات المباراة في', 'ตั้งค่าการแข่งขันใน', 'Cài đặt trận đấu tại', 'Maç ayarlarını buradan değiştir', 'Ändra matchinställningar i'],
  recommended: ['Recommended', '推荐', '推薦', 'Empfohlen', 'Recomendado', 'Recomendado', 'Рекомендуется', '추천', 'موصى به', 'แนะนำ', 'Đề xuất', 'Önerilen', 'Rekommenderas'],
  custom: ['Custom', '自定义', '自訂', 'Eigene', 'Personalizado', 'Personalizado', 'Свои', '사용자 설정', 'مخصص', 'กำหนดเอง', 'Tùy chỉnh', 'Özel', 'Anpassad'],
  competitive: ['Competitive', '竞技', '競技', 'Wettkampf', 'Competitivo', 'Competitivo', 'Соревнование', '경쟁', 'تنافسي', 'แข่งขัน', 'Thi đấu', 'Rekabetçi', 'Tävling'],
  chaos: ['Fast Chaos', '极速狂潮', '極速狂潮', 'Schnelles Chaos', 'Caos rápido', 'Caos rápido', 'Быстрый хаос', '빠른 혼돈', 'فوضى سريعة', 'ศึกตะลุมบอนความเร็วสูง', 'Hỗn chiến tốc độ cao', 'Hızlı kaos', 'Snabbt kaos'],
  noSw: ['No superweapons', '禁用超级武器', '停用超級武器', 'Keine Superwaffen', 'Sin superarmas', 'Sem superarmas', 'Без супероружия', '슈퍼무기 없음', 'بلا أسلحة خارقة', 'ไม่มีอาวุธพิเศษ', 'Không siêu vũ khí', 'Süper silah yok', 'Inga supervapen'],
  undo: ['Undo', '撤销', '復原', 'Rückgängig', 'Deshacer', 'Desfazer', 'Отменить', '실행 취소', 'تراجع', 'เลิกทำ', 'Hoàn tác', 'Geri al', 'Ångra'],
  home: ['Home', '主页', '首頁', 'Startseite', 'Inicio', 'Início', 'Главная', '홈', 'الرئيسية', 'หน้าหลัก', 'Trang chính', 'Ana sayfa', 'Hem'],
  play: ['Choose how to play', '选择游戏方式', '選擇遊戲方式', 'Spielart wählen', 'Elige cómo jugar', 'Escolha como jogar', 'Выберите режим', '게임 모드 선택', 'اختر طريقة اللعب', 'เลือกวิธีเล่น', 'Chọn cách chơi', 'Oyun modunu seç', 'Välj spelläge'],
  missions: ['Play story missions', '体验剧情任务', '體驗劇情任務', 'Story-Missionen spielen', 'Juega misiones de historia', 'Jogue missões da história', 'Сюжетные миссии', '스토리 임무 플레이', 'العب مهام القصة', 'เล่นภารกิจเนื้อเรื่อง', 'Chơi nhiệm vụ cốt truyện', 'Hikâye görevlerini oyna', 'Spela berättelseuppdrag'],
  computer: ['Battle the computer', '与电脑对战', '與電腦對戰', 'Gegen den Computer spielen', 'Enfréntate a la IA', 'Enfrente o computador', 'Бой с компьютером', '컴퓨터와 대전', 'العب ضد الكمبيوتر', 'สู้กับคอมพิวเตอร์', 'Đấu với máy', 'Bilgisayara karşı oyna', 'Spela mot datorn'],
  online: ['Host or join a game', '创建或加入房间', '建立或加入房間', 'Spiel erstellen oder beitreten', 'Crea o únete a una partida', 'Crie ou entre numa partida', 'Создать игру или присоединиться', '방 만들기 또는 참가', 'أنشئ مباراة أو انضم إليها', 'สร้างหรือเข้าร่วมห้อง', 'Tạo hoặc tham gia phòng', 'Oyun kur veya katıl', 'Skapa eller gå med i spel'],
  getGame: ['Get VERA20k', '下载 VERA20k', '下載 VERA20k', 'VERA20k laden', 'Descargar VERA20k', 'Baixar VERA20k', 'Скачать VERA20k', 'VERA20k 다운로드', 'تنزيل VERA20k', 'ดาวน์โหลด VERA20k', 'Tải VERA20k', 'VERA20k indir', 'Hämta VERA20k'],
  gameFiles: ['Original game folder', '原版游戏文件夹', '原版遊戲資料夾', 'Original-Spielordner', 'Carpeta del juego original', 'Pasta do jogo original', 'Папка оригинальной игры', '원본 게임 폴더', 'مجلد اللعبة الأصلية', 'โฟลเดอร์เกมต้นฉบับ', 'Thư mục game gốc', 'Orijinal oyun klasörü', 'Originalspelets mapp'],
  chooseFolder: ['Choose the Yuri’s Revenge folder containing ra2.mix and ra2md.mix.', '选择含 ra2.mix 和 ra2md.mix 的《尤里的复仇》文件夹。', '選擇含 ra2.mix 和 ra2md.mix 的《尤里的復仇》資料夾。', 'Wähle den Ordner von Yuris Rache mit ra2.mix und ra2md.mix.', 'Elige la carpeta de Yuri’s Revenge con ra2.mix y ra2md.mix.', 'Selecione a pasta de Yuri’s Revenge com ra2.mix e ra2md.mix.', 'Выберите папку Yuri’s Revenge с ra2.mix и ra2md.mix.', 'ra2.mix와 ra2md.mix가 있는 유리의 복수 폴더를 선택하세요.', 'اختر مجلد Yuri’s Revenge الذي يحتوي على ra2.mix وra2md.mix.', 'เลือกโฟลเดอร์ Yuri’s Revenge ที่มี ra2.mix และ ra2md.mix', 'Chọn thư mục Yuri’s Revenge chứa ra2.mix và ra2md.mix.', 'ra2.mix ve ra2md.mix içeren Yuri’s Revenge klasörünü seç.', 'Välj mappen för Yuri’s Revenge med ra2.mix och ra2md.mix.'],
  gameApp: ['VERA20k application', 'VERA20k 程序', 'VERA20k 程式', 'VERA20k-Programm', 'Aplicación VERA20k', 'Aplicativo VERA20k', 'Приложение VERA20k', 'VERA20k 앱', 'تطبيق VERA20k', 'โปรแกรม VERA20k', 'Ứng dụng VERA20k', 'VERA20k uygulaması', 'Programmet VERA20k'],
  missing: ['Missing', '缺少', '缺少', 'Fehlt', 'Falta', 'Faltando', 'Нет', '없음', 'مفقود', 'ไม่พบ', 'Đang thiếu', 'Eksik', 'Saknas'],
  sharedOffline: ['Applies to Campaign and Skirmish', '同时影响战役和遭遇战', '同時影響戰役和遭遇戰', 'Gilt für Kampagne und Gefecht', 'Afecta a campaña y escaramuza', 'Afeta campanha e escaramuça', 'Для кампании и схватки', '캠페인과 전투에 적용', 'ينطبق على الحملة والمناوشات', 'ใช้กับแคมเปญและการปะทะ', 'Áp dụng cho chiến dịch và giao tranh', 'Sefer ve çatışma için geçerli', 'Gäller kampanj och skärmytsling'],
  direct: ['Only when starting from the game’s own menu', '仅用于从游戏内菜单开始的游戏', '僅適用於從遊戲內選單開始的遊戲', 'Nur beim Start über das Spielmenü', 'Solo al iniciar desde el menú del juego', 'Só ao iniciar pelo menu do jogo', 'Только при запуске из меню игры', '게임 메뉴에서 시작할 때만 적용', 'عند البدء من قائمة اللعبة فقط', 'เมื่อเริ่มจากเมนูเกมเท่านั้น', 'Chỉ khi bắt đầu từ menu trong game', 'Sadece oyun menüsünden başlatırken', 'Bara vid start från spelmenyn'],
  shortcuts: ['Quick actions', '快速操作', '快速操作', 'Schnellzugriff', 'Acciones rápidas', 'Ações rápidas', 'Быстрые действия', '빠른 작업', 'إجراءات سريعة', 'คำสั่งด่วน', 'Thao tác nhanh', 'Hızlı işlemler', 'Snabbåtgärder'],
  selectMap: ['Choose a map', '选择地图', '選擇地圖', 'Karte auswählen', 'Elige un mapa', 'Escolha um mapa', 'Выбрать карту', '맵 선택', 'اختر خريطة', 'เลือกแผนที่', 'Chọn bản đồ', 'Harita seç', 'Välj karta'],
  spawns: ['Start positions', '出生点', '出生點', 'Startpositionen', 'Posiciones iniciales', 'Posições iniciais', 'Стартовые позиции', '시작 위치', 'مواقع البداية', 'จุดเริ่มต้น', 'Vị trí xuất phát', 'Başlangıç konumları', 'Startpositioner'],
} as const satisfies Record<string, readonly string[] & { length: typeof languages.length }>;

export function playText(key: keyof typeof labels, language = state.lang): string {
  const values = labels[key];
  return values[languages.indexOf(language)] ?? values[0];
}
