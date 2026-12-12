import type { UiLang } from '../i18n/translations';

// The engine supplies option labels and help in the launcher's language.
// These are the surrounding controls and the extra Sound dialog labels.
const english = ['Game Options', 'Quick settings', 'Display', 'Audio', 'Gameplay', 'Interface', 'Controls',
  'Keyboard', 'General', 'Extensions', 'Experimental', 'Apply', 'Discard', 'In-game music', 'Playback',
  'Music volume', 'Sound effects', 'Voice volume', 'Normal', 'Shuffle', 'Repeat', 'Saved', 'Reload', 'Hard', 'Unlimited'] as const;
type Text = typeof english[number];
type Row = { [K in keyof typeof english as K extends `${number}` ? K : never]: string };
const text: Record<UiLang, Row & readonly string[]> = {
  en: english,
  'zh-CN': ['游戏选项','常用设置','显示','音频','游戏','界面','操作','键盘','常规','扩展','实验功能','应用','撤销','游戏内音乐','播放模式','音乐音量','音效音量','语音音量','正常','随机','重复','已保存','重新加载', '困难', '无限制'],
  'zh-TW': ['遊戲選項','常用設定','顯示','音訊','遊戲','介面','操作','鍵盤','一般','擴充','實驗功能','套用','捨棄','遊戲內音樂','播放模式','音樂音量','音效音量','語音音量','正常','隨機','重複','已儲存','重新載入', '困難', '無限制'],
  de: ['Spieloptionen','Schnelleinstellungen','Anzeige','Audio','Spiel','Oberfläche','Steuerung','Tastatur','Allgemein','Erweiterungen','Experimentell','Übernehmen','Verwerfen','Spielmusik','Wiedergabe','Musiklautstärke','Effekte','Stimmen','Normal','Zufällig','Wiederholen','Gespeichert','Neu laden', 'Schwer', 'Unbegrenzt'],
  es: ['Opciones del juego','Ajustes rápidos','Pantalla','Audio','Juego','Interfaz','Controles','Teclado','General','Extensiones','Experimental','Aplicar','Descartar','Música del juego','Reproducción','Música','Efectos','Voces','Normal','Aleatorio','Repetir','Guardado','Recargar', 'Difícil', 'Sin límite'],
  'pt-BR': ['Opções do jogo','Ajustes rápidos','Vídeo','Áudio','Jogo','Interface','Controles','Teclado','Geral','Extensões','Experimental','Aplicar','Descartar','Música no jogo','Reprodução','Música','Efeitos','Vozes','Normal','Aleatório','Repetir','Salvo','Recarregar', 'Difícil', 'Sem limite'],
  ru: ['Параметры игры','Быстрые настройки','Экран','Звук','Игра','Интерфейс','Управление','Клавиатура','Общие','Расширения','Эксперименты','Применить','Отменить','Музыка в игре','Воспроизведение','Музыка','Эффекты','Голоса','Обычно','Случайно','Повтор','Сохранено','Обновить', 'Сложно', 'Без ограничений'],
  ko: ['게임 옵션','빠른 설정','화면','오디오','게임','인터페이스','조작','키보드','일반','확장','실험 기능','적용','취소','게임 음악','재생','음악 음량','효과음','음성','일반','무작위','반복','저장됨','새로 고침', '어려움', '무제한'],
  ar: ['خيارات اللعبة','إعدادات سريعة','الشاشة','الصوت','اللعب','الواجهة','التحكم','لوحة المفاتيح','عام','الإضافات','تجريبي','تطبيق','تجاهل','موسيقى اللعبة','التشغيل','الموسيقى','المؤثرات','الأصوات','عادي','عشوائي','تكرار','تم الحفظ','إعادة تحميل', 'صعب', 'بلا حدود'],
  th: ['ตัวเลือกเกม','ตั้งค่าด่วน','หน้าจอ','เสียง','การเล่น','อินเทอร์เฟซ','การควบคุม','แป้นพิมพ์','ทั่วไป','ส่วนขยาย','ทดลอง','ใช้','ยกเลิก','เพลงในเกม','การเล่นเพลง','ระดับเพลง','เอฟเฟกต์เสียง','เสียงพูด','ปกติ','สุ่ม','ซ้ำ','บันทึกแล้ว','โหลดใหม่', 'ยาก', 'ไม่จำกัด'],
  vi: ['Tùy chọn trò chơi','Cài đặt nhanh','Hiển thị','Âm thanh','Trò chơi','Giao diện','Điều khiển','Bàn phím','Chung','Tiện ích','Thử nghiệm','Áp dụng','Hủy','Nhạc trong game','Phát nhạc','Âm lượng nhạc','Hiệu ứng','Giọng nói','Bình thường','Ngẫu nhiên','Lặp lại','Đã lưu','Tải lại', 'Khó', 'Không giới hạn'],
  tr: ['Oyun seçenekleri','Hızlı ayarlar','Görüntü','Ses','Oynanış','Arayüz','Kontroller','Klavye','Genel','Eklentiler','Deneysel','Uygula','Vazgeç','Oyun müziği','Çalma','Müzik','Efektler','Konuşma','Normal','Karışık','Tekrarla','Kaydedildi','Yenile', 'Zor', 'Sınırsız'],
  sv: ['Spelalternativ','Snabbinställningar','Bild','Ljud','Spel','Gränssnitt','Kontroller','Tangentbord','Allmänt','Tillägg','Experimentellt','Verkställ','Ångra','Musik i spelet','Uppspelning','Musik','Ljudeffekter','Röster','Normal','Blanda','Upprepa','Sparat','Läs om', 'Svår', 'Obegränsat'],
};

export function gameText(lang: UiLang, key: Text): string {
  return text[lang]?.[english.indexOf(key)] ?? key;
}
