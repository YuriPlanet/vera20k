import { gameProgramStatus } from '../state/gameProgram';
import { playText } from './playText';
import { I18N } from '../i18n/translations';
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
  rejectedVeraBin?: string | null;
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

type GameFiles = Pick<PreflightEngineSnapshot, 'ra2Dir' | 'ra2Valid' | 'retailArchives'>;

function missingArchives(engine: GameFiles): string[] {
  return engine.retailArchives.filter(a => a.required && !a.present).map(a => a.filename);
}

export function gameFilesReady(engine: GameFiles): boolean {
  return Boolean(engine.ra2Dir && engine.ra2Valid && !missingArchives(engine).length);
}

export function computePreflightStatus(
  engine: PreflightEngineSnapshot,
  activeMod: string | null,
  lang: UiLang
): PreflightStatus {
  const L = <T>(en: T, zhStr: T, de: T, th?: T, vi?: T): T => pickLang(lang, en, zhStr, de, th, vi);
  const program = gameProgramStatus(engine);
  const missingReq = missingArchives(engine);
  const items: PreflightItem[] = [
    {
      label: L('VERA20k Engine', 'VERA20k 引擎', 'VERA20k-Engine', 'เอนจิน VERA20k', 'Engine VERA20k'),
      ok: program === 'ready',
      detail: program === 'invalid' ? playText('chooseGameExe', lang) : engine.veraBin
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
      detail: activeMod || L('Retail YR', '原版尤里的复仇', 'Original YR', 'YR ต้นฉบับ', 'YR nguyên bản'),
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

  if (program !== 'ready' || !engine.ra2Valid) {
    return {
      level: 'missing',
      pillLabel: L('Setup Needed', '需要配置引擎', 'Einrichtung nötig', 'ต้องตั้งค่าก่อนเริ่ม', 'Cần thiết lập'),
      summary: program === 'invalid' ? playText('chooseGameExe', lang) : !engine.veraBin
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
  const hasFiles = gameFilesReady(engine);
  const program = gameProgramStatus(engine);
  if (!isTauri || dismissed || (program === 'ready' && hasFiles)) return '';
  const label = (id: Parameters<typeof playText>[0]) => playText(id, lang);
  const ui = I18N[lang].settings;
  const step = (ok: boolean, text: string, action: string) => `
    <div class="setup-step">
      <span class="step-status ${ok ? 'complete' : ''}">${ok ? '✓' : '!'}</span>
      <span>${escHtml(text)}</span>${ok ? '' : action}
    </div>`;
  return `<section id="preflight-setup-banner" aria-label="${escHtml(label('setup'))}">
    <header>
      <strong>${escHtml(label('setup'))}</strong>
      <button id="pf-autodetect-btn" class="btn-cobalt">${escHtml(ui.autoDetect)}</button>
      <button id="pf-open-settings-btn" class="mode-link">${escHtml(label('advanced'))}</button>
      <button id="pf-dismiss-btn" class="mode-link" aria-label="${escHtml(I18N[lang].modals.close)}">✕</button>
    </header>
    <div class="setup-steps">
      ${step(program === 'ready', label('gameApp'), `
        <button id="pf-download-vera-btn" class="btn-amber">${escHtml(label('getGame'))}</button>
        <button id="pf-pick-bin-btn" class="btn-steel">${escHtml(ui.browse)}</button>`)}
      ${step(hasFiles, label('gameFiles'), `
        <button id="pf-pick-ra2-btn" class="btn-amber">${escHtml(ui.browse)}</button>`)}
    </div>
    ${program === 'invalid' ? `<p role="alert">${escHtml(label('chooseGameExe'))}</p>` : ''}
    ${!hasFiles ? `<p>${escHtml(engine.ra2Dir && missingArchives(engine).length
      ? label('missing') + ' · ' + missingArchives(engine).join(', ')
      : label('chooseFolder'))}</p>` : ''}
  </section>`;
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
