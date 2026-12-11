import type {
  InstallerDownloadProgress,
  InstallerDownloadResult,
  UpdateCheckResult,
} from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export interface UpdatesUiState {
  checking: boolean;
  result: UpdateCheckResult | null;
  downloading: boolean;
  installing?: 'engine' | 'launcher' | null;
  downloadTarget?: 'engine' | 'launcher' | null;
  downloadProgress: InstallerDownloadProgress | null;
  downloadedInstaller: InstallerDownloadResult | null;
  downloadedLauncherInstaller?: InstallerDownloadResult | null;
  downloadError: string | null;
  launcherDownloadError?: string | null;
}

export interface UpdateModalContext {
  readonly lang: UiLang;
  readonly isTauri: boolean;
  readonly updates: UpdatesUiState;
  readonly autoCheckUpdates: boolean;
  readonly skippedEngineVersion: string | null;
  readonly skippedLauncherVersion: string | null;
  openModal: (html: string, onRefresh?: () => void) => HTMLElement;
  isModalActive: () => boolean;
  closeModal: () => void;
  onCheckNow: () => Promise<void>;
  onDownloadEngine: () => Promise<void>;
  onDownloadLauncher?: () => Promise<void>;
  onCancelDownload: () => Promise<void>;
  onOpenInstaller: (path: string) => Promise<void>;
  onOpenLauncherInstaller?: (path: string) => Promise<void>;
  onRevealInstaller: (path: string) => Promise<void>;
  onOpenExternalUrl: (url: string) => Promise<void>;
  onToggleAutoCheck: (enabled: boolean) => void;
  onSkipEngineVersion: (version: string | null) => void;
  onSkipLauncherVersion: (version: string | null) => void;
}

function esc(s: string): string {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function fmtBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return '';
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

export function updateLiveDownloadProgressDom(
  progress: InstallerDownloadProgress | null,
  lang: UiLang
): void {
  const L = <T>(en: T, zh: T, de: T, th?: T, vi?: T): T => pickLang(lang, en, zh, de, th, vi);
  const pct = progress ? Math.max(0, Math.min(100, progress.percent)) : 0;
  const label = !progress
    ? ''
    : progress.phase === 'verifying'
      ? L('Verifying SHA-256 checksum…', '正在校验 SHA-256 完整性…', 'SHA-256-Prüfsumme wird geprüft…', 'กำลังตรวจสอบค่า SHA-256…', 'Đang xác minh mã kiểm tra SHA-256…')
      : progress.phase === 'done'
        ? L('Downloaded & SHA-256 verified ✓', '已下载并通过 SHA-256 校验 ✓', 'Heruntergeladen & per SHA-256 geprüft ✓', 'ดาวน์โหลดและตรวจสอบ SHA-256 แล้ว ✓', 'Đã tải & xác minh SHA-256 ✓')
        : `${fmtBytes(progress.downloadedBytes)} / ${fmtBytes(progress.totalBytes)} (${pct}%)`;

  const isLauncher = progress?.target === 'launcher';
  const barId = isLauncher ? 'upd-ln-dl-bar' : 'upd-dl-bar';
  const lblId = isLauncher ? 'upd-ln-dl-label' : 'upd-dl-label';
  const bar = (document.getElementById(barId) ?? document.getElementById('upd-dl-bar')) as HTMLElement | null;
  const lbl = (document.getElementById(lblId) ?? document.getElementById('upd-dl-label')) as HTMLElement | null;
  if (bar) bar.style.width = `${pct}%`;
  if (lbl && label) lbl.textContent = label;
}

function fmtVer(v: string): string {
  const t = v.trim();
  return t.startsWith('v') || t.startsWith('V') ? t : `v${t}`;
}

export function openUpdateModal(ctx: UpdateModalContext): void {
  const render = () => {
    const L = <T>(en: T, zh: T, de: T, th?: T, vi?: T): T => pickLang(ctx.lang, en, zh, de, th, vi);
    const u = ctx.updates;
    const res = u.result;
    const eng = res?.engine ?? null;
    const ln = res?.launcher ?? null;

    const engSkipped =
      Boolean(eng?.latestVersion) && ctx.skippedEngineVersion === eng?.latestVersion;
    const lnSkipped =
      Boolean(ln?.latestVersion) && ctx.skippedLauncherVersion === ln?.latestVersion;

    const activeTarget = u.downloadTarget ?? (u.downloadProgress?.target === 'launcher' ? 'launcher' : 'engine');
    const downloadingEngine = u.downloading && activeTarget !== 'launcher';
    const downloadingLauncher = u.downloading && activeTarget === 'launcher';
    const installingEngine = u.installing === 'engine';
    const installingLauncher = u.installing === 'launcher';
    const busy = Boolean(u.downloading || u.installing);

    const checkedStr = res?.checkedEpochMs
      ? new Date(res.checkedEpochMs).toLocaleTimeString(
          pickLang(ctx.lang, undefined, 'zh-CN', 'de-DE', 'th-TH', 'vi-VN'),
          { hour: '2-digit', minute: '2-digit' }
        )
      : null;

    const engBadge = !eng
      ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0e2340] text-[#8ab2dc]">${esc(L('Not checked', '未检查', 'Nicht geprüft', 'ยังไม่ได้ตรวจ', 'Chưa kiểm tra'))}</span>`
      : eng.error
        ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#311317] text-[#fca5a5]">${esc(L('Check failed', '检查失败', 'Prüfung fehlgeschlagen', 'ตรวจสอบไม่สำเร็จ', 'Kiểm tra thất bại'))}</span>`
        : eng.updateAvailable
          ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#3a2508] border border-[#f59e0b]/60 text-[#fcd34d]">${esc(L(`Update ${eng.latestTag || ''}`, `有新版本 ${eng.latestTag || ''}`, `Update ${eng.latestTag || ''}`, `อัปเดต ${eng.latestTag || ''}`, `Cập nhật ${eng.latestTag || ''}`))}</span>`
          : eng.currentVersion
            ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0e3622] text-[#5ef0a2]">${esc(L('Up to date ✓', '已是最新 ✓', 'Aktuell ✓', 'เป็นรุ่นล่าสุดแล้ว ✓', 'Đã mới nhất ✓'))}</span>`
            : `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#123361] text-[#84c4ff]">${esc(L(`Latest ${eng.latestTag || ''}`, `最新稳定版 ${eng.latestTag || ''}`, `Aktuellste ${eng.latestTag || ''}`, `รุ่นล่าสุด ${eng.latestTag || ''}`, `Mới nhất ${eng.latestTag || ''}`))}</span>`;

    const verifyChip = eng?.verified
      ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0c3120] border border-[#34d399]/40 text-[#6ee7b7]">Ed25519 ✓</span>`
      : eng?.verificationStatus === 'new_key'
        ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#3a2508] border border-[#f59e0b]/50 text-[#fcd34d]">${esc(L('Key rotated · Use GitHub', '签名密钥已轮换 · 请前往 GitHub', 'Schlüssel rotiert · GitHub nutzen', 'เปลี่ยนคีย์ใหม่ · ดาวน์โหลดจาก GitHub', 'Đã đổi khóa ký · Tải từ GitHub'))}</span>`
        : '';

    const engNotesHtml =
      eng && eng.notes.length > 0
        ? `<ul class="space-y-1.5 text-xs text-[#c7e1fa] list-disc pl-4 max-h-40 overflow-y-auto pr-1">
            ${eng.notes.map((n) => `<li>${esc(n)}</li>`).join('')}
          </ul>`
        : '';

    const dlProgressHtml = downloadingEngine
      ? `<div class="space-y-1.5 pt-1">
          <div class="flex items-center justify-between text-[11px] font-mono text-[#94c4f4]">
            <span id="upd-dl-label">${esc(
              u.downloadProgress
                ? `${fmtBytes(u.downloadProgress.downloadedBytes)} / ${fmtBytes(u.downloadProgress.totalBytes)} (${u.downloadProgress.percent}%)`
                : L('Connecting to downloads.vera20k.org…', '正在连接下载服务器…', 'Verbinde mit downloads.vera20k.org…', 'กำลังเชื่อมต่อ downloads.vera20k.org…', 'Đang kết nối downloads.vera20k.org…')
            )}</span>
            <button id="upd-cancel-dl" class="text-[#fca5a5] hover:text-white cursor-pointer">${esc(L('Cancel', '取消', 'Abbrechen', 'ยกเลิก', 'Hủy'))}</button>
          </div>
          <div class="w-full h-2 rounded-[2px] bg-[#08162b] border border-[#52a0f2]/30 overflow-hidden">
            <div id="upd-dl-bar" class="h-full bg-[#38a0ff] transition-all" style="width:${u.downloadProgress?.percent ?? 0}%"></div>
          </div>
        </div>`
      : '';

    const installingEngineHtml = installingEngine
      ? `<div class="rounded-[2px] px-3 py-2 bg-[#123361]/80 border border-[#52a0f2]/40 text-xs font-mono text-[#a7d4ff]">${esc(
          L(
            'Applying verified VERA20k engine update…',
            '正在自动安装已校验的 VERA20k 引擎…',
            'Verifiziertes VERA20k-Engine-Update wird installiert…',
            'กำลังติดตั้งเอนจิน VERA20k ที่ตรวจสอบแล้ว…',
            'Đang cài đặt bản cập nhật VERA20k Engine…'
          )
        )}</div>`
      : '';

    const downloadedHtml =
      u.downloadedInstaller && !downloadingEngine && !installingEngine
        ? `<div class="rounded-[2px] px-3 py-2 bg-[#0c3120]/80 border border-[#34d399]/40 flex flex-wrap items-center justify-between gap-2">
            <div class="text-xs text-[#6ee7b7]">
              <div class="font-semibold">${esc(L('Installer downloaded & SHA-256 verified ✓', '安装包已就绪并通过 SHA-256 校验 ✓', 'Installer heruntergeladen & per SHA-256 geprüft ✓', 'ดาวน์โหลดตัวติดตั้งและตรวจสอบ SHA-256 แล้ว ✓', 'Đã tải bộ cài & xác minh SHA-256 ✓'))}</div>
              <div class="font-mono text-[11px] text-[#a7f3d0] truncate">${esc(u.downloadedInstaller.filename)} (${esc(fmtBytes(u.downloadedInstaller.sizeBytes))})</div>
            </div>
            <div class="flex items-center gap-1.5 shrink-0">
              ${
                !busy
                  ? `<button id="upd-open-installer" class="btn-amber h-7 px-3 rounded-[2px] text-xs font-bold cursor-pointer">${esc(L('Install Engine', '安装 / 应用更新', 'Engine installieren', 'ติดตั้งเอนจิน', 'Cài đặt Engine'))}</button>`
                  : ''
              }
              <button id="upd-reveal-installer" class="btn-steel h-7 px-2.5 rounded-[2px] text-xs cursor-pointer">${esc(L('Reveal', '打开所在目录', 'Im Ordner zeigen', 'แสดงในโฟลเดอร์', 'Hiện trong thư mục'))}</button>
            </div>
          </div>`
        : '';

    // Never report green "Up to date" when `latestVersion` is null (e.g. before the first
    // unified launcher release is published on R2/GitHub).
    const lnBadge = !ln
      ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0e2340] text-[#8ab2dc]">${esc(L('Not checked', '未检查', 'Nicht geprüft', 'ยังไม่ได้ตรวจ', 'Chưa kiểm tra'))}</span>`
      : ln.error
        ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#311317] text-[#fca5a5]">${esc(L('Check failed', '检查失败', 'Prüfung fehlgeschlagen', 'ตรวจสอบไม่สำเร็จ', 'Kiểm tra thất bại'))}</span>`
        : ln.updateAvailable
          ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#3a2508] border border-[#f59e0b]/60 text-[#fcd34d]">${esc(L(`Update ${ln.latestTag || ''}`, `有新版本 ${ln.latestTag || ''}`, `Update ${ln.latestTag || ''}`, `อัปเดต ${ln.latestTag || ''}`, `Cập nhật ${ln.latestTag || ''}`))}</span>`
          : ln.latestVersion
            ? `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0e3622] text-[#5ef0a2]">${esc(L('Up to date ✓', '已是最新 ✓', 'Aktuell ✓', 'เป็นรุ่นล่าสุดแล้ว ✓', 'Đã mới nhất ✓'))}</span>`
            : `<span class="px-2 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#123361] text-[#84c4ff]">${esc(L('Current build', '当前构建版本', 'Aktueller Build', 'บิลด์ปัจจุบัน', 'Bản dựng hiện tại'))}</span>`;

    const lnVerifyChip =
      ln?.verificationStatus === 'verified'
        ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0c3120] border border-[#34d399]/40 text-[#6ee7b7]">Ed25519 ✓</span>`
        : ln?.verified
          ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#0c3120] border border-[#34d399]/40 text-[#6ee7b7]">SHA-256 ✓</span>`
          : ln?.verificationStatus === 'new_key'
            ? `<span class="px-1.5 py-0.5 rounded-[2px] text-[11px] font-mono bg-[#3a2508] border border-[#f59e0b]/50 text-[#fcd34d]">${esc(L('Key rotated · Use GitHub', '签名密钥已轮换 · 请前往 GitHub', 'Schlüssel rotiert · GitHub nutzen', 'เปลี่ยนคีย์ใหม่ · ดาวน์โหลดจาก GitHub', 'Đã đổi khóa ký · Tải từ GitHub'))}</span>`
            : '';

    const lnNotesHtml =
      ln && ln.notes.length > 0
        ? `<ul class="space-y-1 text-xs text-[#c7e1fa] list-disc pl-4 max-h-28 overflow-y-auto pr-1">
            ${ln.notes.map((n) => `<li>${esc(n)}</li>`).join('')}
          </ul>`
        : '';

    const lnProgressHtml = downloadingLauncher
      ? `<div class="space-y-1.5 pt-1">
          <div class="flex items-center justify-between text-[11px] font-mono text-[#94c4f4]">
            <span id="upd-ln-dl-label">${esc(
              u.downloadProgress
                ? `${fmtBytes(u.downloadProgress.downloadedBytes)} / ${fmtBytes(u.downloadProgress.totalBytes)} (${u.downloadProgress.percent}%)`
                : L('Downloading verified launcher update…', '正在下载官方签名启动器更新…', 'Lade verifiziertes Launcher-Update…', 'กำลังดาวน์โหลดอัปเดตลอนเชอร์…', 'Đang tải bản cập nhật Launcher…')
            )}</span>
            <button id="upd-cancel-ln-dl" class="text-[#fca5a5] hover:text-white cursor-pointer">${esc(L('Cancel', '取消', 'Abbrechen', 'ยกเลิก', 'Hủy'))}</button>
          </div>
          <div class="w-full h-2 rounded-[2px] bg-[#08162b] border border-[#52a0f2]/30 overflow-hidden">
            <div id="upd-ln-dl-bar" class="h-full bg-[#f59e0b] transition-all" style="width:${u.downloadProgress?.percent ?? 0}%"></div>
          </div>
        </div>`
      : '';

    const installingLauncherHtml = installingLauncher
      ? `<div class="rounded-[2px] px-3 py-2 bg-[#3a2508]/80 border border-[#f59e0b]/40 text-xs font-mono text-[#fcd34d]">${esc(
          L(
            'Applying verified launcher update…',
            '正在应用启动器更新…',
            'Verifiziertes Launcher-Update wird installiert…',
            'กำลังติดตั้งอัปเดตลอนเชอร์…',
            'Đang cài đặt bản cập nhật Launcher…'
          )
        )}</div>`
      : '';

    const lnDownloadedHtml =
      u.downloadedLauncherInstaller && !downloadingLauncher && !installingLauncher
        ? `<div class="rounded-[2px] px-3 py-2 bg-[#0c3120]/80 border border-[#34d399]/40 flex flex-wrap items-center justify-between gap-2">
            <div class="text-xs text-[#6ee7b7]">
              <div class="font-semibold">${esc(L('Launcher update downloaded & SHA-256 verified ✓', '启动器更新包已下载并通过 SHA-256 校验 ✓', 'Launcher-Update heruntergeladen & per SHA-256 geprüft ✓', 'ดาวน์โหลดอัปเดตลอนเชอร์และตรวจสอบ SHA-256 แล้ว ✓', 'Đã tải cập nhật Launcher & xác minh SHA-256 ✓'))}</div>
              <div class="font-mono text-[11px] text-[#a7f3d0] truncate">${esc(u.downloadedLauncherInstaller.filename)} (${esc(fmtBytes(u.downloadedLauncherInstaller.sizeBytes))})</div>
            </div>
            <div class="flex items-center gap-1.5 shrink-0">
              ${
                !busy
                  ? `<button id="upd-open-launcher-installer" class="btn-amber h-7 px-3 rounded-[2px] text-xs font-bold cursor-pointer">${esc(L('Install & Restart', '安装并重启', 'Installieren & Neustarten', 'ติดตั้งและรีสตาร์ท', 'Cài đặt & Khởi động lại'))}</button>`
                  : ''
              }
              <button id="upd-reveal-launcher-installer" class="btn-steel h-7 px-2.5 rounded-[2px] text-xs cursor-pointer">${esc(L('Reveal', '打开所在目录', 'Im Ordner zeigen', 'แสดงในโฟลเดอร์', 'Hiện trong thư mục'))}</button>
            </div>
          </div>`
        : '';

    const engineActionLabel = !eng?.currentVersion
      ? L(
          `Download & Install ${eng?.latestTag || 'VERA20k'}`,
          `一键下载并安装 ${eng?.latestTag || 'VERA20k'}`,
          `${eng?.latestTag || 'VERA20k'} herunterladen & installieren`,
          `ดาวน์โหลดและติดตั้ง ${eng?.latestTag || 'VERA20k'}`,
          `Tải & cài đặt ${eng?.latestTag || 'VERA20k'}`
        )
      : eng.updateAvailable
        ? L(
            `Update Engine to ${eng.latestTag || 'latest'}`,
            `一键更新引擎至 ${eng.latestTag || '最新版'}`,
            `Engine auf ${eng.latestTag || 'aktuellste'} aktualisieren`,
            `อัปเดตเอนจินเป็น ${eng.latestTag || 'ล่าสุด'}`,
            `Cập nhật Engine lên ${eng.latestTag || 'mới nhất'}`
          )
        : L(
            `Reinstall ${eng.latestTag || 'VERA20k'}`,
            `重新下载安装 ${eng.latestTag || 'VERA20k'}`,
            `${eng.latestTag || 'VERA20k'} neu installieren`,
            `ติดตั้ง ${eng.latestTag || 'VERA20k'} อีกครั้ง`,
            `Cài lại ${eng.latestTag || 'VERA20k'}`
          );

    const root = ctx.openModal(`
      <div class="glass-modal rounded-[4px] w-[min(94vw,760px)] max-h-[88vh] flex flex-col overflow-hidden">
        <div class="px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3 shrink-0">
          <div>
            <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(L('Updates & Release Notes', '版本与更新中心', 'Updates & Versionshinweise', 'อัปเดต & บันทึกการเปลี่ยนแปลง', 'Cập Nhật & Ghi Chú Phiên Bản'))}</h2>
            ${checkedStr ? `<div class="text-[11px] font-mono text-[#7ca4cf] mt-0.5">${esc(L(`Last checked: ${checkedStr}`, `上次检查：${checkedStr}`, `Zuletzt geprüft: ${checkedStr}`, `ตรวจสอบล่าสุด: ${checkedStr}`, `Kiểm tra lúc: ${checkedStr}`))}</div>` : ''}
          </div>
          <div class="flex items-center gap-2">
            <button id="upd-check-now" ${u.checking ? 'disabled' : ''} class="btn-steel h-7 px-3 rounded-[2px] text-xs font-semibold cursor-pointer">${esc(
              u.checking
                ? L('Checking…', '检查中…', 'Wird geprüft…', 'กำลังตรวจสอบ…', 'Đang kiểm tra…')
                : L('Check Now', '立即检查', 'Jetzt prüfen', 'ตรวจสอบตอนนี้', 'Kiểm tra ngay')
            )}</button>
            <button id="upd-close" class="text-[#82a8d4] hover:text-white cursor-pointer px-1">✕</button>
          </div>
        </div>

        <div class="p-5 space-y-4 text-xs overflow-y-auto flex-1 min-h-0">
          <!-- VERA20k Engine Update Card -->
          <div class="recessed-panel rounded-[3px] p-4 space-y-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2">
                <span class="font-bold text-sm text-white">${esc(L('VERA20k Game Engine', 'VERA20k 游戏引擎', 'VERA20k-Spiel-Engine', 'เอนจินเกม VERA20k', 'Engine Trò Chơi VERA20k'))}</span>
                ${verifyChip}
              </div>
              ${engBadge}
            </div>

            <div class="flex flex-wrap items-center gap-4 text-xs font-mono text-[#94bce6]">
              <span>${esc(L('Installed', '当前安装', 'Installiert', 'ติดตั้งแล้ว', 'Đã cài'))}: <strong class="text-white">${esc(eng?.currentVersion ? fmtVer(eng.currentVersion) : L('Not detected', '未检测到', 'Nicht erkannt', 'ไม่พบ', 'Chưa phát hiện'))}</strong></span>
              <span>${esc(L('Latest', '官方最新', 'Neueste', 'รุ่นล่าสุด', 'Mới nhất'))}: <strong class="text-[#78c8ff]">${esc(eng?.latestVersion ? fmtVer(eng.latestVersion) : '—')}</strong></span>
              ${eng?.installerSize ? `<span>${esc(fmtBytes(eng.installerSize))}</span>` : ''}
            </div>

            ${eng?.error ? `<div class="text-xs text-[#fca5a5]">${esc(eng.error)}</div>` : ''}
            ${u.downloadError ? `<div class="text-xs text-[#fca5a5]">${esc(u.downloadError)}</div>` : ''}
            ${engNotesHtml}
            ${dlProgressHtml}
            ${installingEngineHtml}
            ${downloadedHtml}

            <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
              <div class="flex flex-wrap items-center gap-2">
                ${
                  ctx.isTauri && eng?.verified && eng.installerUrl && !busy
                    ? `<button id="upd-download-engine" class="btn-cobalt h-8 px-3.5 rounded-[2px] text-xs font-bold cursor-pointer">${esc(engineActionLabel)}</button>`
                    : ''
                }
                <button id="upd-open-engine-releases" class="btn-steel h-8 px-3 rounded-[2px] text-xs cursor-pointer">${esc(
                  L('Open GitHub Releases', '打开 GitHub 发布页', 'GitHub-Releases öffnen', 'เปิดหน้า GitHub Releases', 'Mở trang GitHub Releases')
                )}</button>
              </div>
              ${
                eng?.updateAvailable && eng.latestVersion
                  ? `<button id="upd-skip-engine" class="text-[11px] text-[#8ab2dc] hover:text-white underline cursor-pointer">${esc(
                      engSkipped
                        ? L(`Unskip v${eng.latestVersion}`, `取消忽略 v${eng.latestVersion}`, `v${eng.latestVersion} nicht mehr überspringen`, `เลิกข้าม v${eng.latestVersion}`, `Bỏ qua hủy v${eng.latestVersion}`)
                        : L(`Skip v${eng.latestVersion}`, `忽略此版本 v${eng.latestVersion}`, `v${eng.latestVersion} überspringen`, `ข้ามรุ่น v${eng.latestVersion}`, `Bỏ qua v${eng.latestVersion}`)
                    )}</button>`
                  : ''
              }
            </div>
          </div>

          <!-- Launcher Update Card -->
          <div class="recessed-panel rounded-[3px] p-4 space-y-3">
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-2">
                <span class="font-bold text-sm text-white">VERA 20000 LAUNCHER</span>
                ${lnVerifyChip}
              </div>
              ${lnBadge}
            </div>

            <div class="flex flex-wrap items-center gap-4 text-xs font-mono text-[#94bce6]">
              <span>${esc(L('Installed', '当前版本', 'Installiert', 'ติดตั้งแล้ว', 'Đã cài'))}: <strong class="text-white">${esc(ln?.currentVersion ? fmtVer(ln.currentVersion) : '—')}</strong></span>
              <span>${esc(L('Latest', '最新发布', 'Neueste', 'รุ่นล่าสุด', 'Mới nhất'))}: <strong class="text-[#78c8ff]">${esc(
                ln?.latestVersion ? fmtVer(ln.latestVersion) : L('Ships with next stable release', '随下一稳定版同步发布', 'Erscheint mit dem nächsten Release', 'จะเผยแพร่พร้อมรุ่นถัดไป', 'Phát hành cùng bản ổn định kế tiếp')
              )}</strong></span>
              ${ln?.installerSize ? `<span>${esc(fmtBytes(ln.installerSize))}</span>` : ''}
            </div>

            ${ln?.error ? `<div class="text-xs text-[#fca5a5]">${esc(ln.error)}</div>` : ''}
            ${u.launcherDownloadError ? `<div class="text-xs text-[#fca5a5]">${esc(u.launcherDownloadError)}</div>` : ''}
            ${lnNotesHtml}
            ${lnProgressHtml}
            ${installingLauncherHtml}
            ${lnDownloadedHtml}

            <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
              <div class="flex flex-wrap items-center gap-2">
                ${
                  ln?.updateAvailable && ln.assetUrl && !busy
                    ? `<button id="upd-download-launcher" class="btn-amber h-8 px-3.5 rounded-[2px] text-xs font-bold cursor-pointer">${esc(
                        ctx.isTauri && ln.verified && ctx.onDownloadLauncher
                          ? L(
                              `Update & Restart Launcher (${ln.latestTag || ''})`,
                              `一键更新并重启启动器 (${ln.latestTag || ''})`,
                              `Launcher aktualisieren & neustarten (${ln.latestTag || ''})`,
                              `อัปเดตและรีสตาร์ทลอนเชอร์ (${ln.latestTag || ''})`,
                              `Cập nhật & khởi động lại Launcher (${ln.latestTag || ''})`
                            )
                          : L(
                              `Download Launcher ${ln.latestTag || ''}`,
                              `下载启动器 ${ln.latestTag || ''}`,
                              `Launcher ${ln.latestTag || ''} herunterladen`,
                              `ดาวน์โหลดลอนเชอร์ ${ln.latestTag || ''}`,
                              `Tải trình khởi chạy ${ln.latestTag || ''}`
                            )
                      )}</button>`
                    : ''
                }
                <button id="upd-open-launcher-releases" class="btn-steel h-8 px-3 rounded-[2px] text-xs cursor-pointer">${esc(
                  L('View Launcher Releases', '查看启动器发布页', 'Launcher-Releases anzeigen', 'ดูหน้าดาวน์โหลดลอนเชอร์', 'Xem bản phát hành Launcher')
                )}</button>
              </div>
              ${
                ln?.updateAvailable && ln.latestVersion
                  ? `<button id="upd-skip-launcher" class="text-[11px] text-[#8ab2dc] hover:text-white underline cursor-pointer">${esc(
                      lnSkipped
                        ? L(`Unskip v${ln.latestVersion}`, `取消忽略 v${ln.latestVersion}`, `v${ln.latestVersion} nicht mehr überspringen`, `เลิกข้าม v${ln.latestVersion}`, `Bỏ qua hủy v${ln.latestVersion}`)
                        : L(`Skip v${ln.latestVersion}`, `忽略此版本 v${ln.latestVersion}`, `v${ln.latestVersion} überspringen`, `ข้ามรุ่น v${ln.latestVersion}`, `Bỏ qua v${ln.latestVersion}`)
                    )}</button>`
                  : ''
              }
            </div>
          </div>
        </div>

        <div class="px-5 py-3 border-t border-[#52a0f2]/25 bg-[#061122]/85 flex items-center justify-between gap-3 shrink-0">
          <label class="flex items-center gap-2 text-xs text-[#c8e4ff] cursor-pointer">
            <input id="upd-auto-check" type="checkbox" ${ctx.autoCheckUpdates ? 'checked' : ''} class="accent-[#3698ff]" />
            <span>${esc(L('Check for updates automatically on startup', '启动时自动静默检查更新', 'Beim Start automatisch nach Updates suchen', 'ตรวจหาอัปเดตอัตโนมัติเมื่อเปิดโปรแกรม', 'Tự động kiểm tra cập nhật khi khởi động'))}</span>
          </label>
          <button id="upd-done" class="btn-cobalt h-8 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(L('Close', '关闭', 'Schließen', 'ปิด', 'Đóng'))}</button>
        </div>
      </div>
    `, () => {
      if (ctx.isModalActive()) render();
    });

    const safeRerender = () => {
      if (ctx.isModalActive()) render();
    };

    root.querySelector('#upd-close')?.addEventListener('click', ctx.closeModal);
    root.querySelector('#upd-done')?.addEventListener('click', ctx.closeModal);
    root.querySelector('#upd-check-now')?.addEventListener('click', async () => {
      if (ctx.updates.checking) return;
      const p = ctx.onCheckNow();
      safeRerender();
      await p;
      safeRerender();
    });
    root.querySelector('#upd-download-engine')?.addEventListener('click', async () => {
      const p = ctx.onDownloadEngine();
      safeRerender();
      await p;
      safeRerender();
    });
    root.querySelector('#upd-download-launcher')?.addEventListener('click', async () => {
      if (ctx.isTauri && ln?.verified && ctx.onDownloadLauncher) {
        const p = ctx.onDownloadLauncher();
        safeRerender();
        await p;
        safeRerender();
      } else if (ln?.assetUrl) {
        void ctx.onOpenExternalUrl(ln.assetUrl);
      }
    });
    root.querySelector('#upd-cancel-dl')?.addEventListener('click', async () => {
      await ctx.onCancelDownload();
      safeRerender();
    });
    root.querySelector('#upd-cancel-ln-dl')?.addEventListener('click', async () => {
      await ctx.onCancelDownload();
      safeRerender();
    });
    root.querySelector('#upd-open-installer')?.addEventListener('click', async () => {
      if (ctx.updates.downloadedInstaller) {
        await ctx.onOpenInstaller(ctx.updates.downloadedInstaller.path);
        safeRerender();
      }
    });
    root.querySelector('#upd-reveal-installer')?.addEventListener('click', async () => {
      if (ctx.updates.downloadedInstaller) {
        await ctx.onRevealInstaller(ctx.updates.downloadedInstaller.path);
      }
    });
    root.querySelector('#upd-open-launcher-installer')?.addEventListener('click', async () => {
      if (ctx.updates.downloadedLauncherInstaller && ctx.onOpenLauncherInstaller) {
        await ctx.onOpenLauncherInstaller(ctx.updates.downloadedLauncherInstaller.path);
      }
    });
    root.querySelector('#upd-reveal-launcher-installer')?.addEventListener('click', async () => {
      if (ctx.updates.downloadedLauncherInstaller) {
        await ctx.onRevealInstaller(ctx.updates.downloadedLauncherInstaller.path);
      }
    });
    root.querySelector('#upd-open-engine-releases')?.addEventListener('click', () => {
      void ctx.onOpenExternalUrl(
        eng?.releasePageUrl || 'https://github.com/YuriPlanet/vera20k/releases/latest'
      );
    });
    root.querySelector('#upd-open-launcher-releases')?.addEventListener('click', () => {
      void ctx.onOpenExternalUrl(
        ln?.releasePageUrl || 'https://github.com/YuriPlanet/vera20k/releases'
      );
    });
    root.querySelector('#upd-skip-engine')?.addEventListener('click', () => {
      if (!eng?.latestVersion) return;
      ctx.onSkipEngineVersion(engSkipped ? null : eng.latestVersion);
      render();
    });
    root.querySelector('#upd-skip-launcher')?.addEventListener('click', () => {
      if (!ln?.latestVersion) return;
      ctx.onSkipLauncherVersion(lnSkipped ? null : ln.latestVersion);
      render();
    });
    root.querySelector('#upd-auto-check')?.addEventListener('change', (e) => {
      ctx.onToggleAutoCheck((e.target as HTMLInputElement).checked);
    });
  };

  render();
}
