import { pickLang, type UiLang } from '../i18n/translations';
import {
  ALL_VERA_CONTRIBUTORS,
  COMMUNITY_CONTRIBUTORS,
  COMMUNITY_THANKS,
  CORE_CONTRIBUTORS,
  CREDITS_METADATA,
  LAUNCHER_MEDIA_CREDITS,
  PROJECT_LEAD,
  UPSTREAM_EXTENSIONS,
  type ContributorCredit,
} from './creditsData';

export const CREDITS_SPEED_OPTIONS = [0.75, 1, 1.5, 2.5] as const;
export type CreditsSpeed = (typeof CREDITS_SPEED_OPTIONS)[number];

export const CREDITS_BASE_SPEED_PX_PER_SEC = 44;
export const CREDITS_MAX_FRAME_DT_SEC = 0.1;
export const CREDITS_WHEEL_MULTIPLIER = 0.9;
export const CREDITS_KEY_STEP_PX = 96;
export const CREDITS_LOOP_PAUSE_MS = 1400;
export const CREDITS_DRAG_CLICK_THRESHOLD_PX = 6;

export interface CreditsMusicSnapshot {
  enabled: boolean;
  awaitingGesture?: boolean;
  trackTitle: string;
  trackArtist: string;
  trackIndex: number;
  trackCount: number;
}

export interface CreditsRollHostCallbacks {
  getLang: () => UiLang;
  getMusicState: () => CreditsMusicSnapshot;
  onToggleMusic: () => void;
  onNextTrack: () => void;
  onEnsureMusicPlaying?: () => void;
  onClose?: () => void;
}

export interface CreditsRollState {
  open: boolean;
  playing: boolean;
  speed: CreditsSpeed;
  loop: boolean;
  offsetPx: number;
  maxOffsetPx: number;
  progress: number;
}

export interface CreditsRollController {
  open: () => void;
  close: () => void;
  togglePlay: () => void;
  setPlaying: (playing: boolean) => void;
  setSpeed: (speed: CreditsSpeed) => void;
  cycleSpeed: (dir?: 1 | -1) => CreditsSpeed;
  toggleLoop: () => void;
  restart: () => void;
  scrubToProgress: (fraction: number) => void;
  scrollByDelta: (deltaPx: number) => void;
  refreshLocale: () => void;
  syncMusicDisplay: () => void;
  setPausedExternal: (paused: boolean) => void;
  isOpen: () => boolean;
  getState: () => CreditsRollState;
  destroy: () => void;
}

function escHtml(input: unknown): string {
  return String(input ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

export function clampCreditsOffset(offsetPx: number, maxOffsetPx: number): number {
  if (!Number.isFinite(offsetPx) || !Number.isFinite(maxOffsetPx) || maxOffsetPx <= 0) return 0;
  return Math.max(0, Math.min(maxOffsetPx, offsetPx));
}

export function computeCreditsProgress(offsetPx: number, maxOffsetPx: number): number {
  if (!Number.isFinite(maxOffsetPx) || maxOffsetPx <= 0) return 0;
  return Math.max(0, Math.min(1, clampCreditsOffset(offsetPx, maxOffsetPx) / maxOffsetPx));
}

export function stepCreditsOffset(opts: {
  offsetPx: number;
  maxOffsetPx: number;
  dtSec: number;
  speed: CreditsSpeed;
  basePxPerSec?: number;
}): { offsetPx: number; reachedEnd: boolean } {
  const max = Math.max(0, Number.isFinite(opts.maxOffsetPx) ? opts.maxOffsetPx : 0);
  if (max <= 0) return { offsetPx: 0, reachedEnd: false };
  const dt = Math.max(0, Math.min(CREDITS_MAX_FRAME_DT_SEC, Number.isFinite(opts.dtSec) ? opts.dtSec : 0));
  const base = opts.basePxPerSec ?? CREDITS_BASE_SPEED_PX_PER_SEC;
  const next = opts.offsetPx + dt * base * opts.speed;
  if (next >= max) {
    return { offsetPx: max, reachedEnd: true };
  }
  return { offsetPx: Math.max(0, next), reachedEnd: false };
}

export function nextCreditsSpeed(current: CreditsSpeed, dir: 1 | -1 = 1): CreditsSpeed {
  const idx = CREDITS_SPEED_OPTIONS.indexOf(current);
  const safeIdx = idx >= 0 ? idx : 1;
  const nextIdx = (safeIdx + dir + CREDITS_SPEED_OPTIONS.length) % CREDITS_SPEED_OPTIONS.length;
  return CREDITS_SPEED_OPTIONS[nextIdx];
}

export function formatPrBadge(prs: number | undefined, lang: UiLang): string {
  if (!prs || prs <= 0) {
    return pickLang(lang, 'WIP', '开发中', 'WIP', 'กำลังพัฒนา', 'Đang làm');
  }
  if (prs === 1) {
    return pickLang(lang, '1 PR', '1 个 PR', '1 PR', '1 PR', '1 PR');
  }
  return pickLang(
    lang,
    `${prs.toLocaleString('en-US')} PRs`,
    `${prs.toLocaleString('en-US')} 个 PR`,
    `${prs.toLocaleString('en-US')} PRs`,
    `${prs.toLocaleString('en-US')} PR`,
    `${prs.toLocaleString('en-US')} PR`
  );
}

interface CreditsCopy {
  kicker: string;
  subtitle: string;
  statsContributors: string;
  statsMergedPrs: string;
  statsSnapshot: string;
  secLead: string;
  secCore: string;
  secCoreSub: string;
  secCommunity: string;
  secCommunitySub: string;
  secUpstream: string;
  secUpstreamSub: string;
  secMedia: string;
  secMediaSub: string;
  secThanks: string;
  workingOnLabel: string;
  activeBadge: string;
  closingTitle: string;
  closingSub: string;
  closingLegal: string;
  playBtn: string;
  pauseBtn: string;
  restartBtn: string;
  loopBtn: string;
  closeBtn: string;
  speedTitle: string;
  enableScoreBtn: string;
  muteScoreBtn: string;
  nextTrackTitle: string;
  hintControls: string;
  reducedMotionNote: string;
}

export function getCreditsCopy(lang: UiLang): CreditsCopy {
  const L = (en: string, zh: string, de: string, th: string, vi: string) =>
    pickLang(lang, en, zh, de, th, vi);
  return {
    kicker: L(
      'ORBITAL CREDITS BROADCAST',
      '轨道制作人员名单',
      'ORBITALER ABSPANN',
      'เครดิตผู้พัฒนา VERA20K',
      'DANH SÁCH ĐÓNG GÓP QUỸ ĐẠO'
    ),
    subtitle: L(
      'An Independent Rust Reimplementation of Command & Conquer: Yuri’s Revenge',
      '使用 Rust 独立重写的《命令与征服：尤里的复仇》开源引擎',
      'Eine eigenständige Rust-Neuimplementierung von Command & Conquer: Yuri’s Revenge',
      'เอนจิน Rust แบบอิสระสำหรับ Command & Conquer: Yuri’s Revenge',
      'Tái hiện độc lập bằng Rust cho Command & Conquer: Yuri’s Revenge'
    ),
    statsContributors: L(
      `${CREDITS_METADATA.contributorCount} Contributors`,
      `${CREDITS_METADATA.contributorCount} 位贡献者`,
      `${CREDITS_METADATA.contributorCount} Mitwirkende`,
      `ผู้ร่วมพัฒนา ${CREDITS_METADATA.contributorCount} คน`,
      `${CREDITS_METADATA.contributorCount} Người Đóng Góp`
    ),
    statsMergedPrs: L(
      `${CREDITS_METADATA.mergedPrCountLabel} Merged PRs`,
      `${CREDITS_METADATA.mergedPrCountLabel} 个已合并 PR`,
      `${CREDITS_METADATA.mergedPrCountLabel} gemergte PRs`,
      `รวมแล้ว ${CREDITS_METADATA.mergedPrCountLabel} PR`,
      `${CREDITS_METADATA.mergedPrCountLabel} PR Đã Hợp Nhất`
    ),
    statsSnapshot: L(
      `Snapshot ${CREDITS_METADATA.snapshotDate}`,
      `统计截至 ${CREDITS_METADATA.snapshotDate}`,
      `Stand ${CREDITS_METADATA.snapshotDate}`,
      `ข้อมูล ณ ${CREDITS_METADATA.snapshotDate}`,
      `Cập nhật ${CREDITS_METADATA.snapshotDate}`
    ),
    secLead: L(
      'Project Creator & Lead Maintainer',
      '项目发起人与核心维护者',
      'Projektgründer & Hauptbetreuer',
      'ผู้ก่อตั้งและผู้ดูแลหลัก',
      'Người Sáng Lập & Duy Trì Chính'
    ),
    secCore: L(
      'Core & Subsystem Contributors',
      '核心模块与主要贡献者',
      'Kern- & Subsystem-Mitwirkende',
      'ผู้ร่วมพัฒนาหลักและระบบย่อย',
      'Đóng Góp Cốt Lõi & Phân Hệ'
    ),
    secCoreSub: L(
      'Simulation parity, extensions, multiplayer, WebAssembly, Android, HD art, and tooling',
      '仿真还原、扩展支持、多人联机、WebAssembly、Android、高清画质与开发工具',
      'Simulationsparität, Erweiterungen, Mehrspieler, WebAssembly, Android, HD-Grafik & Werkzeuge',
      'ซิมูเลชัน ส่วนเสริม มัลติเพลเยอร์ WebAssembly Android กราฟิก HD และเครื่องมือ',
      'Mô phỏng chuẩn gốc, tiện ích mở rộng, trực tuyến, WebAssembly, Android, đồ họa HD và công cụ'
    ),
    secCommunity: L(
      'Engine, Gameplay & Platform Contributors',
      '引擎、玩法与平台贡献者',
      'Engine-, Gameplay- & Plattform-Mitwirkende',
      'ผู้ร่วมพัฒนาเอนจิน เกมเพลย์ และแพลตฟอร์ม',
      'Đóng Góp Engine, Lối Chơi & Nền Tảng'
    ),
    secCommunitySub: L(
      'Every merged fix, localization, port, and active pull request that shaped VERA20K',
      '每一项合并修复、本地化、平台移植与正在推进中的社区 PR',
      'Jeder Fix, jede Übersetzung, jeder Port und jeder aktive Pull Request, der VERA20K formt',
      'ทุกการแก้ไข การแปลภาษา การพอร์ต และ PR ที่กำลังพัฒนาซึ่งช่วยสร้าง VERA20K',
      'Mọi bản sửa lỗi, bản địa hóa, cổng nền tảng và PR đang triển khai góp phần xây dựng VERA20K'
    ),
    secUpstream: L(
      'Upstream Extensions & Original Modding Authors',
      '上游扩展平台与原作者鸣谢',
      'Upstream-Erweiterungen & Originalautoren',
      'ส่วนเสริมต้นน้ำและผู้สร้างต้นฉบับ',
      'Tiện Ích Mở Rộng & Tác Giả Gốc'
    ),
    secUpstreamSub: L(
      'VERA20K reimplements supported extension behavior independently in Rust while honoring the original teams and licenses',
      'VERA20K 使用 Rust 独立重现所支持的扩展行为，并严格保留原作者署名与开源许可',
      'VERA20K setzt unterstützte Erweiterungen eigenständig in Rust um und würdigt die Originalteams und Lizenzen',
      'VERA20K พัฒนาพฤติกรรมส่วนเสริมขึ้นใหม่ด้วย Rust พร้อมให้เครดิตทีมต้นฉบับและใบอนุญาตอย่างครบถ้วน',
      'VERA20K triển khai độc lập bằng Rust và giữ nguyên ghi công cùng giấy phép của các nhóm tác giả gốc'
    ),
    secMedia: L(
      'Launcher Score, Orbital Earth & Open-Source Stack',
      '启动器配乐、轨道地球与开源技术栈',
      'Launcher-Soundtrack, Orbitale Erde & Open-Source-Stack',
      'เพลงประกอบลอนเชอร์ โลกวงโคจร และโอเพนซอร์ส',
      'Nhạc Nền Trình Khởi Chạy, Trái Đất Quỹ Đạo & Mã Nguồn Mở'
    ),
    secMediaSub: L(
      'Third-party music, satellite imagery, sounds, icons, and libraries bundled in the desktop launcher',
      '桌面启动器内置的第三方配乐、卫星贴图、音效与开源库',
      'Im Desktop-Launcher enthaltene Musik, Satellitenbilder, Klänge und Bibliotheken',
      'เพลงประกอบ ภาพถ่ายดาวเทียม เสียงเอฟเฟกต์ และไลบรารีที่รวมอยู่ในลอนเชอร์',
      'Âm nhạc, ảnh vệ tinh, âm thanh và thư viện mã nguồn mở đi kèm trình khởi chạy'
    ),
    secThanks: L(
      'Special Thanks & C&C Community Ecosystem',
      '特别鸣谢与红警社区生态',
      'Besonderer Dank & C&C-Community-Ökosystem',
      'ขอขอบคุณเป็นพิเศษและชุมชน C&C',
      'Lời Cảm Ơn Đặc Biệt & Hệ Sinh Thái Cộng Đồng C&C'
    ),
    workingOnLabel: L(
      'Working on',
      '正在推进',
      'Arbeitet an',
      'กำลังพัฒนา',
      'Đang phát triển'
    ),
    activeBadge: L('ACTIVE', '活跃', 'AKTIV', 'กำลังทำ', 'HOẠT ĐỘNG'),
    closingTitle: L(
      'Thank you for playing VERA20K',
      '感谢游玩 VERA20K',
      'Danke, dass du VERA20K spielst',
      'ขอบคุณที่เล่น VERA20K',
      'Cảm ơn bạn đã chơi VERA20K'
    ),
    closingSub: L(
      'Built in the open by commanders, modders, and contributors around the world.',
      '由世界各地的指挥官、模组作者与开源贡献者共同打造。',
      'Offen entwickelt von Kommandanten, Moddern und Mitwirkenden auf der ganzen Welt.',
      'ร่วมกันสร้างแบบโอเพนซอร์สโดยผู้บัญชาการ นักม็อด และผู้ร่วมพัฒนาทั่วโลก',
      'Được xây dựng mở bởi các chỉ huy, modder và người đóng góp trên toàn thế giới.'
    ),
    closingLegal: L(
      'Command & Conquer, Red Alert, and Yuri’s Revenge are trademarks of Electronic Arts Inc. VERA20K is an independent open-source project and is not affiliated with or endorsed by Electronic Arts.',
      'Command & Conquer、Red Alert 与 Yuri’s Revenge 为 Electronic Arts Inc. 的商标。VERA20K 为独立开源项目，与 Electronic Arts 无关联亦未获其背书。',
      'Command & Conquer, Red Alert und Yuri’s Revenge sind Marken von Electronic Arts Inc. VERA20K ist ein unabhängiges Open-Source-Projekt ohne Verbindung zu oder Unterstützung durch Electronic Arts.',
      'Command & Conquer, Red Alert และ Yuri’s Revenge เป็นเครื่องหมายการค้าของ Electronic Arts Inc. VERA20K เป็นโครงการโอเพนซอร์สอิสระและไม่ได้มีส่วนเกี่ยวข้องหรือได้รับการรับรองจาก Electronic Arts',
      'Command & Conquer, Red Alert và Yuri’s Revenge là nhãn hiệu của Electronic Arts Inc. VERA20K là dự án mã nguồn mở độc lập, không liên kết hay được bảo trợ bởi Electronic Arts.'
    ),
    playBtn: L('Play', '播放', 'Abspielen', 'เล่น', 'Phát'),
    pauseBtn: L('Pause', '暂停', 'Pause', 'พัก', 'Tạm dừng'),
    restartBtn: L('Restart', '重播', 'Neu starten', 'เริ่มใหม่', 'Phát lại'),
    loopBtn: L('Loop', '循环', 'Schleife', 'วนซ้ำ', 'Lặp'),
    closeBtn: L('Exit', '退出', 'Schließen', 'ออก', 'Thoát'),
    speedTitle: L(
      'Adjust credits scroll speed',
      '调整字幕滚动速度',
      'Abspann-Geschwindigkeit ändern',
      'ปรับความเร็วการเลื่อนเครดิต',
      'Chỉnh tốc độ cuộn danh sách'
    ),
    enableScoreBtn: L('Play Score', '开启配乐', 'Musik ein', 'เปิดเพลง', 'Bật nhạc'),
    muteScoreBtn: L('Mute Score', '静音配乐', 'Musik aus', 'ปิดเสียง', 'Tắt nhạc'),
    nextTrackTitle: L('Next soundtrack', '下一首配乐', 'Nächster Titel', 'เพลงถัดไป', 'Bài tiếp theo'),
    hintControls: L(
      'Space: Play/Pause · Wheel / ↑↓: Scroll · Esc: Exit',
      '空格：播放/暂停 · 滚轮 / ↑↓：手动滚动 · Esc：退出',
      'Leertaste: Start/Pause · Rad / ↑↓: Scrollen · Esc: Ende',
      'Space: เล่น/พัก · ล้อเมาส์ / ↑↓: เลื่อน · Esc: ออก',
      'Space: Phát/Dừng · Cuộn / ↑↓: Lướt · Esc: Thoát'
    ),
    reducedMotionNote: L(
      'Reduced motion detected — scroll manually or press Play to roll.',
      '检测到减弱动态效果偏好 — 可手动滚动或点击播放。',
      'Reduzierte Bewegung aktiv — manuell scrollen oder Abspielen wählen.',
      'ตรวจพบโหมดลดการเคลื่อนไหว — เลื่อนดูเองหรือกดเล่นเพื่อเริ่มเลื่อน',
      'Đang bật giảm chuyển động — cuộn thủ công hoặc nhấn Phát để chạy.'
    ),
  };
}

function renderContributorCardHtml(c: ContributorCredit, copy: CreditsCopy, lang: UiLang, compact: boolean): string {
  const prText = formatPrBadge(c.prs, lang);
  const prBadgeClass = c.prs
    ? 'border-[#56a8ff]/35 bg-[#091c38]/75 text-[#a8d8ff]'
    : 'border-[#fbbf24]/45 bg-[#362208]/75 text-[#fde68a]';
  return `
    <article class="credits-person-card ${compact ? 'credits-person-card--compact' : ''}">
      <div class="flex items-baseline justify-between gap-2 flex-wrap">
        <div class="flex items-baseline gap-2 min-w-0 flex-wrap">
          <span class="credits-person-handle">${escHtml(c.handle)}</span>
          ${c.displayName ? `<span class="text-xs text-[#9bc6f2] font-medium">${escHtml(c.displayName)}</span>` : ''}
          ${
            c.active
              ? `<span class="credits-active-pill">${escHtml(copy.activeBadge)}</span>`
              : ''
          }
        </div>
        <span class="px-1.5 py-0.5 rounded-[2px] border text-[10px] font-mono shrink-0 ${prBadgeClass}">${escHtml(prText)}</span>
      </div>
      ${c.role ? `<div class="text-[11px] uppercase tracking-[0.16em] text-[#7cc4ff] font-semibold mt-0.5">${escHtml(c.role)}</div>` : ''}
      <p class="credits-person-work">${escHtml(c.workedOn)}</p>
      ${
        c.workingOn
          ? `<div class="credits-working-on">
              <span class="credits-working-on-label">${escHtml(copy.workingOnLabel)}:</span>
              <span>${escHtml(c.workingOn)}</span>
            </div>`
          : ''
      }
    </article>
  `;
}

export function buildCreditsTrackHtml(lang: UiLang): string {
  const copy = getCreditsCopy(lang);
  return `
    <div class="credits-spacer-top" aria-hidden="true"></div>

    <!-- Opening Title Card -->
    <section class="credits-hero-card">
      <div class="credits-kicker">${escHtml(copy.kicker)}</div>
      <img src="/assets/title_logo.png" alt="VERA20K" class="brand-logo-aurora h-14 sm:h-16 w-auto object-contain mx-auto my-3" />
      <p class="text-sm sm:text-base text-[#cbe6ff] max-w-xl mx-auto leading-relaxed">${escHtml(copy.subtitle)}</p>
      <div class="flex flex-wrap items-center justify-center gap-2 pt-3 font-mono text-[11px]">
        <span class="credits-stat-chip">${escHtml(copy.statsContributors)}</span>
        <span class="credits-stat-chip">${escHtml(copy.statsMergedPrs)}</span>
        <span class="credits-stat-chip">${escHtml(copy.statsSnapshot)}</span>
      </div>
    </section>

    <!-- Project Creator & Lead -->
    <section class="credits-section">
      <h2 class="credits-section-title">${escHtml(copy.secLead)}</h2>
      <div class="credits-lead-wrap">
        ${renderContributorCardHtml(PROJECT_LEAD, copy, lang, false)}
      </div>
    </section>

    <!-- Core & Subsystem Contributors -->
    <section class="credits-section">
      <h2 class="credits-section-title">${escHtml(copy.secCore)}</h2>
      <p class="credits-section-sub">${escHtml(copy.secCoreSub)}</p>
      <div class="credits-core-list">
        ${CORE_CONTRIBUTORS.map((c) => renderContributorCardHtml(c, copy, lang, false)).join('')}
      </div>
    </section>

    <!-- Engine, Gameplay & Platform Contributors -->
    <section class="credits-section">
      <h2 class="credits-section-title">${escHtml(copy.secCommunity)}</h2>
      <p class="credits-section-sub">${escHtml(copy.secCommunitySub)}</p>
      <div class="credits-community-grid">
        ${COMMUNITY_CONTRIBUTORS.map((c) => renderContributorCardHtml(c, copy, lang, true)).join('')}
      </div>
    </section>

    <!-- Upstream Extensions & Original Modding Authors -->
    <section class="credits-section">
      <h2 class="credits-section-title">${escHtml(copy.secUpstream)}</h2>
      <p class="credits-section-sub">${escHtml(copy.secUpstreamSub)}</p>
      <div class="credits-upstream-list">
        ${UPSTREAM_EXTENSIONS.map(
          (g) => `
          <article class="credits-upstream-card">
            <div class="flex items-baseline justify-between gap-2 flex-wrap">
              <h3 class="text-base font-bold text-white tracking-wide">${escHtml(g.name)}</h3>
              ${g.license ? `<span class="text-[10px] font-mono text-[#7ec4ff] px-1.5 py-0.5 rounded-[2px] border border-[#56a8ff]/30 bg-[#081a34]/75">${escHtml(g.license)}</span>` : ''}
            </div>
            ${g.notice ? `<p class="text-[11px] font-mono text-[#fde68a]/90 mt-1">${escHtml(g.notice)}</p>` : ''}
            <p class="text-xs text-[#b2d4f6] leading-relaxed mt-1.5">${escHtml(g.description)}</p>
            <div class="mt-3 space-y-1.5">
              ${g.roles
                .map(
                  (r) => `
                <div class="text-xs leading-relaxed">
                  <span class="text-[#7ab8f4] font-semibold">${escHtml(r.label)}:</span>
                  <span class="text-[#e6f3ff]"> ${escHtml(r.names.join(' · '))}</span>
                </div>
              `
                )
                .join('')}
            </div>
          </article>
        `
        ).join('')}
      </div>
    </section>

    <!-- Launcher Score, Orbital Earth & Open-Source Stack -->
    <section class="credits-section">
      <h2 class="credits-section-title">${escHtml(copy.secMedia)}</h2>
      <p class="credits-section-sub">${escHtml(copy.secMediaSub)}</p>
      <div class="credits-media-grid">
        ${LAUNCHER_MEDIA_CREDITS.map(
          (m) => `
          <article class="credits-media-card">
            <div class="flex items-baseline justify-between gap-2">
              <span class="font-semibold text-white text-xs sm:text-sm">${escHtml(m.title)}</span>
              <span class="font-mono text-[10px] text-[#7ec4ff] shrink-0">${escHtml(m.license)}</span>
            </div>
            <div class="text-xs text-[#b8daf8] mt-0.5">${escHtml(m.author)}</div>
            <div class="text-[11px] text-[#7ea6d0] mt-0.5">${escHtml(m.detail)}</div>
          </article>
        `
        ).join('')}
      </div>
    </section>

    <!-- Special Thanks & Community -->
    <section class="credits-section">
      <h2 class="credits-section-title">${escHtml(copy.secThanks)}</h2>
      <div class="credits-thanks-list">
        ${COMMUNITY_THANKS.map(
          (item) => `
          <div class="credits-thanks-row">
            <div class="font-semibold text-white text-xs sm:text-sm">${escHtml(item.name)}</div>
            <div class="text-xs text-[#9ec4ea] mt-0.5">${escHtml(item.detail)}</div>
          </div>
        `
        ).join('')}
      </div>
    </section>

    <!-- Closing Card -->
    <section class="credits-closing-card">
      <img src="/assets/vera_icon.png" alt="VERA20K" class="w-12 h-12 rounded-[6px] mx-auto mb-3 shadow-[0_0_24px_rgba(92,188,255,0.45)]" />
      <h2 class="text-xl sm:text-2xl font-bold text-white title-glow tracking-wide">${escHtml(copy.closingTitle)}</h2>
      <p class="text-xs sm:text-sm text-[#b8dcfb] max-w-lg mx-auto mt-2 leading-relaxed">${escHtml(copy.closingSub)}</p>
      <p class="text-[11px] text-[#7ea4cc] max-w-xl mx-auto mt-5 leading-relaxed">${escHtml(copy.closingLegal)}</p>
    </section>

    <div class="credits-spacer-bottom" aria-hidden="true"></div>
  `;
}

/**
 * Compact showcase card rendered inside the empty Watch Live state so visitors
 * have something worth watching even when no multiplayer relay match is running.
 */
export function renderWatchLiveCreditsShowcaseHtml(lang: UiLang): string {
  const L = (en: string, zh: string, de: string, th: string, vi: string) =>
    pickLang(lang, en, zh, de, th, vi);
  const spotlight = ALL_VERA_CONTRIBUTORS.filter((c) => Boolean(c.workingOn)).slice(0, 6);

  return `
    <section id="watch-credits-showcase" class="floating-glass rounded-[4px] p-4 sm:p-5 border border-[#52a0f2]/35 text-left space-y-3.5">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="min-w-0 space-y-1">
          <div class="flex items-center gap-2 flex-wrap">
            <span class="px-2 py-0.5 rounded-[2px] text-[10px] font-mono font-bold uppercase tracking-[0.16em] bg-[#102d56]/90 border border-[#62bcff]/55 text-[#9ad8ff]">${escHtml(
              L('WHILE THE RELAY IS QUIET', '中继空闲节目', 'WÄHREND DAS RELAY RUHT', 'ระหว่างรอแมตช์สด', 'KHI RELAY ĐANG TRỐNG')
            )}</span>
            <span class="text-[11px] font-mono text-[#7ea8d4]">${escHtml(
              L(
                `${CREDITS_METADATA.contributorCount} contributors · ${CREDITS_METADATA.mergedPrCountLabel} PRs · Ares · Phobos · Kratos · NPatch`,
                `${CREDITS_METADATA.contributorCount} 位贡献者 · ${CREDITS_METADATA.mergedPrCountLabel} 个 PR · Ares · Phobos · Kratos · NPatch`,
                `${CREDITS_METADATA.contributorCount} Mitwirkende · ${CREDITS_METADATA.mergedPrCountLabel} PRs · Ares · Phobos · Kratos · NPatch`,
                `ผู้ร่วมพัฒนา ${CREDITS_METADATA.contributorCount} คน · ${CREDITS_METADATA.mergedPrCountLabel} PR · Ares · Phobos · Kratos · NPatch`,
                `${CREDITS_METADATA.contributorCount} người đóng góp · ${CREDITS_METADATA.mergedPrCountLabel} PR · Ares · Phobos · Kratos · NPatch`
              )
            )}</span>
          </div>
          <h2 class="text-sm sm:text-base font-bold text-white tracking-wide">${escHtml(
            L(
              'VERA20K Orbital Credits Roll',
              'VERA20K 轨道制作人员滚动影片',
              'VERA20K Orbitaler Abspann',
              'เครดิตผู้พัฒนา VERA20K เหนือวงโคจร',
              'Danh Sách Đóng Góp Quỹ Đạo VERA20K'
            )
          )}</h2>
          <p class="text-xs text-[#9ec4ea] leading-relaxed max-w-2xl">${escHtml(
            L(
              'Watch the live scored credits roll over spinning Planet Earth — featuring every VERA20K contributor, what they built and are working on, plus Ares, Phobos, Kratos PP, and NPatch authors.',
              '在旋转的 8K 地球与配乐之上实时滚动观看 VERA20K 全部贡献者、已完成与正在推进的功能，以及 Ares、Phobos、Kratos PP 与 NPatch 原作者鸣谢。',
              'Sieh dir den Live-Abspann mit Soundtrack über der rotierenden Erde an — mit allen VERA20K-Mitwirkenden, ihren Projekten sowie den Autoren von Ares, Phobos, Kratos PP und NPatch.',
              'รับชมเครดิตพร้อมเพลงประกอบเหนือโลก 8K — รวมผู้ร่วมพัฒนา VERA20K ทุกคน ผลงานที่ทำและกำลังพัฒนา พร้อมทีม Ares, Phobos, Kratos PP และ NPatch',
              'Xem danh sách đóng góp kèm nhạc nền chạy trực tiếp trên nền Trái Đất 8K — gồm mọi thành viên VERA20K, phần việc đã và đang làm cùng tác giả Ares, Phobos, Kratos PP và NPatch.'
            )
          )}</p>
        </div>

        <div class="flex items-center gap-2 shrink-0 flex-wrap">
          <button id="watch-open-credits-btn" type="button" class="btn-amber h-9 px-4 rounded-[3px] text-xs font-bold uppercase cursor-pointer inline-flex items-center gap-1.5">
            <span aria-hidden="true">▶</span>
            <span>${escHtml(
              L('Watch Credits Roll', '观看制作人员名单', 'Abspann ansehen', 'ชมเครดิตผู้พัฒนา', 'Xem Danh Sách Đóng Góp')
            )}</span>
          </button>
          <button id="watch-open-replays-btn" type="button" class="btn-steel h-9 px-3.5 rounded-[3px] text-xs font-semibold uppercase cursor-pointer">${escHtml(
            L('Watch Replays', '观看本地录像', 'Replays ansehen', 'ดูรีเพลย์', 'Xem Replay')
          )}</button>
        </div>
      </div>

      <div class="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-2 pt-1">
        ${spotlight
          .map(
            (c) => `
          <div class="px-3 py-2 rounded-[3px] bg-[#051022]/75 border border-[#52a0f2]/20 min-w-0">
            <div class="flex items-center justify-between gap-2">
              <span class="text-xs font-bold text-white truncate">${escHtml(c.handle)}</span>
              <span class="text-[10px] font-mono text-[#78c6ff] shrink-0">${escHtml(formatPrBadge(c.prs, lang))}</span>
            </div>
            <div class="text-[11px] text-[#9ec4ea] mt-0.5 line-clamp-2 leading-snug">
              <span class="text-[#fcd34d]/90 font-medium">${escHtml(
                L('Now:', '进行中：', 'Aktiv:', 'กำลังทำ:', 'Đang làm:')
              )}</span> ${escHtml(c.workingOn)}
            </div>
          </div>
        `
          )
          .join('')}
      </div>
    </section>
  `;
}

function prefersReducedMotion(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
  try {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  } catch {
    return false;
  }
}

function isBlockingModalOpen(): boolean {
  const modalRoot = document.getElementById('modal-root');
  return Boolean(modalRoot && !modalRoot.classList.contains('hidden'));
}

function getFocusableElements(container: HTMLElement): HTMLElement[] {
  const nodes = container.querySelectorAll<HTMLElement>(
    'button:not([disabled]), input:not([disabled]), [tabindex]:not([tabindex="-1"])'
  );
  return [...nodes].filter((el) => el.tabIndex >= 0);
}

interface CachedOverlayRefs {
  viewport: HTMLElement;
  track: HTMLElement;
  progressFill: HTMLElement;
  progressInput: HTMLInputElement;
  playBtn: HTMLButtonElement;
  playIcon: HTMLElement;
  playLabel: HTMLElement;
  speedBtn: HTMLButtonElement;
  loopBtn: HTMLButtonElement;
  musicLabel: HTMLElement;
  musicToggleBtn: HTMLButtonElement;
  musicNextBtn: HTMLButtonElement;
}

export function createCreditsRollController(callbacks: CreditsRollHostCallbacks): CreditsRollController {
  let open = false;
  let playing = false;
  let pausedExternal = false;
  let speed: CreditsSpeed = 1;
  let loop = true;
  let offsetPx = 0;
  let maxOffsetPx = 0;
  let rafId: number | null = null;
  let lastFrameMs: number | null = null;
  let loopTimer: ReturnType<typeof setTimeout> | null = null;
  let overlayEl: HTMLElement | null = null;
  let refs: CachedOverlayRefs | null = null;
  let previousFocusedEl: HTMLElement | null = null;

  let pointerDragActive = false;
  let pointerStartY = 0;
  let pointerLastY = 0;
  let pointerTotalTravelPx = 0;
  let pointerMoved = false;

  const clearLoopFadeAndTimer = () => {
    if (loopTimer !== null) {
      clearTimeout(loopTimer);
      loopTimer = null;
    }
    overlayEl?.classList.remove('credits-looping-fade');
  };

  const stopRaf = () => {
    if (rafId !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(rafId);
    }
    rafId = null;
    lastFrameMs = null;
  };

  const endPointerDrag = (asClick: boolean) => {
    if (!pointerDragActive) return;
    const wasClick = asClick && !pointerMoved;
    pointerDragActive = false;
    pointerMoved = false;
    pointerTotalTravelPx = 0;
    if (wasClick) togglePlay();
  };

  const onWindowPointerMove = (e: PointerEvent) => {
    if (!pointerDragActive) return;
    const dy = pointerLastY - e.clientY;
    pointerLastY = e.clientY;
    pointerTotalTravelPx += Math.abs(dy);
    if (
      Math.abs(e.clientY - pointerStartY) >= CREDITS_DRAG_CLICK_THRESHOLD_PX ||
      pointerTotalTravelPx >= CREDITS_DRAG_CLICK_THRESHOLD_PX
    ) {
      pointerMoved = true;
    }
    scrollByDelta(dy);
  };

  const onWindowPointerUp = () => endPointerDrag(true);
  const onWindowPointerCancel = () => endPointerDrag(false);

  const measureMaxOffset = (): number => {
    if (!refs) return maxOffsetPx;
    const vh = refs.viewport.clientHeight || window.innerHeight || 720;
    const th = refs.track.scrollHeight || refs.track.offsetHeight || 0;
    const nextMax = Math.max(0, th - vh);
    if (nextMax > 0) maxOffsetPx = nextMax;
    return maxOffsetPx;
  };

  /**
   * Hot-path per-frame update: mutates ONLY GPU transform and progress bar
   * values using cached element references — zero DOM queries, zero innerHTML,
   * and zero forced synchronous layout.
   */
  const applyTransformAndProgress = () => {
    if (!refs) return;
    refs.track.style.transform = `translate3d(0, ${-offsetPx.toFixed(2)}px, 0)`;
    const progress = computeCreditsProgress(offsetPx, maxOffsetPx);
    refs.progressFill.style.width = `${(progress * 100).toFixed(2)}%`;
    refs.progressInput.value = String(Math.round(progress * 1000));
  };

  /**
   * Updates interactive button states/labels only when playback state, speed,
   * loop mode, or UI language changes — never on 60fps animation ticks.
   */
  const syncControlButtons = () => {
    if (!refs) return;
    const copy = getCreditsCopy(callbacks.getLang());
    refs.playBtn.setAttribute('aria-pressed', String(playing));
    refs.playIcon.textContent = playing ? '❚❚' : '▶';
    refs.playLabel.textContent = playing ? copy.pauseBtn : copy.playBtn;
    refs.speedBtn.textContent = `${speed}×`;
    refs.speedBtn.title = copy.speedTitle;
    refs.loopBtn.setAttribute('aria-pressed', String(loop));
    refs.loopBtn.classList.toggle('drawer-toggle-active', loop);
  };

  const syncMusicDisplay = () => {
    if (!refs) return;
    const copy = getCreditsCopy(callbacks.getLang());
    const music = callbacks.getMusicState();
    const trackInfo = music.trackArtist
      ? `${music.trackTitle} — ${music.trackArtist}`
      : music.trackTitle;
    refs.musicLabel.textContent = trackInfo;
    const effectivelyPlaying = music.enabled && !music.awaitingGesture;
    refs.musicToggleBtn.setAttribute('aria-pressed', String(effectivelyPlaying));
    refs.musicToggleBtn.textContent = effectivelyPlaying
      ? `♪ ${copy.muteScoreBtn}`
      : `♪ ${copy.enableScoreBtn}`;
    refs.musicToggleBtn.classList.toggle('btn-cobalt', !effectivelyPlaying);
    refs.musicToggleBtn.classList.toggle('btn-steel', effectivelyPlaying);
    refs.musicNextBtn.title = `${copy.nextTrackTitle} (${music.trackIndex + 1}/${Math.max(1, music.trackCount)})`;
    refs.musicNextBtn.disabled = !music.enabled || music.trackCount <= 1;
    refs.musicNextBtn.classList.toggle('opacity-45', refs.musicNextBtn.disabled);
  };

  const scheduleTick = (resetClock = true) => {
    if (!open || !playing || pausedExternal || rafId !== null || loopTimer !== null) return;
    if (typeof requestAnimationFrame !== 'function') return;
    if (resetClock) lastFrameMs = null;
    const step = (nowMs: number) => {
      rafId = null;
      if (!open || !playing || pausedExternal) return;
      const dtSec = lastFrameMs === null ? 0.016 : (nowMs - lastFrameMs) / 1000;
      lastFrameMs = nowMs;
      if (maxOffsetPx <= 0) {
        measureMaxOffset();
      }
      if (maxOffsetPx > 0) {
        const res = stepCreditsOffset({
          offsetPx,
          maxOffsetPx,
          dtSec,
          speed,
        });
        offsetPx = res.offsetPx;
        applyTransformAndProgress();
        if (res.reachedEnd) {
          if (loop) {
            overlayEl?.classList.add('credits-looping-fade');
            if (loopTimer !== null) clearTimeout(loopTimer);
            loopTimer = setTimeout(() => {
              loopTimer = null;
              if (!open) return;
              offsetPx = 0;
              applyTransformAndProgress();
              overlayEl?.classList.remove('credits-looping-fade');
              if (playing && !pausedExternal) scheduleTick(true);
            }, CREDITS_LOOP_PAUSE_MS);
            return;
          }
          playing = false;
          syncControlButtons();
          return;
        }
      }
      scheduleTick(false);
    };
    rafId = requestAnimationFrame(step);
  };

  const onWindowKeyDown = (e: KeyboardEvent) => {
    if (!open) return;
    if (isBlockingModalOpen()) return;
    if (e.ctrlKey || e.metaKey || e.altKey) return;

    const target = e.target as HTMLElement | null;
    if (target) {
      const tag = target.tagName;
      if (tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable) return;
      if (tag === 'INPUT' && target.id !== 'credits-progress-input') return;
    }

    if (e.key === 'Tab' && overlayEl) {
      const focusables = getFocusableElements(overlayEl);
      if (focusables.length > 0) {
        const active = document.activeElement as HTMLElement | null;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (!active || !overlayEl.contains(active)) {
          e.preventDefault();
          (e.shiftKey ? last : first).focus();
        } else if (e.shiftKey && active === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && active === last) {
          e.preventDefault();
          first.focus();
        }
      }
      return;
    }

    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopImmediatePropagation();
      close();
      return;
    }
    if (e.key === ' ' || e.code === 'Space') {
      e.preventDefault();
      togglePlay();
      return;
    }
    if (e.key === 'ArrowDown' || e.key === 'PageDown') {
      e.preventDefault();
      scrollByDelta(e.key === 'PageDown' ? CREDITS_KEY_STEP_PX * 3.5 : CREDITS_KEY_STEP_PX);
      return;
    }
    if (e.key === 'ArrowUp' || e.key === 'PageUp') {
      e.preventDefault();
      scrollByDelta(e.key === 'PageUp' ? -CREDITS_KEY_STEP_PX * 3.5 : -CREDITS_KEY_STEP_PX);
      return;
    }
    if (e.key === 'Home') {
      e.preventDefault();
      restart();
      return;
    }
    if (e.key === '+' || e.key === '=' || e.key === '>') {
      e.preventDefault();
      cycleSpeed(1);
      return;
    }
    if (e.key === '-' || e.key === '<') {
      e.preventDefault();
      cycleSpeed(-1);
    }
  };

  const onWindowResize = () => {
    if (!open) return;
    const prevProgress = computeCreditsProgress(offsetPx, maxOffsetPx);
    measureMaxOffset();
    offsetPx = clampCreditsOffset(prevProgress * maxOffsetPx, maxOffsetPx);
    applyTransformAndProgress();
  };

  const renderOverlayDom = () => {
    const lang = callbacks.getLang();
    const copy = getCreditsCopy(lang);
    const reduced = prefersReducedMotion();

    if (!overlayEl) {
      overlayEl = document.getElementById('credits-roll-overlay');
    }
    if (!overlayEl) {
      overlayEl = document.createElement('div');
      overlayEl.id = 'credits-roll-overlay';
      overlayEl.setAttribute('role', 'dialog');
      overlayEl.setAttribute('aria-modal', 'true');
      document.body.appendChild(overlayEl);
    }

    overlayEl.setAttribute('aria-label', copy.kicker);
    overlayEl.className = 'credits-roll-overlay';
    overlayEl.innerHTML = `
      <div class="credits-roll-vignette" aria-hidden="true"></div>
      <div id="credits-roll-viewport" class="credits-roll-viewport">
        <div id="credits-roll-track" class="credits-roll-track">
          ${buildCreditsTrackHtml(lang)}
        </div>
      </div>

      ${
        reduced
          ? `<div class="credits-reduced-note">${escHtml(copy.reducedMotionNote)}</div>`
          : ''
      }

      <div class="credits-hud-shell">
        <div class="credits-hud-bar floating-glass">
          <div class="credits-hud-progress-row">
            <div class="credits-progress-track">
              <div id="credits-progress-fill" class="credits-progress-fill"></div>
              <input id="credits-progress-input" type="range" min="0" max="1000" value="0" aria-label="${escHtml(copy.kicker)}" class="credits-progress-input" />
            </div>
            <span id="credits-music-label" class="credits-music-label"></span>
          </div>

          <div class="credits-hud-controls-row">
            <div class="flex items-center gap-1.5 shrink-0">
              <button id="credits-play-toggle" type="button" class="btn-cobalt h-8 px-3 rounded-[3px] text-xs font-semibold cursor-pointer inline-flex items-center gap-1.5">
                <span id="credits-play-icon" aria-hidden="true"></span>
                <span id="credits-play-label"></span>
              </button>
              <button id="credits-speed-btn" type="button" class="btn-steel h-8 min-w-[3.1rem] px-2.5 rounded-[3px] text-xs font-mono font-semibold cursor-pointer"></button>
              <button id="credits-restart-btn" type="button" class="btn-steel h-8 px-2.5 rounded-[3px] text-xs font-semibold cursor-pointer" title="${escHtml(copy.restartBtn)}">↺ ${escHtml(copy.restartBtn)}</button>
              <button id="credits-loop-btn" type="button" class="btn-steel h-8 px-2.5 rounded-[3px] text-xs font-semibold cursor-pointer" aria-pressed="${String(loop)}">${escHtml(copy.loopBtn)}</button>
            </div>

            <span class="hidden lg:inline-block text-[10px] text-[#7ca4cf] font-mono truncate px-2">${escHtml(copy.hintControls)}</span>

            <div class="flex items-center gap-1.5 shrink-0 ml-auto">
              <button id="credits-music-toggle" type="button" class="btn-steel h-8 px-2.5 rounded-[3px] text-xs font-semibold cursor-pointer whitespace-nowrap"></button>
              <button id="credits-music-next" type="button" class="btn-steel h-8 w-8 rounded-[3px] text-xs font-semibold cursor-pointer inline-flex items-center justify-center" aria-label="${escHtml(copy.nextTrackTitle)}">⏭</button>
              <button id="credits-close-btn" type="button" class="btn-amber h-8 px-3.5 rounded-[3px] text-xs font-bold uppercase cursor-pointer">${escHtml(copy.closeBtn)}</button>
            </div>
          </div>
        </div>
      </div>
    `;

    refs = {
      viewport: overlayEl.querySelector('#credits-roll-viewport') as HTMLElement,
      track: overlayEl.querySelector('#credits-roll-track') as HTMLElement,
      progressFill: overlayEl.querySelector('#credits-progress-fill') as HTMLElement,
      progressInput: overlayEl.querySelector('#credits-progress-input') as HTMLInputElement,
      playBtn: overlayEl.querySelector('#credits-play-toggle') as HTMLButtonElement,
      playIcon: overlayEl.querySelector('#credits-play-icon') as HTMLElement,
      playLabel: overlayEl.querySelector('#credits-play-label') as HTMLElement,
      speedBtn: overlayEl.querySelector('#credits-speed-btn') as HTMLButtonElement,
      loopBtn: overlayEl.querySelector('#credits-loop-btn') as HTMLButtonElement,
      musicLabel: overlayEl.querySelector('#credits-music-label') as HTMLElement,
      musicToggleBtn: overlayEl.querySelector('#credits-music-toggle') as HTMLButtonElement,
      musicNextBtn: overlayEl.querySelector('#credits-music-next') as HTMLButtonElement,
    };

    refs.viewport.addEventListener(
      'wheel',
      (e) => {
        e.preventDefault();
        scrollByDelta(e.deltaY * CREDITS_WHEEL_MULTIPLIER);
      },
      { passive: false }
    );
    refs.viewport.addEventListener('pointerdown', (e) => {
      if (e.button !== 0) return;
      pointerDragActive = true;
      pointerMoved = false;
      pointerStartY = e.clientY;
      pointerLastY = e.clientY;
      pointerTotalTravelPx = 0;
    });

    refs.playBtn.addEventListener('click', () => togglePlay());
    refs.speedBtn.addEventListener('click', () => cycleSpeed(1));
    overlayEl.querySelector('#credits-restart-btn')?.addEventListener('click', () => restart());
    refs.loopBtn.addEventListener('click', () => toggleLoop());
    overlayEl.querySelector('#credits-close-btn')?.addEventListener('click', () => close());
    refs.musicToggleBtn.addEventListener('click', () => {
      callbacks.onToggleMusic();
      syncMusicDisplay();
    });
    refs.musicNextBtn.addEventListener('click', () => {
      callbacks.onNextTrack();
      syncMusicDisplay();
    });
    refs.progressInput.addEventListener('input', () => {
      scrubToProgress(Number(refs?.progressInput.value ?? 0) / 1000);
    });

    measureMaxOffset();
    applyTransformAndProgress();
    syncControlButtons();
    syncMusicDisplay();
  };

  function openRoll(): void {
    if (open) {
      refreshLocale();
      syncMusicDisplay();
      return;
    }
    previousFocusedEl = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    open = true;
    offsetPx = 0;
    maxOffsetPx = 0;
    playing = !prefersReducedMotion();
    document.body.classList.add('credits-roll-active');
    renderOverlayDom();
    window.addEventListener('keydown', onWindowKeyDown, true);
    window.addEventListener('resize', onWindowResize);
    window.addEventListener('pointermove', onWindowPointerMove);
    window.addEventListener('pointerup', onWindowPointerUp);
    window.addEventListener('pointercancel', onWindowPointerCancel);
    window.addEventListener('blur', onWindowPointerCancel);
    callbacks.onEnsureMusicPlaying?.();
    syncMusicDisplay();
    refs?.playBtn.focus();
    if (playing && !pausedExternal) {
      scheduleTick();
    }
  }

  function close(): void {
    if (!open) return;
    open = false;
    playing = false;
    stopRaf();
    clearLoopFadeAndTimer();
    pointerDragActive = false;
    pointerMoved = false;
    pointerTotalTravelPx = 0;
    window.removeEventListener('keydown', onWindowKeyDown, true);
    window.removeEventListener('resize', onWindowResize);
    window.removeEventListener('pointermove', onWindowPointerMove);
    window.removeEventListener('pointerup', onWindowPointerUp);
    window.removeEventListener('pointercancel', onWindowPointerCancel);
    window.removeEventListener('blur', onWindowPointerCancel);
    document.body.classList.remove('credits-roll-active');
    if (overlayEl) {
      overlayEl.remove();
      overlayEl = null;
    }
    refs = null;
    const toRestore = previousFocusedEl;
    previousFocusedEl = null;
    if (toRestore && toRestore.isConnected) {
      try {
        toRestore.focus();
      } catch {
        // Ignore if element is no longer focusable
      }
    }
    callbacks.onClose?.();
  }

  function setPlaying(next: boolean): void {
    if (!open) return;
    clearLoopFadeAndTimer();
    if (next && maxOffsetPx > 0 && offsetPx >= maxOffsetPx - 1) {
      offsetPx = 0;
      applyTransformAndProgress();
    }
    playing = next;
    syncControlButtons();
    if (playing && !pausedExternal) {
      scheduleTick();
    } else {
      stopRaf();
    }
  }

  function togglePlay(): void {
    setPlaying(!playing);
  }

  function setSpeed(next: CreditsSpeed): void {
    speed = CREDITS_SPEED_OPTIONS.includes(next) ? next : 1;
    syncControlButtons();
  }

  function cycleSpeed(dir: 1 | -1 = 1): CreditsSpeed {
    speed = nextCreditsSpeed(speed, dir);
    syncControlButtons();
    return speed;
  }

  function toggleLoop(): void {
    loop = !loop;
    syncControlButtons();
  }

  function restart(): void {
    if (!open) return;
    clearLoopFadeAndTimer();
    offsetPx = 0;
    playing = true;
    applyTransformAndProgress();
    syncControlButtons();
    if (!pausedExternal) scheduleTick();
  }

  function scrubToProgress(fraction: number): void {
    if (!open) return;
    const wasLoopFading = loopTimer !== null;
    clearLoopFadeAndTimer();
    measureMaxOffset();
    const clampedFrac = Math.max(0, Math.min(1, Number.isFinite(fraction) ? fraction : 0));
    offsetPx = clampCreditsOffset(clampedFrac * maxOffsetPx, maxOffsetPx);
    applyTransformAndProgress();
    if (wasLoopFading && playing && !pausedExternal) {
      scheduleTick();
    }
  }

  function scrollByDelta(deltaPx: number): void {
    if (!open) return;
    const wasLoopFading = loopTimer !== null;
    clearLoopFadeAndTimer();
    measureMaxOffset();
    if (maxOffsetPx <= 0) return;
    offsetPx = clampCreditsOffset(offsetPx + deltaPx, maxOffsetPx);
    applyTransformAndProgress();
    if (wasLoopFading && playing && !pausedExternal) {
      scheduleTick();
    }
  }

  function refreshLocale(): void {
    if (!open) return;
    const prevProgress = computeCreditsProgress(offsetPx, maxOffsetPx);
    renderOverlayDom();
    measureMaxOffset();
    offsetPx = clampCreditsOffset(prevProgress * maxOffsetPx, maxOffsetPx);
    applyTransformAndProgress();
  }

  function setPausedExternal(paused: boolean): void {
    pausedExternal = paused;
    if (!open) return;
    if (pausedExternal) {
      stopRaf();
      clearLoopFadeAndTimer();
    } else if (playing) {
      if (maxOffsetPx > 0 && offsetPx >= maxOffsetPx && loop) {
        offsetPx = 0;
        applyTransformAndProgress();
      }
      scheduleTick();
    }
  }

  function getState(): CreditsRollState {
    return {
      open,
      playing,
      speed,
      loop,
      offsetPx,
      maxOffsetPx,
      progress: computeCreditsProgress(offsetPx, maxOffsetPx),
    };
  }

  function destroy(): void {
    close();
  }

  return {
    open: openRoll,
    close,
    togglePlay,
    setPlaying,
    setSpeed,
    cycleSpeed,
    toggleLoop,
    restart,
    scrubToProgress,
    scrollByDelta,
    refreshLocale,
    syncMusicDisplay,
    setPausedExternal,
    isOpen: () => open,
    getState,
    destroy,
  };
}
