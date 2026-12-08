import type { BackdropMode } from '../earth/spinningEarth';
import type { EngineRunningState, ProbeResult, RetailArchiveStatus } from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export type PreflightLevel = 'ready' | 'warning' | 'missing' | 'running';

export interface PreflightItem {
  label: string;
  ok: boolean;
  detail: string;
}

export interface PreflightStatus {
  level: PreflightLevel;
  pillLabel: string;
  summary: string;
  missingRequiredArchives: string[];
  items: PreflightItem[];
}

export interface PreflightEngineSnapshot {
  veraBin: string | null;
  ra2Dir: string | null;
  ra2Valid: boolean;
  versionStr: string | null;
  liveProbeJson: ProbeResult | null;
  retailArchives: RetailArchiveStatus[];
  running: EngineRunningState | null;
  backdropMode: BackdropMode;
  backdropPaused: boolean;
}

function escHtml(s: string): string {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

export function computePreflightStatus(
  engine: PreflightEngineSnapshot,
  activeMod: string | null,
  lang: UiLang
): PreflightStatus {
  const L = <T>(en: T, zhStr: T, de: T, th?: T, vi?: T): T => pickLang(lang, en, zhStr, de, th, vi);
  const missingReq = engine.retailArchives
    .filter((a) => a.required && !a.present)
    .map((a) => a.filename);
  const items: PreflightItem[] = [
    {
      label: L('VERA20k Engine', 'VERA20k 引擎', 'VERA20k-Engine', 'เอนจิน VERA20k', 'Engine VERA20k'),
      ok: Boolean(engine.veraBin),
      detail: engine.veraBin
        ? engine.versionStr || L('Configured', '已配置', 'Konfiguriert', 'ตั้งค่าแล้ว', 'Đã cấu hình')
        : L('Binary not configured', '未配置可执行文件', 'Programmdatei nicht festgelegt', 'ยังไม่ได้ตั้งค่าไฟล์โปรแกรม', 'Chưa chọn tệp thực thi'),
    },
    {
      label: L('Retail Assets (ra2_dir)', '原版资产 (ra2_dir)', 'Original-Dateien (ra2_dir)', 'ไฟล์เกมต้นฉบับ (ra2_dir)', 'Tài nguyên gốc (ra2_dir)'),
      ok: engine.ra2Valid && missingReq.length === 0,
      detail: !engine.ra2Dir
        ? L('Folder not selected', '未选择目录', 'Ordner nicht gewählt', 'ยังไม่ได้เลือกโฟลเดอร์', 'Chưa chọn thư mục')
        : !engine.ra2Valid
          ? L('Missing ra2md.mix', '缺少 ra2md.mix', 'ra2md.mix fehlt', 'ไม่พบ ra2md.mix', 'Thiếu ra2md.mix')
          : missingReq.length > 0
            ? L(
                `Missing ${missingReq.join(', ')}`,
                `缺少 ${missingReq.join(', ')}`,
                `Fehlt: ${missingReq.join(', ')}`,
                `ขาดไฟล์ ${missingReq.join(', ')}`,
                `Thiếu ${missingReq.join(', ')}`
              )
            : L('All required .mix verified', '全部核心 .mix 就绪', 'Alle nötigen .mix geprüft', 'ตรวจไฟล์ .mix ครบแล้ว', 'Đủ mọi tệp .mix cần thiết'),
    },
    {
      label: L('Active Mod', '模组状态', 'Aktiver Mod', 'ม็อดที่ใช้งาน', 'Bản Mod đang bật'),
      ok: !activeMod || Boolean(engine.liveProbeJson),
      detail: activeMod || L('Vanilla YR', '原版尤里的复仇', 'Original YR', 'YR ต้นฉบับ', 'YR nguyên bản'),
    },
    {
      label: L('8K Orbital Backdrop', '8K 轨道背景', '8K-Orbit-Hintergrund', 'พื้นหลังโลก 8K', 'Nền địa cầu 8K'),
      ok: true,
      detail:
        engine.backdropMode === 'static'
          ? L('Static', '静态节能', 'Statisch', 'ภาพนิ่ง', 'Tĩnh')
          : engine.backdropPaused
            ? L('Paused (0 FPS)', '已暂停 (0 FPS)', 'Pausiert (0 FPS)', 'หยุดชั่วคราว (0 FPS)', 'Tạm dừng (0 FPS)')
            : engine.backdropMode === 'low-power'
              ? L('Low-Power (20 FPS)', '低功耗 (20 FPS)', 'Energiesparmodus (20 FPS)', 'ประหยัดพลังงาน (20 FPS)', 'Tiết kiệm điện (20 FPS)')
              : L('Full 8K (60 FPS)', '全画质 (60 FPS)', 'Volle 8K (60 FPS)', 'เต็มความละเอียด 8K (60 FPS)', 'Đầy đủ 8K (60 FPS)'),
    },
  ];

  if (engine.running) {
    return {
      level: 'running',
      pillLabel: L(
        `Running · PID ${engine.running.pid}`,
        `运行中 · PID ${engine.running.pid}`,
        `Läuft · PID ${engine.running.pid}`,
        `กำลังทำงาน · PID ${engine.running.pid}`,
        `Đang chạy · PID ${engine.running.pid}`
      ),
      summary: engine.running.label,
      missingRequiredArchives: missingReq,
      items,
    };
  }

  if (!engine.veraBin || !engine.ra2Valid) {
    return {
      level: 'missing',
      pillLabel: L('Setup Needed', '需要配置引擎', 'Einrichtung nötig', 'ต้องตั้งค่าก่อนเริ่ม', 'Cần thiết lập'),
      summary: !engine.veraBin
        ? L('Select your vera20k executable', '请指定 vera20k 可执行文件', 'Wähle deine vera20k-Programmdatei', 'เลือกไฟล์โปรแกรม vera20k ของคุณ', 'Hãy chọn tệp thực thi vera20k')
        : L(
            'Select retail RA2/YR folder containing ra2md.mix',
            '请选择包含 ra2md.mix 的原版目录',
            'Wähle den Original-RA2/YR-Ordner mit ra2md.mix',
            'เลือกโฟลเดอร์เกม RA2/YR ที่มีไฟล์ ra2md.mix',
            'Hãy chọn thư mục RA2/YR gốc có chứa ra2md.mix'
          ),
      missingRequiredArchives: missingReq,
      items,
    };
  }

  if (missingReq.length > 0) {
    return {
      level: 'warning',
      pillLabel: L(
        `Missing ${missingReq.length} .mix`,
        `缺少 ${missingReq.length} 个 .mix`,
        `${missingReq.length} .mix fehlen`,
        `ขาด ${missingReq.length} ไฟล์ .mix`,
        `Thiếu ${missingReq.length} tệp .mix`
      ),
      summary: L(
        `Missing required archives: ${missingReq.join(', ')}`,
        `缺少核心资源文件：${missingReq.join(', ')}`,
        `Erforderliche Archive fehlen: ${missingReq.join(', ')}`,
        `ขาดไฟล์สำคัญที่ต้องใช้: ${missingReq.join(', ')}`,
        `Thiếu tệp lưu trữ bắt buộc: ${missingReq.join(', ')}`
      ),
      missingRequiredArchives: missingReq,
      items,
    };
  }

  return {
    level: 'ready',
    pillLabel: L('Engine Ready', '引擎就绪', 'Engine bereit', 'เอนจินพร้อม', 'Engine sẵn sàng'),
    summary: L(
      'VERA20k binary and retail assets verified',
      '引擎与原版资产均已通过预检',
      'VERA20k-Datei und Originaldateien geprüft',
      'ตรวจสอบไฟล์ VERA20k และข้อมูลเกมต้นฉบับเรียบร้อย',
      'Đã xác minh tệp VERA20k và tài nguyên gốc'
    ),
    missingRequiredArchives: [],
    items,
  };
}

export function renderPreflightBannerHtml(
  lang: UiLang,
  engine: PreflightEngineSnapshot,
  isTauri: boolean,
  dismissed: boolean
): string {
  if (!isTauri || dismissed) return '';
  if (engine.veraBin && engine.ra2Valid) return '';
  const L = <T>(en: T, zhStr: T, de: T, th?: T, vi?: T): T => pickLang(lang, en, zhStr, de, th, vi);
  const binOk = Boolean(engine.veraBin);
  const ra2Ok = Boolean(engine.ra2Valid);

  return `
    <div id="preflight-setup-banner" class="shrink-0 mb-3 glass-modal rounded-[4px] border-[#f59e0b]/50 px-4 py-3 flex flex-wrap items-center justify-between gap-3 text-xs">
      <div class="space-y-1 min-w-0">
        <div class="flex items-center gap-2 flex-wrap">
          <span class="w-2 h-2 rounded-full bg-[#f59e0b] shadow-[0_0_8px_#f59e0b]"></span>
          <span class="font-bold uppercase tracking-wider text-[#fde68a]">${escHtml(
            L('First-Run Setup — Ready in 60 Seconds', '首次启动配置向导 — 60 秒就绪', 'Ersteinrichtung — in 60 Sekunden bereit', 'ตั้งค่าครั้งแรก — พร้อมเล่นใน 60 วินาที', 'Thiết lập lần đầu — Sẵn sàng trong 60 giây')
          )}</span>
          <span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] ${
            binOk ? 'bg-[#0d3220] text-[#5ef0a2]' : 'bg-[#2a170b] text-[#fbbf24]'
          }">${escHtml(
            binOk
              ? L('1. Engine ✓', '1. 引擎 ✓', '1. Engine ✓', '1. เอนจิน ✓', '1. Engine ✓')
              : L('1. Missing vera20k', '1. 缺少 vera20k', '1. vera20k fehlt', '1. ยังไม่มี vera20k', '1. Thiếu vera20k')
          )}</span>
          <span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] ${
            ra2Ok ? 'bg-[#0d3220] text-[#5ef0a2]' : 'bg-[#2a170b] text-[#fbbf24]'
          }">${escHtml(
            ra2Ok
              ? L('2. RA2 Folder ✓', '2. 原版目录 ✓', '2. RA2-Ordner ✓', '2. โฟลเดอร์ RA2 ✓', '2. Thư mục RA2 ✓')
              : L('2. Missing ra2_dir', '2. 缺少 ra2_dir', '2. ra2_dir fehlt', '2. ยังไม่มี ra2_dir', '2. Thiếu ra2_dir')
          )}</span>
        </div>
        <p class="text-[#b8d4f2]">${escHtml(
          L(
            "Click Auto-Detect to scan Steam / EA / GOG / local folders, or drag and drop your retail Yuri's Revenge folder onto this window.",
            '点击“自动检测”扫描 Steam / EA / GOG / 本地目录，或直接将原版《尤里的复仇》文件夹拖放到窗口中。',
            'Klicke auf „Automatisch erkennen“, um Steam / EA / GOG / lokale Ordner zu scannen, oder ziehe deinen Yuris-Rache-Ordner direkt in dieses Fenster.',
            "คลิก “ตรวจหาอัตโนมัติ” เพื่อค้นหาใน Steam / EA / GOG / โฟลเดอร์เครื่อง หรือลากโฟลเดอร์เกม Yuri's Revenge มาวางบนหน้าต่างนี้",
            "Nhấn “Tự động dò” để quét thư mục Steam / EA / GOG / trên máy, hoặc kéo thả thư mục Yuri's Revenge gốc vào cửa sổ này."
          )
        )}</p>
      </div>
      <div class="flex flex-wrap items-center gap-1.5 shrink-0">
        <button id="pf-autodetect-btn" class="btn-amber h-7 px-3 rounded-[2px] font-bold uppercase cursor-pointer">${escHtml(
          L('Auto-Detect', '自动检测', 'Automatisch erkennen', 'ตรวจหาอัตโนมัติ', 'Tự động dò')
        )}</button>
        ${
          !binOk
            ? `<button id="pf-download-vera-btn" class="btn-cobalt h-7 px-2.5 rounded-[2px] font-semibold cursor-pointer">${escHtml(
                L('Download VERA20k', '下载 VERA20k', 'VERA20k laden', 'ดาวน์โหลด VERA20k', 'Tải VERA20k')
              )}</button>
               <button id="pf-pick-bin-btn" class="btn-steel h-7 px-2.5 rounded-[2px] font-semibold cursor-pointer">${escHtml(
                 L('Pick vera20k…', '选择 vera20k…', 'vera20k wählen…', 'เลือกไฟล์ vera20k…', 'Chọn vera20k…')
               )}</button>`
            : ''
        }
        ${
          !ra2Ok
            ? `<button id="pf-pick-ra2-btn" class="btn-cobalt h-7 px-2.5 rounded-[2px] font-semibold cursor-pointer">${escHtml(
                L('Pick RA2 Folder…', '选择 RA2 目录…', 'RA2-Ordner wählen…', 'เลือกโฟลเดอร์ RA2…', 'Chọn thư mục RA2…')
              )}</button>`
            : ''
        }
        <button id="pf-open-settings-btn" class="btn-steel h-7 px-2.5 rounded-[2px] cursor-pointer">${escHtml(
          L('Settings', '设置', 'Einstellungen', 'ตั้งค่า', 'Cài đặt')
        )}</button>
        <button id="pf-dismiss-btn" class="text-[#8ab0d8] hover:text-white px-1.5 cursor-pointer" title="${escHtml(
          L('Dismiss for this session', '本次会话隐藏', 'Für diese Sitzung ausblenden', 'ซ่อนไว้ในรอบนี้', 'Ẩn trong phiên này')
        )}">✕</button>
      </div>
    </div>
  `;
}

export interface PreflightBannerHandlers {
  onAutoDetect: () => void;
  onDownloadVera?: () => void;
  onPickBin: () => void;
  onPickRa2: () => void;
  onOpenSettings: () => void;
  onDismiss: () => void;
}

export function wirePreflightBanner(container: HTMLElement, handlers: PreflightBannerHandlers): void {
  const banner = container.querySelector('#preflight-setup-banner');
  if (!banner) return;
  banner.querySelector('#pf-autodetect-btn')?.addEventListener('click', handlers.onAutoDetect);
  if (handlers.onDownloadVera) {
    banner.querySelector('#pf-download-vera-btn')?.addEventListener('click', handlers.onDownloadVera);
  }
  banner.querySelector('#pf-pick-bin-btn')?.addEventListener('click', handlers.onPickBin);
  banner.querySelector('#pf-pick-ra2-btn')?.addEventListener('click', handlers.onPickRa2);
  banner.querySelector('#pf-open-settings-btn')?.addEventListener('click', handlers.onOpenSettings);
  banner.querySelector('#pf-dismiss-btn')?.addEventListener('click', handlers.onDismiss);
}
