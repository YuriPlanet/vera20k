import { playText } from '../../features/playText';
import {
  deleteLobbyAccount,
  fetchLobbyPlayerProfile,
  fetchRememberedAccount,
  forgetRememberedAccount,
  forgotLobbyPassword,
  isTauriRuntime,
  registerLobbyAccount,
  renameLobbyAccount,
  requestDeleteAccountCode,
  resetLobbyPassword,
  sendLobbyCommand,
  verifyLobbyAccount,
  type LobbyEventsPayload,
  type LobbyPlayerProfile,
  type LobbySignInRequest,
} from "../../backend/tauriBridge";
import { openConfirmModal } from "../../features/modals";
import { classifyLobbyError } from "../../features/onlineCompat";
import { joinPickedRoom } from "../../features/quickMatchRoom";
import {
  RANK_BADGES,
  badgeFromIndex,
  badgeFromOs,
  computeRankProgress,
  rankBadgeLabel,
  renderRankBadgeSvg,
  resolveRankBadge,
} from "../../features/rankBadges";
import type { SettingsTab } from "../../features/settingsModal";
import { MAPS } from "../../state/catalog";
import { persistConfig, recordRecentMap } from "../../state/persistence";
import { L, esc, isLiveOnline, mapText, state, tr } from "../../state/store";
import { formatEpochShort, pickLongestLabel, rankChevronSvg, showToast } from "../../ui/dom";
import {
  badgeNameFromIndex,
  getDisplayLobbies,
  lobbyHostLabel,
  localizeGameModeLabel,
  localizeRoomTitle,
  lookupLadderEntry,
  setLadderEntry,
} from "../../ui/rosterAndLobbyFormat";
import { closeModal, createModalSession, openModal, setActiveModalCleanup } from "./modalHost";

export type OnlineAuthTab = "signin" | "register" | "forgot" | "manage";
export type SignInInput = Partial<LobbySignInRequest> & {
  mode: "guest" | "password" | "remembered";
};

export interface AuthAndPlayerModalsDeps {
  renderAll: () => void;
  applyLobbyEvents: (payload: LobbyEventsPayload) => void;
  clearLocalOnlineSessionState: () => void;
  openAccountModal: (initialTab?: SettingsTab) => void;
  performSignIn: (req: SignInInput) => Promise<string | null>;
  performSignOut: () => Promise<void>;
  toggleChatDrawer: (force?: boolean) => void;
  triggerRealSkirmishLaunch: () => Promise<void>;
  triggerRealWatchMatch: (matchId: string, password?: string) => Promise<void>;
}

export function createAuthAndPlayerModals(deps: AuthAndPlayerModalsDeps) {
  const {
    renderAll,
    applyLobbyEvents,
    clearLocalOnlineSessionState,
    openAccountModal,
    performSignIn,
    performSignOut,
    toggleChatDrawer,
    triggerRealSkirmishLaunch,
    triggerRealWatchMatch,
  } = deps;

  function openJoinPasswordModal(roomName: string): void {
    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-full max-w-sm overflow-hidden">
        <div class="px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
          <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(L('Room Password Required', '需要房间密码', 'Raumpasswort erforderlich', 'ต้องใช้รหัสผ่านเข้าห้อง', 'Yêu cầu mật khẩu phòng'))}</h2>
          <button id="jp-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        <form id="jp-form" class="p-5 space-y-3 text-xs">
          <div class="text-[#9ec4ea]">${esc(roomName)}</div>
          <input id="jp-pass" type="password" required placeholder="${esc(L('Enter room password', '输入房间密码', 'Raumpasswort eingeben', 'กรอกรหัสผ่านห้อง', 'Nhập mật khẩu phòng'))}" class="sc-input w-full h-9 px-3 rounded-[2px] text-xs" />
          <div class="flex justify-end gap-2 pt-2">
            <button type="button" id="jp-cancel" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.cancel)}</button>
            <button type="submit" class="btn-amber h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer">${esc(tr().openLobbies.joinLobby)}</button>
          </div>
        </form>
      </div>
    `);
    root.querySelector('#jp-close')?.addEventListener('click', closeModal);
    root.querySelector('#jp-cancel')?.addEventListener('click', closeModal);
    root.querySelector('#jp-form')?.addEventListener('submit', async (e) => {
      e.preventDefault();
      const key = (root.querySelector('#jp-pass') as HTMLInputElement).value;
      closeModal();
      try {
        const ev = await joinPickedRoom(roomName, key);
        applyLobbyEvents(ev);
      } catch (err) {
        showToast(String(err), 'warning');
      }
    });
  }


  function openLaunchMatchModal(custom?: { title: string; subtitle: string }): void {
    const r = state.activeRoom;
    if (state.online.room.localMapPath) {
      recordRecentMap(state.online.room.localMapPath);
    }
    const title = custom?.title || `${L('STARTING ', '正在启动：', 'STARTE ', 'กำลังเริ่ม ', 'ĐANG MỞ ')}${localizeRoomTitle(r.name, r.nameZh, r.nameDe)}`;
    const sub = custom?.subtitle || `${mapText(r.mapId).name} · ${r.seats.length} ${L('participants', '名玩家', 'Teilnehmer', 'ผู้เข้าร่วม', 'người tham gia')}`;
    const canLaunchLocal = isTauriRuntime() && Boolean(state.engine.veraBin && state.engine.ra2Dir);

    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-full max-w-md overflow-hidden">
        <div class="px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
          <div><h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(title)}</h2><p class="text-xs text-[#92bae4]">${esc(sub)}</p></div>
          <button id="lm-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        <div class="p-5 space-y-2.5 text-xs">
          <div class="recessed-panel rounded-[2px] p-3 flex justify-between"><span>1. ${esc(L('Verify rules & map digest', '校验规则集与地图摘要', 'Regelwerk & Karten-Digest prüfen', 'ตรวจสอบชุดกติกาและแฮชแผนที่', 'Xác minh bộ luật & mã băm bản đồ'))}</span><span class="font-mono text-[#5ef0a2]">✓</span></div>
          <div id="ls-2" class="recessed-panel rounded-[2px] p-3 flex justify-between"><span>2. ${esc(L('Write spawn.ini & relay config', '写入 spawn.ini 与配置', 'spawn.ini & Relay-Konfiguration schreiben', 'เขียนไฟล์ spawn.ini และค่ารีเลย์', 'Ghi spawn.ini & cấu hình relay'))}</span><span class="font-mono text-[#72c4ff]">…</span></div>
          <div id="ls-3" class="recessed-panel rounded-[2px] p-3 flex justify-between opacity-50"><span>3. ${esc(L('Launch vera20k -SPAWN', '启动引擎 vera20k -SPAWN', 'Engine vera20k -SPAWN starten', 'เริ่มเอนจิน vera20k -SPAWN', 'Khởi chạy vera20k -SPAWN'))}</span><span class="font-mono text-[#82a8d2]">—</span></div>
          <div class="flex justify-end gap-2 pt-2">
            ${canLaunchLocal ? `<button id="lm-real-spawn" class="btn-amber h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Launch Local -SPAWN', '立即本地启动 (-SPAWN)', 'Lokal starten (-SPAWN)', 'เริ่มเกมในเครื่อง (-SPAWN)', 'Chạy cục bộ (-SPAWN)'))}</button>` : `<button id="lm-config-btn" class="btn-cobalt h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Set VERA20k Path', '配置 VERA20k 路径', 'VERA20k-Pfad festlegen', 'ตั้งค่าเส้นทาง VERA20k', 'Chọn đường dẫn VERA20k'))}</button>`}
            <button id="lm-close-btn" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.close)}</button>
          </div>
        </div>
      </div>
    `);
    root.querySelector('#lm-close')?.addEventListener('click', closeModal);
    root.querySelector('#lm-close-btn')?.addEventListener('click', closeModal);
    root.querySelector('#lm-real-spawn')?.addEventListener('click', () => {
      closeModal();
      void triggerRealSkirmishLaunch();
    });
    root.querySelector('#lm-config-btn')?.addEventListener('click', () => {
      closeModal();
      openAccountModal();
    });

    setTimeout(() => {
      const a = document.getElementById('ls-2');
      const b = document.getElementById('ls-3');
      if (!a || !b) return;
      a.lastElementChild!.className = 'font-mono text-[#5ef0a2]';
      a.lastElementChild!.textContent = '19ms ✓';
      b.classList.remove('opacity-50');
      b.lastElementChild!.className = 'font-mono text-[#fbbf24]';
      b.lastElementChild!.textContent = L('READY ✓', '就绪 ✓', 'BEREIT ✓', 'พร้อม ✓', 'SẴN SÀNG ✓');
    }, 550);
  }

  function openWatchLaunchModal(id: string): void {
    const w = getDisplayLobbies().find((x) => x.id === id && x.status === 'watch');
    if (!w) {
      showToast(
        L(
          'This match is no longer available to watch.',
          '该对局当前已不可观战。',
          'Dieses Match kann nicht mehr verfolgt werden.',
          'แมตช์นี้ไม่พร้อมให้รับชมอีกต่อไป',
          'Trận đấu này hiện không còn khả dụng để xem.'
        ),
        'warning'
      );
      return;
    }
    const needsPassword = Boolean(w.locked);
    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-full max-w-md overflow-hidden">
        <div class="px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
          <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(L('Watch Relay Stream', '连接中继观战流', 'Relay-Stream ansehen', 'เชื่อมต่อสตรีมชมสด', 'Xem luồng Relay trực tiếp'))}</h2>
          <button id="wm-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        <form id="wm-form" class="p-5 space-y-3 text-xs">
          <div class="recessed-panel rounded-[2px] p-3 space-y-1.5">
            <div class="font-bold text-white text-sm">${esc(localizeRoomTitle(w.name, w.nameZh, w.nameDe))}</div>
            ${w.rawMapName ? `<div class="flex justify-between text-[#96bce6]"><span>${esc(L('Map', '地图', 'Karte', 'แผนที่', 'Bản đồ'))}</span><span class="font-mono text-white">${esc(w.rawMapName)}</span></div>` : ''}
            <div class="flex justify-between text-[#96bce6]"><span>${esc(L('Relay Ticket', '中继票据', 'Relay-Ticket', 'ตั๋วรีเลย์', 'Vé Relay'))}</span><span class="font-mono text-white">${esc(L('Protocol v4 WatchGrant', '协议 v4 WatchGrant', 'Protokoll v4 WatchGrant', 'โปรโตคอล v4 WatchGrant', 'Giao thức v4 WatchGrant'))}</span></div>
            <div class="flex justify-between text-[#96bce6]"><span>${esc(L('Delay', '延迟', 'Verzögerung', 'ดีเลย์', 'Độ trễ'))}</span><span class="font-mono text-white">${(w.delaySeconds ?? 0) === 0 ? '0s' : `${w.delaySeconds}s`}</span></div>
          </div>
          ${
            needsPassword
              ? `<input id="wm-pass" type="password" required placeholder="${esc(L('Enter room password', '输入房间密码', 'Raumpasswort eingeben', 'กรอกรหัสผ่านห้อง', 'Nhập mật khẩu phòng'))}" class="sc-input w-full h-9 px-3 rounded-[2px] text-xs" />`
              : ''
          }
          <div class="flex items-center justify-end gap-2">
            <button type="button" id="wm-close-btn" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(tr().modals.close)}</button>
            ${
              isTauriRuntime()
                ? `<button type="submit" id="wm-launch-btn" class="btn-amber h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer">${esc(tr().watch.watchBtn)}</button>`
                : ''
            }
          </div>
        </form>
      </div>
    `);
    root.querySelector('#wm-close')?.addEventListener('click', closeModal);
    root.querySelector('#wm-close-btn')?.addEventListener('click', closeModal);
    root.querySelector('#wm-form')?.addEventListener('submit', (e) => {
      e.preventDefault();
      const key = (root.querySelector('#wm-pass') as HTMLInputElement | null)?.value;
      closeModal();
      void triggerRealWatchMatch(w.id, key);
    });
  }

  function openPlayerCard(name: string): void {
    const ou = tr().onlineUi;

    if (isTauriRuntime()) {
      const lad = lookupLadderEntry(name);
      const isBuddy = state.online.buddies.has(name);
      const renderProfileBody = (prof: LobbyPlayerProfile | null, loading: boolean, errMsg?: string) => {
        const badgeInfo =
          prof?.badge != null
            ? badgeFromIndex(prof.badge)
            : prof?.os != null
              ? badgeFromOs(prof.os, prof.rank)
              : lad?.badge
                ? resolveRankBadge(lad.badge)
                : RANK_BADGES[0];
        const osVal = prof?.os ?? lad?.os ?? null;
        const rankVal = prof?.rank ?? (lad && lad.rank > 0 ? lad.rank : null);
        const wins = prof?.wins ?? lad?.wins ?? 0;
        const losses = prof?.losses ?? lad?.losses ?? 0;
        const recentGames = prof?.games?.slice(0, 4) || [];
        const pastSeasons = prof?.seasons?.slice(0, 3) || [];
        const prog = computeRankProgress(osVal, badgeInfo, rankVal);
        return `
          <div class="glass-modal rounded-[4px] w-[min(94vw,470px)] max-h-[88vh] flex flex-col overflow-hidden">
            <div class="shrink-0 px-5 py-4 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
              <div class="flex items-center gap-3 min-w-0">
                ${renderRankBadgeSvg(badgeInfo, 40, { lang: state.lang, className: 'rank-badge-hero' })}
                <div class="min-w-0">
                  <div class="font-bold text-base text-white truncate">${esc(name)}</div>
                  <div class="text-xs text-[#92bae4] truncate">${esc(rankBadgeLabel(badgeInfo, state.lang))} · ${esc(lobbyHostLabel())}</div>
                </div>
              </div>
              <button id="pc-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
            </div>
            <div class="p-5 space-y-4 text-xs overflow-y-auto min-h-0">
              <div class="grid grid-cols-3 gap-2 text-center">
                <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">OS</div><div class="font-mono text-sm font-bold text-[#7cc8ff] mt-0.5">${osVal != null ? osVal.toFixed(1) : '—'}</div></div>
                <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('RANK', '排名', 'RANG', 'อันดับ', 'HẠNG'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">${rankVal ? `#${rankVal}` : '—'}</div></div>
                <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('W – L', '胜 – 负', 'S – N', 'ชนะ – แพ้', 'T – B'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">${wins}–${losses}</div></div>
              </div>
              ${
                osVal != null
                  ? `<div class="space-y-1">
                      <div class="flex items-center justify-between text-[11px] text-[#92bae4]">
                        <span>${esc(L(prog.summaryEn, prog.summaryZh, prog.summaryDe, prog.summaryTh, prog.summaryVi))}</span>
                        <span class="font-mono text-[#7cc8ff]">${prog.progressPct}%</span>
                      </div>
                      <div class="h-1.5 rounded-full bg-[#050e1e] border border-[#52a0f2]/20 overflow-hidden">
                        <div class="h-full rounded-full bg-gradient-to-r from-[#247be8] to-[#7ad4ff]" style="width:${prog.progressPct}%"></div>
                      </div>
                    </div>`
                  : ''
              }
              ${
                loading
                  ? `<div class="text-center text-[#84b0dc] py-2 font-mono">${esc(L('Loading live profile…', '正在从 Cloudflare 获取档案…', 'Lade Live-Profil…', 'กำลังโหลดโปรไฟล์สด…', 'Đang tải hồ sơ trực tiếp…'))}</div>`
                  : errMsg
                    ? `<div class="text-center text-[#84b0dc] py-1">${esc(errMsg)}</div>`
                    : recentGames.length > 0
                      ? `<div class="space-y-1.5">
                          <div class="text-[11px] font-semibold uppercase tracking-wider text-[#8cb2dc]">${esc(L('Recent Ranked Games', '最近排位对局', 'Letzte Ranglistenspiele', 'แมตช์จัดอันดับล่าสุด', 'Trận xếp hạng gần đây'))}</div>
                          ${recentGames
                            .map(
                              (g) => `
                            <div class="recessed-panel rounded-[2px] px-2.5 py-1.5 flex items-center justify-between">
                              <span class="truncate text-[#dbeeff] max-w-[200px]">${esc(g.map || localizeGameModeLabel(g.mode))}</span>
                              <span class="font-mono ${g.won ? 'text-[#5ef0a2]' : 'text-[#f87171]'}">${esc(g.won ? L('WIN', '胜', 'SIEG', 'ชนะ', 'THẮNG') : L('LOSS', '负', 'NIED.', 'แพ้', 'THUA'))} ${g.change >= 0 ? `+${g.change.toFixed(1)}` : g.change.toFixed(1)}</span>
                            </div>
                          `
                            )
                            .join('')}
                        </div>`
                      : ''
              }
              ${
                pastSeasons.length > 0
                  ? `<div class="space-y-1.5">
                      <div class="text-[11px] font-semibold uppercase tracking-wider text-[#8cb2dc]">${esc(L('Past Seasons', '历史赛季', 'Vergangene Saisons', 'ซีซันที่ผ่านมา', 'Các mùa trước'))}</div>
                      ${pastSeasons
                        .map((s) => {
                          const sb = badgeFromIndex(s.badge);
                          return `
                            <div class="recessed-panel rounded-[2px] px-2.5 py-1.5 flex items-center justify-between gap-2">
                              <span class="flex items-center gap-1.5 min-w-0">
                                ${renderRankBadgeSvg(sb, 18, { lang: state.lang })}
                                <span class="font-semibold text-white">S${s.season}</span>
                                <span class="text-[#92bae4] truncate">${esc(rankBadgeLabel(sb, state.lang))}</span>
                              </span>
                              <span class="font-mono text-[#7cc8ff] shrink-0">#${s.rank} · ${s.os.toFixed(1)}</span>
                            </div>
                          `;
                        })
                        .join('')}
                    </div>`
                  : ''
              }
              <div class="flex gap-2">
                <button id="pc-buddy" class="btn-steel flex-1 h-8 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(isBuddy ? ou.removeBuddy : ou.addBuddy)}</button>
                <button id="pc-locate" class="btn-steel flex-1 h-8 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(L('Locate', '定位房间', 'Orten', 'ค้นหาห้อง', 'Định vị'))}</button>
                <button id="pc-msg" class="btn-cobalt flex-1 h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Message', '发送私信', 'Nachricht', 'ส่งข้อความ', 'Nhắn tin'))}</button>
              </div>
            </div>
          </div>
        `;
      };

      const wireCardActions = (rootEl: HTMLElement) => {
        rootEl.querySelector('#pc-close')?.addEventListener('click', closeModal);
        rootEl.querySelector('#pc-buddy')?.addEventListener('click', () => {
          if (!state.online.connected) {
            openOnlineAuthModal();
            return;
          }
          const op = state.online.buddies.has(name) ? 'remove_buddy' : 'add_buddy';
          void sendLobbyCommand(op, { name })
            .then((ev) => {
              applyLobbyEvents(ev);
              if (op === 'add_buddy') state.online.buddies.add(name);
              else state.online.buddies.delete(name);
              closeModal();
              renderAll();
            })
            .catch((e) => showToast(String(e), 'warning'));
        });
        rootEl.querySelector('#pc-locate')?.addEventListener('click', () => {
          if (!state.online.connected) {
            openOnlineAuthModal();
            return;
          }
          closeModal();
          void sendLobbyCommand('locate', { name })
            .then((ev) => applyLobbyEvents(ev))
            .catch((e) => showToast(String(e), 'warning'));
        });
        rootEl.querySelector('#pc-msg')?.addEventListener('click', () => {
          closeModal();
          toggleChatDrawer(true);
          const inp = document.getElementById('bottom-chat-input') as HTMLInputElement | null;
          if (inp) {
            inp.value = `/page ${name} `;
            inp.focus();
          }
        });
      };

      const modalSession = createModalSession();
      const root = modalSession.open(renderProfileBody(null, true));
      wireCardActions(root);

      void fetchLobbyPlayerProfile(state.online.lobbyUrl, name)
        .then((prof) => {
          if (!modalSession.isActive()) return;
          root.innerHTML = renderProfileBody(prof, false);
          wireCardActions(root);
        })
        .catch(() => {
          if (!modalSession.isActive()) return;
          root.innerHTML = renderProfileBody(
            null,
            false,
            L(
              'No ranked profile yet (guest or unranked account).',
              '暂无排位历史记录（访客或未定级账号）',
              'Noch kein Ranglistenprofil (Gast- oder unbewertetes Konto).'
            ,
              'ยังไม่มีประวัติจัดอันดับ (ผู้เยี่ยมชมหรือบัญชียังไม่จัดอันดับ)',
              'Chưa có hồ sơ xếp hạng (tài khoản khách hoặc chưa đấu hạng).'
            )
          );
          wireCardActions(root);
        });
      return;
    }

    const p = state.onlinePlayers.find((x) => x.name.toLowerCase() === name.toLowerCase()) || {
      name,
      os: 30,
      badge: 'Major',
      rank: 94,
      wins: 12,
      losses: 10,
      region: 'EU',
      buddy: false,
    };
    const demoBadgeInfo = resolveRankBadge(p.badge);
    const demoProg = computeRankProgress(p.os, demoBadgeInfo, p.rank);
    const root = openModal(`
      <div class="glass-modal rounded-[4px] w-full max-w-sm overflow-hidden">
        <div class="px-5 py-4 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-3">
          <div class="flex items-center gap-3 min-w-0">${renderRankBadgeSvg(demoBadgeInfo, 40, { lang: state.lang, className: 'rank-badge-hero' })}<div class="min-w-0"><div class="font-bold text-base text-white truncate">${esc(p.name)}</div><div class="text-xs text-[#92bae4] truncate">${esc(rankBadgeLabel(demoBadgeInfo, state.lang))} · ${esc(p.region)}</div></div></div>
          <button id="pc-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
        </div>
        <div class="p-5 space-y-4 text-xs">
          <div class="grid grid-cols-3 gap-2 text-center">
            <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">OS</div><div class="font-mono text-sm font-bold text-[#7cc8ff] mt-0.5">${p.os.toFixed(1)}</div></div>
            <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('RANK', '排名', 'RANG', 'อันดับ', 'HẠNG'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">#${p.rank}</div></div>
            <div class="recessed-panel rounded-[2px] p-2.5"><div class="text-[#8cb2dc]">${esc(L('W – L', '胜 – 负', 'S – N', 'ชนะ – แพ้', 'T – B'))}</div><div class="font-mono text-sm font-bold text-white mt-0.5">${p.wins}–${p.losses}</div></div>
          </div>
          <div class="space-y-1">
            <div class="flex items-center justify-between text-[11px] text-[#92bae4]">
              <span>${esc(L(demoProg.summaryEn, demoProg.summaryZh, demoProg.summaryDe, demoProg.summaryTh, demoProg.summaryVi))}</span>
              <span class="font-mono text-[#7cc8ff]">${demoProg.progressPct}%</span>
            </div>
            <div class="h-1.5 rounded-full bg-[#050e1e] border border-[#52a0f2]/20 overflow-hidden">
              <div class="h-full rounded-full bg-gradient-to-r from-[#247be8] to-[#7ad4ff]" style="width:${demoProg.progressPct}%"></div>
            </div>
          </div>
          <div class="flex gap-2">
            <button id="pc-buddy" class="btn-steel flex-1 h-8 rounded-[2px] font-semibold uppercase cursor-pointer">${esc(p.buddy ? L('Remove Buddy', '移除好友', 'Freund entfernen', 'ลบเพื่อน', 'Xóa bạn bè') : L('Add Buddy', '加为好友', 'Freund hinzufügen', 'เพิ่มเพื่อน', 'Thêm bạn bè'))}</button>
            <button id="pc-msg" class="btn-cobalt flex-1 h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(L('Message', '发送私信', 'Nachricht', 'ส่งข้อความ', 'Nhắn tin'))}</button>
          </div>
        </div>
      </div>
    `);
    root.querySelector('#pc-close')?.addEventListener('click', closeModal);
    root.querySelector('#pc-buddy')?.addEventListener('click', () => {
      const found = state.onlinePlayers.find((x) => x.name.toLowerCase() === name.toLowerCase());
      if (found) found.buddy = !found.buddy;
      closeModal();
      renderAll();
    });
    root.querySelector('#pc-msg')?.addEventListener('click', () => {
      closeModal();
      toggleChatDrawer(true);
    });
  }

  function openOnlineAuthModal(
    initialTab: 'signin' | 'register' | 'forgot' | 'manage' = 'signin',
    prefillUser = '',
    inlineMsg: { tone: 'error' | 'ok'; text: string } | null = null,
    initialDeleteMode: 'password' | 'code' = 'password'
  ): void {
    const ou = tr().onlineUi;
    const session = createModalSession();
    let tab = initialTab;
    let deleteMode: 'password' | 'code' = initialDeleteMode;
    let busyAction: null | 'forgot' | 'reset' | 'rename' | 'delete-code' | 'delete' = null;
    let suppressPendingHostClear = false;
    const initialRegisteredNick =
      state.online.connected && !state.user.isGuest ? state.online.nickname || '' : '';
    const initialRemName = state.online.remembered?.name || '';
    const initialIsEmail = prefillUser.includes('@');
    let signInUserDraft: string | null = initialIsEmail ? '' : prefillUser || null;
    let regUserDraft = initialIsEmail ? '' : prefillUser;
    let forgotIdDraft = prefillUser || initialRegisteredNick || initialRemName;
    let resetCodeDraft = '';
    let resetPassDraft = '';
    let renameUserDraft = (initialIsEmail ? '' : prefillUser) || initialRegisteredNick || initialRemName;
    let renameNewUserDraft = '';
    let renamePassDraft = '';
    let deleteIdDraft = prefillUser || initialRegisteredNick || initialRemName;
    let deletePassDraft = '';
    let deleteCodeDraft = '';

    const renderModal = (msg: { tone: 'error' | 'ok'; text: string } | null) => {
      const rem = state.online.remembered;
      const isGuestConnected = state.online.connected && state.user.isGuest;
      const isBusy = busyAction !== null;
      const signInUserVal =
        signInUserDraft !== null ? signInUserDraft : rem?.name || state.user.name;
      suppressPendingHostClear = true;
      const root = session.open(`
        <div class="glass-modal account-dialog rounded-[4px] w-[min(94vw,590px)] max-h-[88vh] flex flex-col overflow-hidden">
          <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between gap-2">
            <div class="min-w-0">
              <h2 class="font-bold text-sm uppercase tracking-wider text-white" title="${esc(ou.authTitle)}">VERA 20000 Online</h2>
              <div class="text-[11px] font-mono text-[#7cb8ff] truncate">${esc(lobbyHostLabel())} · ${esc(L('Protocol v4', '协议 v4', 'Protokoll v4', 'โปรโตคอล v4', 'Giao thức v4'))}</div>
            </div>
            <button id="auth-close" aria-label="${esc(tr().modals.close)}" class="text-[#82a8d4] hover:text-white cursor-pointer shrink-0">✕</button>
          </div>
          <div class="p-5 space-y-4 text-xs overflow-y-auto min-h-0">
            ${
              state.online.connected
                ? `<div class="recessed-panel rounded-[2px] p-3.5 space-y-2 border border-[#36e388]/40">
                    <div class="flex items-center justify-between gap-2">
                      <div class="flex items-center gap-2">
                        <span class="w-2 h-2 rounded-full bg-[#36e388] live-dot text-[#36e388]"></span>
                        <span class="font-bold text-sm text-white">${esc(state.online.nickname || state.user.name)}</span>
                        <span class="px-1.5 py-0.5 rounded-[2px] font-mono text-[11px] bg-[#0e3622] text-[#5ef0a2]">${esc(
                          state.online.streamMode === 'ws' ? ou.connectedWs : ou.connectedPoll
                        )}</span>
                      </div>
                      <button id="auth-signout-btn" ${isBusy ? 'disabled' : ''} class="btn-steel h-7 px-3 rounded-[2px] text-[#fecaca] border-[#f87171]/50 hover:bg-[#52181d] font-semibold uppercase cursor-pointer">${esc(ou.signOutBtn)}</button>
                    </div>
                    ${state.online.motd ? `<div class="text-[#9ec4ea] pt-1 border-t border-[#52a0f2]/20">${esc(state.online.motd)}</div>` : ''}
                  </div>`
                : ''
            }

            <div class="grid grid-cols-4 gap-1">
              <button data-auth-tab="signin" aria-current="${tab === 'signin' ? 'page' : 'false'}" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'signin' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.tabSignIn)}</button>
              <button data-auth-tab="register" aria-current="${tab === 'register' ? 'page' : 'false'}" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'register' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.tabRegister)}</button>
              <button data-auth-tab="forgot" aria-current="${tab === 'forgot' ? 'page' : 'false'}" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'forgot' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(ou.tabForgot)}</button>
              <button data-auth-tab="manage" aria-current="${tab === 'manage' ? 'page' : 'false'}" ${isBusy ? 'disabled' : ''} class="inspector-tab ${tab === 'manage' ? 'active' : ''} h-8 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(playText('account'))}</button>
            </div>

            ${
              msg
                ? `<div class="px-3 py-2 rounded-[2px] border text-xs ${
                    msg.tone === 'ok'
                      ? 'bg-[#0b2a1c]/80 border-[#36e388]/50 text-[#7ff4b4]'
                      : 'bg-[#331015]/85 border-[#f87171]/55 text-[#fecaca]'
                  }">${esc(msg.text)}</div>`
                : ''
            }

            ${
              tab === 'signin'
                ? `
                  ${
                    rem && rem.hasToken && !state.online.connected
                      ? `<div class="recessed-panel rounded-[2px] p-2.5 flex items-center justify-between gap-2">
                          <button id="auth-remembered-btn" class="btn-amber flex-1 h-8 px-3 rounded-[2px] font-bold uppercase cursor-pointer">${esc(ou.rememberedBtn(rem.name))}</button>
                          <button id="auth-forget-btn" class="btn-steel h-8 px-2.5 rounded-[2px] text-[#9ec4ea] cursor-pointer">${esc(ou.forgetBtn)}</button>
                        </div>`
                      : ''
                  }
                  <form id="auth-signin-form" class="space-y-3">
                    <div>
                      <label for="auth-user" class="block text-[#94bce6] mb-1">${esc(ou.usernameLabel)}</label>
                      <input id="auth-user" value="${esc(signInUserVal)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                    </div>
                    <div>
                      <label for="auth-pass" class="block text-[#94bce6] mb-1">${esc(ou.passwordLabel)}</label>
                      <input id="auth-pass" type="password" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                    </div>
                    <label class="flex items-center gap-2 text-[#cfe6ff] cursor-pointer">
                      <input id="auth-remember" type="checkbox" checked class="accent-[#3698ff]" />
                      <span>${esc(ou.rememberLabel)}</span>
                    </label>
                    <button type="submit" ${state.online.signInBusy ? 'disabled' : ''} class="btn-amber w-full h-9 rounded-[2px] font-bold uppercase cursor-pointer">${esc(state.online.signInBusy ? ou.connectingLabel : ou.signInBtn)}</button>
                  </form>
                  <div class="pt-3 border-t border-[#52a0f2]/25 space-y-2">
                    <div class="flex gap-2">
                      <input id="auth-guest-name" aria-label="${esc(ou.playAsGuestBtn)}" value="${esc(state.user.name)}" placeholder="${esc(L('Guest nickname', '访客昵称', 'Gast-Spitzname', 'ชื่อผู้เยี่ยมชม', 'Tên khách'))}" class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                      <button id="auth-guest-btn" ${state.online.signInBusy ? 'disabled' : ''} class="btn-cobalt h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(ou.playAsGuestBtn)}</button>
                    </div>
                  </div>
                `
                : tab === 'register'
                  ? `
                    <form id="auth-reg-form" class="space-y-2.5">
                      <div>
                        <label for="reg-user" class="block text-[#94bce6] mb-1">${esc(ou.usernameLabel)}</label>
                        <input id="reg-user" value="${esc(regUserDraft)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                      </div>
                      <div>
                        <label for="reg-email" class="block text-[#94bce6] mb-1">${esc(ou.emailLabel)}</label>
                        <input id="reg-email" type="email" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                      </div>
                      <div>
                        <label for="reg-pass" class="block text-[#94bce6] mb-1">${esc(ou.passwordLabel)}</label>
                        <input id="reg-pass" type="password" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                      </div>
                      <button type="submit" class="btn-cobalt w-full h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(ou.sendCodeBtn)}</button>
                    </form>
                    <form id="auth-verify-form" class="pt-3 border-t border-[#52a0f2]/25 space-y-2">
                      <div class="flex gap-2">
                        <input id="ver-code" placeholder="${esc(ou.codeLabel)}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
                        <button type="submit" class="btn-amber h-8 px-4 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(ou.verifyBtn)}</button>
                      </div>
                    </form>
                  `
                  : tab === 'forgot'
                    ? `
                      <form id="auth-forgot-form" class="space-y-2.5">
                        <div>
                          <label class="block text-[#94bce6] mb-1">${esc(L('Username or registered email', '用户名或注册邮箱', 'Benutzername oder E-Mail-Adresse', 'ชื่อผู้ใช้หรืออีเมลที่ลงทะเบียน', 'Tên người dùng hoặc email đã đăng ký'))}</label>
                          <div class="flex gap-2">
                            <input id="fg-user" value="${esc(forgotIdDraft)}" placeholder="${esc(L('Username or email@example.com', '用户名或注册邮箱', 'Benutzername oder E-Mail', 'ชื่อผู้ใช้หรืออีเมล', 'Tên người dùng hoặc email'))}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                            <button type="submit" ${isBusy ? 'disabled' : ''} class="btn-cobalt h-8 px-3 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'forgot' ? L('Sending…', '发送中…', 'Sendet…', 'กำลังส่ง…', 'Đang gửi…') : ou.sendCodeBtn)}</button>
                          </div>
                        </div>
                      </form>
                      <form id="auth-reset-form" class="pt-3 border-t border-[#52a0f2]/25 space-y-2.5">
                        <div>
                          <label for="rs-code" class="block text-[#94bce6] mb-1">${esc(ou.codeLabel)}</label>
                          <input id="rs-code" value="${esc(resetCodeDraft)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] font-mono text-xs" />
                        </div>
                        <div>
                          <label for="rs-pass" class="block text-[#94bce6] mb-1">${esc(ou.newPasswordLabel)}</label>
                          <input id="rs-pass" type="password" value="${esc(resetPassDraft)}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                        </div>
                        <button type="submit" ${isBusy ? 'disabled' : ''} class="btn-amber w-full h-8 rounded-[2px] font-bold uppercase cursor-pointer">${esc(busyAction === 'reset' ? L('Resetting…', '重置中…', 'Setzt zurück…', 'กำลังรีเซ็ต…', 'Đang đặt lại…') : ou.resetBtn)}</button>
                      </form>
                    `
                    : `
                      ${
                        isGuestConnected
                          ? `<div class="px-3 py-2 rounded-[2px] border border-[#52a0f2]/35 bg-[#091c38]/75 text-[#b6d7f8]">${esc(
                              L(
                                'You are signed in as a Guest (no registered account). You can still rename or delete an existing registered account below.',
                                '当前为访客登录（无注册账号）。你仍可在下方管理或删除已有的注册账号。',
                                'Du bist als Gast angemeldet (kein registriertes Konto). Du kannst unten trotzdem ein bestehendes Konto verwalten oder löschen.',
                                'คุณกำลังเข้าสู่ระบบแบบผู้เยี่ยมชม (ไม่มีบัญชีลงทะเบียน) แต่ยังสามารถจัดการหรือลบบัญชีที่ลงทะเบียนไว้ด้านล่างได้',
                                'Bạn đang đăng nhập dạng Khách (chưa có tài khoản đăng ký). Bạn vẫn có thể quản lý hoặc xóa tài khoản đã đăng ký bên dưới.'
                              )
                            )}</div>`
                          : ''
                      }
                      <form id="auth-rename-form" class="space-y-2">
                        <div class="font-semibold uppercase tracking-wider text-[11px] text-[#7cc4ff]">${esc(
                          L('Rename Account (once per 30 days)', '更改用户名（每 30 天限一次）', 'Konto umbenennen (1× alle 30 Tage)', 'เปลี่ยนชื่อบัญชี (1 ครั้งต่อ 30 วัน)', 'Đổi tên tài khoản (1 lần / 30 ngày)')
                        )}</div>
                        <div class="grid grid-cols-2 gap-2">
                          <input id="rn-user" value="${esc(renameUserDraft)}" placeholder="${esc(L('Current username', '当前用户名', 'Aktueller Benutzername', 'ชื่อผู้ใช้ปัจจุบัน', 'Tên người dùng hiện tại'))}" required class="sc-input h-8 px-2.5 rounded-[2px] text-xs" />
                          <input id="rn-new-user" value="${esc(renameNewUserDraft)}" placeholder="${esc(L('New username', '新用户名', 'Neuer Benutzername', 'ชื่อผู้ใช้ใหม่', 'Tên người dùng mới'))}" required class="sc-input h-8 px-2.5 rounded-[2px] text-xs" />
                        </div>
                        <div class="flex gap-2">
                          <input id="rn-pass" type="password" value="${esc(renamePassDraft)}" placeholder="${esc(ou.passwordLabel)}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                          <button type="submit" ${isBusy ? 'disabled' : ''} class="btn-cobalt h-8 px-3.5 rounded-[2px] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'rename' ? L('Renaming…', '改名中…', 'Benennt um…', 'กำลังเปลี่ยนชื่อ…', 'Đang đổi tên…') : L('Rename', '改名', 'Umbenennen', 'เปลี่ยนชื่อ', 'Đổi tên'))}</button>
                        </div>
                      </form>
                      <form id="auth-delete-form" class="pt-3 border-t border-[#f87171]/30 space-y-2.5">
                        <div class="flex flex-wrap items-center justify-between gap-2">
                          <div class="font-semibold uppercase tracking-wider text-[11px] text-[#fca5a5]">${esc(
                            L('Delete Account Permanently', '永久删除账号（不可恢复）', 'Konto dauerhaft löschen', 'ลบบัญชีอย่างถาวร', 'Xóa vĩnh viễn tài khoản')
                          )}</div>
                          <div class="inline-flex items-center gap-1" role="group" aria-label="${esc(L('Deletion verification method', '删除验证方式', 'Löschbestätigung', 'วิธียืนยันการลบบัญชี', 'Cách xác minh xóa tài khoản'))}">
                            <button type="button" data-del-mode="password" ${isBusy ? 'disabled' : ''} aria-pressed="${deleteMode === 'password'}" class="h-6 px-2 rounded-[2px] text-[10px] font-semibold uppercase cursor-pointer ${deleteMode === 'password' ? 'btn-cobalt' : 'btn-steel'}">${esc(L('Password', '密码验证', 'Passwort', 'รหัสผ่าน', 'Mật khẩu'))}</button>
                            <button type="button" data-del-mode="code" ${isBusy ? 'disabled' : ''} aria-pressed="${deleteMode === 'code'}" class="h-6 px-2 rounded-[2px] text-[10px] font-semibold uppercase cursor-pointer ${deleteMode === 'code' ? 'btn-amber' : 'btn-steel'}">${esc(L('Forgot Password? (Email Code)', '忘记密码？邮箱验证码', 'Passwort vergessen? (E-Mail-Code)', 'ลืมรหัสผ่าน? (รหัสอีเมล)', 'Quên mật khẩu? (Mã email)'))}</button>
                          </div>
                        </div>
                        <input id="del-id" value="${esc(deleteIdDraft)}" placeholder="${esc(L('Username or registered email', '用户名或注册邮箱', 'Benutzername oder E-Mail-Adresse', 'ชื่อผู้ใช้หรืออีเมลที่ลงทะเบียน', 'Tên người dùng hoặc email đã đăng ký'))}" required class="sc-input w-full h-8 px-2.5 rounded-[2px] text-xs" />
                        ${
                          deleteMode === 'password'
                            ? `<div class="flex gap-2">
                                <input id="del-pass" type="password" value="${esc(deletePassDraft)}" placeholder="${esc(L('Current password', '当前密码', 'Aktuelles Passwort', 'รหัสผ่านปัจจุบัน', 'Mật khẩu hiện tại'))}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] text-xs" />
                                <button id="del-submit-btn" type="submit" ${isBusy ? 'disabled' : ''} class="btn-steel h-8 px-3.5 rounded-[2px] text-[#fecaca] border-[#f87171]/60 hover:bg-[#52181d] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'delete' ? L('Deleting…', '删除中…', 'Löscht…', 'กำลังลบ…', 'Đang xóa…') : L('Delete', '删除账号', 'Löschen', 'ลบบัญชี', 'Xóa'))}</button>
                              </div>`
                            : `<div class="space-y-2">
                                <div class="flex items-center justify-between gap-2 text-[11px] text-[#9cc6ee]">
                                  <span>${esc(L('Send a 6-digit deletion code to the account email, then enter it below.', '向账号邮箱发送 6 位删除验证码，然后在下方输入。', 'Sende einen 6-stelligen Löschcode an die Konto-E-Mail und gib ihn unten ein.', 'ส่งรหัสลบบัญชี 6 หลักไปยังอีเมลของบัญชี แล้วกรอกด้านล่าง', 'Gửi mã xóa 6 chữ số tới email tài khoản, sau đó nhập bên dưới.'))}</span>
                                  <button type="button" id="del-send-code-btn" ${isBusy ? 'disabled' : ''} class="btn-cobalt h-7 px-2.5 rounded-[2px] text-[11px] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'delete-code' ? L('Sending…', '发送中…', 'Sendet…', 'กำลังส่ง…', 'Đang gửi…') : L('Send Code', '发送验证码', 'Code senden', 'ส่งรหัส', 'Gửi mã'))}</button>
                                </div>
                                <div class="flex gap-2">
                                  <input id="del-code" value="${esc(deleteCodeDraft)}" placeholder="${esc(L('6-digit deletion code', '6 位删除验证码', '6-stelliger Löschcode', 'รหัสลบบัญชี 6 หลัก', 'Mã xóa 6 chữ số'))}" required class="sc-input flex-1 h-8 px-2.5 rounded-[2px] font-mono text-xs" />
                                  <button id="del-submit-btn" type="submit" ${isBusy ? 'disabled' : ''} class="btn-steel h-8 px-3.5 rounded-[2px] text-[#fecaca] border-[#f87171]/60 hover:bg-[#52181d] font-bold uppercase cursor-pointer shrink-0">${esc(busyAction === 'delete' ? L('Deleting…', '删除中…', 'Löscht…', 'กำลังลบ…', 'Đang xóa…') : L('Delete', '删除账号', 'Löschen', 'ลบบัญชี', 'Xóa'))}</button>
                                </div>
                              </div>`
                        }
                      </form>
                    `
            }
          </div>
        </div>
      `);
      suppressPendingHostClear = false;
      setActiveModalCleanup(() => {
        if (!suppressPendingHostClear && !state.online.connected) {
          state.pendingHostMap = null;
          state.pendingDeepLink = null;
        }
      });

      root.querySelector('#auth-close')?.addEventListener('click', closeModal);
      root.querySelector('#auth-signout-btn')?.addEventListener('click', async () => {
        if (busyAction) return;
        await performSignOut();
        if (!session.isActive()) return;
        openOnlineAuthModal('signin');
      });
      root.querySelectorAll<HTMLButtonElement>('[data-auth-tab]').forEach((btn) => {
        btn.onclick = () => {
          if (busyAction) return;
          tab = btn.dataset.authTab as 'signin' | 'register' | 'forgot' | 'manage';
          renderModal(null);
        };
      });
      root.querySelector('#auth-remembered-btn')?.addEventListener('click', async () => {
        const err = await performSignIn({ mode: 'remembered', remember: true });
        if (!session.isActive()) return;
        if (!err) closeModal();
        else renderModal({ tone: 'error', text: err });
      });
      root.querySelector('#auth-forget-btn')?.addEventListener('click', async () => {
        await forgetRememberedAccount(state.online.lobbyUrl).catch(() => {});
        state.online.remembered = null;
        if (!session.isActive()) return;
        suppressPendingHostClear = true;
        openOnlineAuthModal('signin');
      });
      root.querySelector('#auth-signin-form')?.addEventListener('submit', async (e) => {
        e.preventDefault();
        const user = (root.querySelector('#auth-user') as HTMLInputElement).value.trim();
        const pass = (root.querySelector('#auth-pass') as HTMLInputElement).value;
        const remember = (root.querySelector('#auth-remember') as HTMLInputElement).checked;
        signInUserDraft = user;
        const err = await performSignIn({ mode: 'password', nickname: user, password: pass, remember });
        if (!session.isActive()) return;
        if (!err) closeModal();
        else renderModal({ tone: 'error', text: err });
      });
      root.querySelector('#auth-guest-btn')?.addEventListener('click', async () => {
        const guestName = (root.querySelector('#auth-guest-name') as HTMLInputElement).value.trim();
        const err = await performSignIn({ mode: 'guest', nickname: guestName || state.user.name });
        if (!session.isActive()) return;
        if (!err) closeModal();
        else renderModal({ tone: 'error', text: err });
      });
      root.querySelector('#auth-reg-form')?.addEventListener('submit', async (e) => {
        e.preventDefault();
        const user = (root.querySelector('#reg-user') as HTMLInputElement).value.trim();
        const email = (root.querySelector('#reg-email') as HTMLInputElement).value.trim();
        const pass = (root.querySelector('#reg-pass') as HTMLInputElement).value;
        regUserDraft = user;
        try {
          await registerLobbyAccount(state.online.lobbyUrl, user, email, pass);
          if (!session.isActive()) return;
          renderModal({
            tone: 'ok',
            text: L(
              'Verification code sent to your email. Enter it below to verify.',
              '验证码已发送至邮箱，请在下方输入验证码完成注册。',
              'Bestätigungscode per E-Mail gesendet. Gib ihn unten ein, um das Konto zu bestätigen.'
            ,
              'ส่งรหัสยืนยันไปยังอีเมลของคุณแล้ว กรุณากรอกด้านล่างเพื่อยืนยันบัญชี',
              'Mã xác minh đã gửi tới email của bạn. Hãy nhập mã bên dưới để hoàn tất.'
            ),
          });
        } catch (err) {
          if (!session.isActive()) return;
          renderModal({ tone: 'error', text: String(err) });
        }
      });
      root.querySelector('#auth-verify-form')?.addEventListener('submit', async (e) => {
        e.preventDefault();
        const user = ((root.querySelector('#reg-user') as HTMLInputElement | null)?.value || regUserDraft).trim();
        const code = (root.querySelector('#ver-code') as HTMLInputElement).value.trim();
        if (!user) {
          renderModal({
            tone: 'error',
            text: L('Enter your username first.', '请先输入用户名。', 'Bitte gib zuerst deinen Benutzernamen ein.', 'กรุณากรอกชื่อผู้ใช้ก่อน', 'Hãy nhập tên người dùng trước.'),
          });
          return;
        }
        try {
          await verifyLobbyAccount(state.online.lobbyUrl, user, code);
          if (!session.isActive()) return;
          tab = 'signin';
          signInUserDraft = user;
          renderModal({
            tone: 'ok',
            text: L(
              'Account verified! You can now sign in with your password.',
              '账号验证成功！现在可以使用密码登录。',
              'Konto bestätigt! Du kannst dich jetzt mit deinem Passwort anmelden.'
            ,
              'ยืนยันบัญชีสำเร็จ! คุณสามารถเข้าสู่ระบบด้วยรหัสผ่านได้ทันที',
              'Xác minh tài khoản thành công! Bây giờ bạn có thể đăng nhập bằng mật khẩu.'
            ),
          });
        } catch (err) {
          if (!session.isActive()) return;
          renderModal({ tone: 'error', text: String(err) });
        }
      });
      root.querySelector('#auth-forgot-form')?.addEventListener('submit', async (e) => {
        e.preventDefault();
        if (busyAction) return;
        const identifier = (root.querySelector('#fg-user') as HTMLInputElement).value.trim();
        resetCodeDraft = (root.querySelector('#rs-code') as HTMLInputElement | null)?.value || resetCodeDraft;
        resetPassDraft = (root.querySelector('#rs-pass') as HTMLInputElement | null)?.value || resetPassDraft;
        if (!identifier) {
          renderModal({
            tone: 'error',
            text: L('Enter your username or registered email.', '请输入用户名或注册邮箱。', 'Bitte gib deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียน', 'Hãy nhập tên người dùng hoặc email đã đăng ký.'),
          });
          return;
        }
        forgotIdDraft = identifier;
        busyAction = 'forgot';
        renderModal(null);
        try {
          await forgotLobbyPassword(state.online.lobbyUrl, identifier);
          busyAction = null;
          if (!session.isActive()) return;
          renderModal({
            tone: 'ok',
            text: L(
              'If an account matches, a 6-digit recovery code was sent to its email (your username is included in the email).',
              '若账号存在，6 位恢复验证码已发送至绑定邮箱（邮件中会附带你的用户名）。',
              'Falls ein passendes Konto existiert, wurde ein 6-stelliger Code an die Konto-E-Mail gesendet (dein Benutzername steht in der E-Mail).',
              'หากพบบัญชีที่ตรงกัน ระบบได้ส่งรหัสกู้คืน 6 หลักไปยังอีเมลที่ผูกไว้แล้ว (อีเมลจะระบุชื่อผู้ใช้ของคุณด้วย)',
              'Nếu tài khoản tồn tại, mã khôi phục 6 chữ số đã được gửi tới email đăng ký (kèm tên người dùng của bạn).'
            ),
          });
        } catch (err) {
          busyAction = null;
          if (!session.isActive()) return;
          renderModal({ tone: 'error', text: String(err) });
        }
      });
      root.querySelector('#auth-reset-form')?.addEventListener('submit', async (e) => {
        e.preventDefault();
        if (busyAction) return;
        const identifier = ((root.querySelector('#fg-user') as HTMLInputElement | null)?.value ?? forgotIdDraft).trim();
        const code = (root.querySelector('#rs-code') as HTMLInputElement).value.trim();
        const pass = (root.querySelector('#rs-pass') as HTMLInputElement).value;
        forgotIdDraft = identifier;
        resetCodeDraft = code;
        resetPassDraft = pass;
        if (!identifier) {
          renderModal({
            tone: 'error',
            text: L('Enter your username or registered email first.', '请先输入用户名或注册邮箱。', 'Bitte gib zuerst deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียนก่อน', 'Hãy nhập tên người dùng hoặc email đã đăng ký trước.'),
          });
          return;
        }
        if (!code) {
          renderModal({
            tone: 'error',
            text: L('Enter the 6-digit recovery code from your email.', '请输入邮箱收到的 6 位恢复验证码。', 'Bitte gib den 6-stelligen Wiederherstellungscode aus deiner E-Mail ein.', 'กรุณากรอกรหัสกู้คืน 6 หลักจากอีเมลของคุณ', 'Hãy nhập mã khôi phục 6 chữ số từ email của bạn.'),
          });
          return;
        }
        busyAction = 'reset';
        renderModal(null);
        try {
          const res = await resetLobbyPassword(state.online.lobbyUrl, identifier, code, pass);
          const resolvedName =
            typeof res?.name === 'string' && res.name.trim()
              ? res.name.trim()
              : identifier.includes('@')
                ? ''
                : identifier;
          if (
            resolvedName &&
            state.online.connected &&
            !state.user.isGuest &&
            state.online.nickname &&
            state.online.nickname.toLowerCase() === resolvedName.toLowerCase()
          ) {
            clearLocalOnlineSessionState();
          }
          state.online.remembered = await fetchRememberedAccount(state.online.lobbyUrl).catch(() => null);
          busyAction = null;
          resetCodeDraft = '';
          resetPassDraft = '';
          renderAll();
          if (!session.isActive()) return;
          tab = 'signin';
          signInUserDraft = resolvedName;
          renderModal({
            tone: 'ok',
            text: resolvedName
              ? L(
                  `Password reset for "${resolvedName}"! Sign in with your new password.`,
                  `「${resolvedName}」的密码已重置！请使用新密码登录。`,
                  `Passwort für „${resolvedName}“ zurückgesetzt! Melde dich mit deinem neuen Passwort an.`,
                  `รีเซ็ตรหัสผ่านของ "${resolvedName}" สำเร็จ! เข้าสู่ระบบด้วยรหัสผ่านใหม่ได้เลย`,
                  `Đã đặt lại mật khẩu cho "${resolvedName}"! Hãy đăng nhập bằng mật khẩu mới.`
                )
              : L(
                  'Password reset! Sign in with your username and new password.',
                  '密码已重置！请使用用户名和新密码登录。',
                  'Passwort zurückgesetzt! Melde dich mit deinem Benutzernamen und neuen Passwort an.',
                  'รีเซ็ตรหัสผ่านสำเร็จ! เข้าสู่ระบบด้วยชื่อผู้ใช้และรหัสผ่านใหม่ได้เลย',
                  'Đặt lại mật khẩu thành công! Hãy đăng nhập bằng tên người dùng và mật khẩu mới.'
                ),
          });
        } catch (err) {
          busyAction = null;
          if (!session.isActive()) return;
          renderModal({ tone: 'error', text: String(err) });
        }
      });
      root.querySelector('#auth-rename-form')?.addEventListener('submit', async (e) => {
        e.preventDefault();
        if (busyAction) return;
        const oldName = (root.querySelector('#rn-user') as HTMLInputElement).value.trim();
        const newName = (root.querySelector('#rn-new-user') as HTMLInputElement).value.trim();
        const pass = (root.querySelector('#rn-pass') as HTMLInputElement).value;
        renameUserDraft = oldName;
        renameNewUserDraft = newName;
        renamePassDraft = pass;
        deleteIdDraft = (root.querySelector('#del-id') as HTMLInputElement | null)?.value ?? deleteIdDraft;
        busyAction = 'rename';
        renderModal(null);
        try {
          const res = await renameLobbyAccount(state.online.lobbyUrl, oldName, pass, newName);
          const finalName = String(res?.name || newName);
          if (
            state.online.connected &&
            !state.user.isGuest &&
            state.online.nickname &&
            state.online.nickname.toLowerCase() === oldName.toLowerCase()
          ) {
            clearLocalOnlineSessionState();
          }
          state.online.remembered = await fetchRememberedAccount(state.online.lobbyUrl).catch(() => null);
          busyAction = null;
          renameNewUserDraft = '';
          renamePassDraft = '';
          renderAll();
          if (!session.isActive()) return;
          signInUserDraft = finalName;
          tab = 'signin';
          renderModal({
            tone: 'ok',
            text: L(
              `Account renamed to "${finalName}". Sign in again with your new username.`,
              `账号已改名为「${finalName}」，请使用新用户名重新登录。`,
              `Konto in „${finalName}“ umbenannt. Melde dich mit deinem neuen Benutzernamen erneut an.`
            ,
              `เปลี่ยนชื่อบัญชีเป็น "${finalName}" แล้ว กรุณาเข้าสู่ระบบอีกครั้งด้วยชื่อใหม่`,
              `Đã đổi tên tài khoản thành "${finalName}". Hãy đăng nhập lại bằng tên mới.`
            ),
          });
        } catch (err) {
          busyAction = null;
          if (!session.isActive()) return;
          renderModal({ tone: 'error', text: String(err) });
        }
      });
      root.querySelectorAll<HTMLButtonElement>('[data-del-mode]').forEach((btn) => {
        btn.onclick = () => {
          if (busyAction) return;
          deleteIdDraft = (root.querySelector('#del-id') as HTMLInputElement | null)?.value.trim() ?? '';
          deletePassDraft = (root.querySelector('#del-pass') as HTMLInputElement | null)?.value ?? deletePassDraft;
          deleteCodeDraft = (root.querySelector('#del-code') as HTMLInputElement | null)?.value.trim() ?? deleteCodeDraft;
          renameUserDraft = (root.querySelector('#rn-user') as HTMLInputElement | null)?.value.trim() ?? renameUserDraft;
          deleteMode = btn.dataset.delMode === 'code' ? 'code' : 'password';
          renderModal(null);
        };
      });
      root.querySelector('#del-send-code-btn')?.addEventListener('click', async () => {
        if (busyAction) return;
        const identifier = (root.querySelector('#del-id') as HTMLInputElement | null)?.value.trim() || '';
        deleteIdDraft = identifier;
        deleteCodeDraft = (root.querySelector('#del-code') as HTMLInputElement | null)?.value.trim() ?? deleteCodeDraft;
        if (!identifier) {
          renderModal({
            tone: 'error',
            text: L('Enter your username or registered email first.', '请先输入用户名或注册邮箱。', 'Bitte gib zuerst deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียนก่อน', 'Hãy nhập tên người dùng hoặc email đã đăng ký trước.'),
          });
          return;
        }
        busyAction = 'delete-code';
        renderModal(null);
        try {
          await requestDeleteAccountCode(state.online.lobbyUrl, identifier);
          busyAction = null;
          if (!session.isActive()) return;
          renderModal({
            tone: 'ok',
            text: L(
              'If an account matches, a 6-digit deletion code was sent to its email. Enter it below to confirm deletion.',
              '若账号存在，6 位删除验证码已发送至绑定邮箱，请在下方输入以确认删除。',
              'Falls ein passendes Konto existiert, wurde ein 6-stelliger Löschcode an die Konto-E-Mail gesendet. Gib ihn unten ein.',
              'หากพบบัญชีที่ตรงกัน ระบบได้ส่งรหัสลบบัญชี 6 หลักไปยังอีเมลแล้ว กรุณากรอกด้านล่างเพื่อยืนยัน',
              'Nếu tài khoản tồn tại, mã xóa 6 chữ số đã được gửi tới email đăng ký. Nhập mã bên dưới để xác nhận.'
            ),
          });
        } catch (err) {
          busyAction = null;
          if (!session.isActive()) return;
          renderModal({ tone: 'error', text: String(err) });
        }
      });
      root.querySelector('#auth-delete-form')?.addEventListener('submit', (e) => {
        e.preventDefault();
        if (busyAction) return;
        const identifier = (root.querySelector('#del-id') as HTMLInputElement).value.trim();
        const pass = (root.querySelector('#del-pass') as HTMLInputElement | null)?.value || '';
        const code = (root.querySelector('#del-code') as HTMLInputElement | null)?.value.trim() || '';
        const modeSnapshot = deleteMode;
        deleteIdDraft = identifier;
        deletePassDraft = pass;
        deleteCodeDraft = code;
        if (!identifier) {
          renderModal({
            tone: 'error',
            text: L('Enter your username or registered email first.', '请先输入用户名或注册邮箱。', 'Bitte gib zuerst deinen Benutzernamen oder deine E-Mail-Adresse ein.', 'กรุณากรอกชื่อผู้ใช้หรืออีเมลที่ลงทะเบียนก่อน', 'Hãy nhập tên người dùng hoặc email đã đăng ký trước.'),
          });
          return;
        }
        if (modeSnapshot === 'code' && !code) {
          renderModal({
            tone: 'error',
            text: L('Enter the 6-digit deletion code from your email.', '请输入邮箱收到的 6 位删除验证码。', 'Bitte gib den 6-stelligen Löschcode aus deiner E-Mail ein.', 'กรุณากรอกรหัสลบบัญชี 6 หลักจากอีเมลของคุณ', 'Hãy nhập mã xóa 6 chữ số từ email của bạn.'),
          });
          return;
        }
        if (modeSnapshot === 'password' && !pass) {
          renderModal({
            tone: 'error',
            text: L('Enter your current password.', '请输入当前密码。', 'Bitte gib dein aktuelles Passwort ein.', 'กรุณากรอกรหัสผ่านปัจจุบันของคุณ', 'Hãy nhập mật khẩu hiện tại của bạn.'),
          });
          return;
        }
        openConfirmModal({
          title: L('Confirm Permanent Account Deletion', '确认永久删除账号', 'Dauerhafte Kontolöschung bestätigen', 'ยืนยันการลบบัญชีถาวร', 'Xác nhận xóa vĩnh viễn tài khoản'),
          message: L(
            `Permanently delete account "${identifier}" along with all ratings and standings? This cannot be undone.`,
            `确定要永久删除账号「${identifier}」及其所有天梯段位与记录吗？此操作无法撤销。`,
            `Konto „${identifier}“ samt aller Wertungen und Ranglistenplätze dauerhaft löschen? Dies kann nicht rückgängig gemacht werden.`
          ,
            `ต้องการลบบัญชี "${identifier}" พร้อมคะแนนและอันดับทั้งหมดอย่างถาวรหรือไม่? การดำเนินการนี้ไม่สามารถย้อนกลับได้`,
            `Xóa vĩnh viễn tài khoản "${identifier}" cùng toàn bộ điểm số và thứ hạng? Thao tác này không thể hoàn tác.`
          ),
          confirmLabel: L('Delete Forever', '永久删除', 'Dauerhaft löschen', 'ลบถาวร', 'Xóa vĩnh viễn'),
          cancelLabel: tr().modals.cancel,
          danger: true,
          openModal,
          closeModal,
          onConfirm: async () => {
            tab = 'manage';
            deleteMode = modeSnapshot;
            busyAction = 'delete';
            renderModal(null);
            try {
              const res = await deleteLobbyAccount(
                state.online.lobbyUrl,
                identifier,
                modeSnapshot === 'code' ? { code } : pass
              );
              const deletedName =
                typeof res?.name === 'string' && res.name.trim() ? res.name.trim() : identifier;
              if (
                state.online.connected &&
                !state.user.isGuest &&
                state.online.nickname &&
                state.online.nickname.toLowerCase() === deletedName.toLowerCase()
              ) {
                clearLocalOnlineSessionState();
              }
              state.online.remembered = await fetchRememberedAccount(state.online.lobbyUrl).catch(() => null);
              busyAction = null;
              deletePassDraft = '';
              deleteCodeDraft = '';
              renderAll();
              const okText = L('Account permanently deleted.', '账号已永久删除。', 'Konto dauerhaft gelöscht.', 'ลบบัญชีอย่างถาวรแล้ว', 'Đã xóa vĩnh viễn tài khoản.');
              if (!session.isActive()) {
                showToast(okText, 'success');
                return;
              }
              tab = 'signin';
              signInUserDraft = '';
              renderModal({ tone: 'ok', text: okText });
            } catch (err) {
              busyAction = null;
              if (!session.isActive()) {
                showToast(String(err), 'warning');
                return;
              }
              renderModal({ tone: 'error', text: String(err) });
            }
          },
        });
      });
    };

    renderModal(inlineMsg);
  }

  return {
    openJoinPasswordModal,
    openLaunchMatchModal,
    openWatchLaunchModal,
    openPlayerCard,
    openOnlineAuthModal,
  };
}
