import { forgetRejoin, isTauriRuntime } from '../backend/tauriBridge';
import { ART, getOnlineCoverForLang } from '../state/catalog';
import { L, esc, state } from '../state/store';

export interface OnlineAlertsCallbacks {
  renderAll: () => void;
  openUpdatesCenter: () => void;
  triggerResumeOnlineMatch: () => Promise<void>;
}

/** The button that takes the player back into a match that is still on. */
export function reconnectLabel(): string {
  return L('Reconnect to Match', '重连对局', 'Wiederverbinden', 'เชื่อมต่อกลับเข้าแมตช์', 'Kết nối lại trận');
}

export function renderOnlineStatusAlertsHtml(): string {
  const parts: string[] = [];
  if (state.online.upgradeRequiredMessage) {
    parts.push(`
      <div class="shrink-0 mb-2.5 px-3.5 py-2 rounded-[3px] bg-[#361218]/90 border border-[#f87171]/60 flex flex-wrap items-center justify-between gap-2 text-xs text-[#fecaca]">
        <span class="font-medium">${esc(state.online.upgradeRequiredMessage)}</span>
        <button id="lobby-upgrade-open-btn" class="btn-amber h-7 px-3 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(
          L('Open Updates', '打开更新中心', 'Updates öffnen', 'เปิดศูนย์อัปเดต', 'Mở Cập nhật')
        )}</button>
      </div>
    `);
  }
  if (state.online.maintenanceMessage) {
    parts.push(`
      <div class="shrink-0 mb-2.5 px-3.5 py-2 rounded-[3px] bg-[#2c1d06]/90 border border-[#f59e0b]/60 flex flex-wrap items-center justify-between gap-2 text-xs text-[#fde68a]">
        <span><strong class="uppercase tracking-wider mr-1.5">${esc(L('Maintenance', '服务器维护', 'Wartung', 'ปิดปรับปรุงเซิร์ฟเวอร์', 'Bảo trì'))}:</strong>${esc(
          state.online.maintenanceMessage
        )}</span>
        <button id="lobby-maint-dismiss-btn" class="text-[#fcd34d] hover:text-white cursor-pointer px-1">✕</button>
      </div>
    `);
  }
  const match = state.online.resumableMatch ?? state.online.rejoinOffer;
  if (match && !state.engine.running) {
    parts.push(`
      <div class="shrink-0 mb-2.5 px-3.5 py-2 rounded-[3px] bg-[#0b2342]/92 border border-[#58b4ff]/60 flex flex-wrap items-center justify-between gap-2 text-xs text-[#d6ecff]">
        <span>${esc(
          L(
            `Active online match detected (${match.mapName}) — reconnect to resume.`,
            `检测到进行中的在线对局（${match.mapName}），可重连恢复。`,
            `Laufendes Online-Match erkannt (${match.mapName}) — zum Fortsetzen wiederverbinden.`,
            `ตรวจพบแมตช์ออนไลน์ที่ยังไม่จบ (${match.mapName}) — เชื่อมต่อกลับเพื่อเล่นต่อ`,
            `Phát hiện trận trực tuyến đang diễn ra (${match.mapName}) — kết nối lại để tiếp tục.`
          )
        )}</span>
        <div class="flex items-center gap-1.5 shrink-0">
          <button id="lobby-resume-match-btn" ${state.online.rejoining ? 'disabled aria-busy="true"' : ''} class="btn-amber h-7 px-3 rounded-[2px] font-bold uppercase cursor-pointer">${esc(
            reconnectLabel()
          )}</button>
          <button id="lobby-dismiss-resume-btn" class="btn-steel h-7 px-2 rounded-[2px] cursor-pointer">✕</button>
        </div>
      </div>
    `);
  }
  return parts.join('');
}

export function handleOnlineStatusAlertClick(
  target: HTMLElement,
  cb: OnlineAlertsCallbacks
): boolean {
  if (target.closest('#lobby-upgrade-open-btn')) {
    cb.openUpdatesCenter();
    return true;
  }
  if (target.closest('#lobby-maint-dismiss-btn')) {
    state.online.maintenanceMessage = null;
    cb.renderAll();
    return true;
  }
  if (target.closest('#lobby-resume-match-btn')) {
    void cb.triggerResumeOnlineMatch();
    return true;
  }
  if (target.closest('#lobby-dismiss-resume-btn')) {
    if (state.online.rejoining) return true;
    const match = state.online.resumableMatch ?? state.online.rejoinOffer;
    if (match && isTauriRuntime()) void forgetRejoin(match.matchId).catch(() => {});
    state.online.rejoinOffer = null;
    state.online.resumableMatch = null;
    cb.renderAll();
    return true;
  }
  return false;
}

export function renderVeraOnlineCoverPanelHtml(opts: {
  imgId: string;
  logoId?: string;
  legalId?: string;
  captionId?: string;
  panelClass: string;
}): string {
  return `
    <div class="vera-online-cover relative shrink-0 min-h-0 overflow-hidden border-b md:border-b-0 md:border-r border-[#52a0f2]/30 bg-[#040c1a] select-none ${opts.panelClass}">
      <img
        id="${opts.imgId}"
        src="${getOnlineCoverForLang(state.lang)}"
        draggable="false"
        alt="${esc(
          L(
            'Special Agent Tanya — VERA 20000 Online cover art',
            '谭雅特工 — VERA 20000 Online 封面插画',
            'Spezialagentin Tanya — Titelbild für VERA 20000 Online',
            'สายลับพิเศษทันย่า — ภาพปก VERA 20000 Online',
            'Đặc vụ Tanya — Ảnh bìa VERA 20000 Online'
          )
        )}"
        class="block w-full h-full md:absolute md:inset-0 lg:static lg:h-full lg:w-auto lg:max-w-full object-cover object-[center_8%] md:object-top"
      />
      <div class="vera-online-cover-scrim absolute inset-0 pointer-events-none"></div>
      <div class="vera-online-cover-caption-bar absolute inset-x-0 bottom-0 pointer-events-none hidden md:flex flex-col items-start">
        <img
          ${opts.logoId ? `id="${opts.logoId}" ` : ''}src="${ART.onlineCoverLogo}"
          draggable="false"
          alt="Command &amp; Conquer VERA20K"
          class="vera-online-cover-logo"
        />
        <div${opts.legalId ? ` id="${opts.legalId}"` : ''} class="vera-online-cover-legal">
          <div class="vera-online-cover-legal-primary">${esc(
            L(
              'VERA20K © 2026 VERA20K contributors. All Rights Reserved.',
              'VERA20K © 2026 VERA20K 贡献者。保留所有权利。',
              'VERA20K © 2026 die Mitwirkenden an VERA20K. Alle Rechte vorbehalten.',
              'VERA20K © 2026 ผู้ร่วมพัฒนา VERA20K สงวนลิขสิทธิ์',
              'VERA20K © 2026 Các cộng tác viên VERA20K. Bảo lưu mọi quyền.'
            )
          )}</div>
          <div>${esc(
            L(
              'You may share it under the GNU GPL v3. It has no warranty.',
              '你可以依据 GNU GPL v3 分享本软件。本软件不附带任何担保。',
              'Du darfst es unter der GNU GPL v3 weitergeben. Es gibt keine Gewährleistung.',
              'คุณแบ่งปันโปรแกรมนี้ได้ภายใต้ GNU GPL v3 โปรแกรมนี้ไม่มีการรับประกันใด ๆ',
              'Bạn có thể chia sẻ theo GNU GPL v3. Phần mềm không có bảo hành.'
            )
          )}</div>
          <div>${esc(
            L(
              'License and source: github.com/YuriPlanet/vera20k',
              '许可证和源代码：github.com/YuriPlanet/vera20k',
              'Lizenz und Quellcode: github.com/YuriPlanet/vera20k',
              'สัญญาอนุญาตและซอร์สโค้ด: github.com/YuriPlanet/vera20k',
              'Giấy phép và mã nguồn: github.com/YuriPlanet/vera20k'
            )
          )}</div>
        </div>
        <div${opts.captionId ? ` id="${opts.captionId}"` : ''} class="vera-online-cover-caption font-medium text-[#d8ecff]/90 drop-shadow-[0_1px_4px_rgba(0,0,0,0.9)]">
          ${esc(
            L(
              'Ranked Ladder · Global Lobbies · Live Relay',
              '排位天梯 · 全球大厅 · 实时中继',
              'Rangliste · Globale Lobbys · Live-Relay',
              'จัดอันดับ · ล็อบบี้โลก · รีเลย์สด',
              'Xếp hạng · Sảnh toàn cầu · Relay trực tiếp'
            )
          )}
        </div>
      </div>
    </div>
  `;
}
