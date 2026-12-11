import { ART } from '../state/catalog';
import { L, esc, state } from '../state/store';

export interface OnlineAlertsCallbacks {
  renderAll: () => void;
  openUpdatesCenter: () => void;
  triggerResumeOnlineMatch: () => Promise<void>;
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
  if (state.online.resumableMatch && !state.engine.running) {
    parts.push(`
      <div class="shrink-0 mb-2.5 px-3.5 py-2 rounded-[3px] bg-[#0b2342]/92 border border-[#58b4ff]/60 flex flex-wrap items-center justify-between gap-2 text-xs text-[#d6ecff]">
        <span>${esc(
          L(
            `Active online match detected (${state.online.resumableMatch.mapName}) — reconnect to resume.`,
            `检测到进行中的在线对局（${state.online.resumableMatch.mapName}），可重连恢复。`,
            `Laufendes Online-Match erkannt (${state.online.resumableMatch.mapName}) — zum Fortsetzen wiederverbinden.`,
            `ตรวจพบแมตช์ออนไลน์ที่ยังไม่จบ (${state.online.resumableMatch.mapName}) — เชื่อมต่อกลับเพื่อเล่นต่อ`,
            `Phát hiện trận trực tuyến đang diễn ra (${state.online.resumableMatch.mapName}) — kết nối lại để tiếp tục.`
          )
        )}</span>
        <div class="flex items-center gap-1.5 shrink-0">
          <button id="lobby-resume-match-btn" class="btn-amber h-7 px-3 rounded-[2px] font-bold uppercase cursor-pointer">${esc(
            L('Reconnect to Match', '重连对局', 'Wiederverbinden', 'เชื่อมต่อกลับเข้าแมตช์', 'Kết nối lại trận')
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
    state.online.resumableMatch = null;
    cb.renderAll();
    return true;
  }
  return false;
}

export function renderVeraOnlineCoverPanelHtml(opts: {
  imgId: string;
  captionId?: string;
  panelClass: string;
}): string {
  return `
    <div class="vera-online-cover relative shrink-0 min-h-0 overflow-hidden border-b md:border-b-0 md:border-r border-[#52a0f2]/30 bg-[#040c1a] select-none ${opts.panelClass}">
      <img
        id="${opts.imgId}"
        src="${ART.onlineCover}"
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
      <div class="vera-online-cover-caption-bar absolute inset-x-0 bottom-0 pointer-events-none flex items-end justify-between gap-2">
        <div${opts.captionId ? ` id="${opts.captionId}"` : ''} class="vera-online-cover-caption hidden md:block font-medium text-[#d8ecff]/90 drop-shadow-[0_1px_4px_rgba(0,0,0,0.9)]">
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
