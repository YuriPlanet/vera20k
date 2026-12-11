import {
  refreshLobbySnapshot,
  type LobbySignInRequest,
  type LobbySnapshotEvent,
} from '../backend/tauriBridge';
import type { ContributorCredit } from '../features/creditsData';
import {
  pickWatchLiveCreditsSpotlight,
  renderWatchLiveCreditsShowcaseHtml,
} from '../features/creditsRoll';
import { buildDiscordWatchInviteText, copyTextToClipboard } from '../features/invites';
import { renderRankBadgeSvg } from '../features/rankBadges';
import { MAPS, type PreviewSlot } from '../state/catalog';
import { L, esc, isLiveOnline, mapText, state, tr } from '../state/store';
import { setStageDelegation, showToast } from '../ui/dom';
import {
  buildCurrentMapPreviewIndex,
  resolvePreviewForMapName,
  setHtmlPreservingImages,
  wirePreviewFallbackImages,
} from '../ui/mapPreviews';
import {
  localizePreviewTeamTitle,
  localizeRoomTitle,
  mapLiveMatchToRoom,
  resolvePlayerBadgeForDisplay,
} from '../ui/rosterAndLobbyFormat';
import type { OnlineAuthTab, SignInInput } from './modals/authAndPlayerModals';

export interface WatchLiveViewContext {
  isCreditsUiEnabled: () => boolean;
  openCreditsRoll: () => void;
  setTopSection: (section: string, preferredSub?: string) => void;
  openWatchLaunchModal: (id: string) => void;
  openOnlineAuthModal: (tab?: OnlineAuthTab, prefill?: string) => void;
  performSignIn: (req: SignInInput) => Promise<string | null>;
  ensureOnlineMapCatalog: (force?: boolean, silent?: boolean) => Promise<void>;
  applyLobbySnapshot: (snap: LobbySnapshotEvent) => void;
  refreshOnlinePublicData: () => Promise<void>;
}

let watchLiveCreditsSpotlight: ContributorCredit[] | null = null;

export function resetWatchLiveSpotlight(): void {
  watchLiveCreditsSpotlight = null;
}

export function renderWatchLive(stage: HTMLElement, ctx: WatchLiveViewContext): void {
  const t = tr().watch;
  const ou = tr().onlineUi;
  const creditsUiEnabled = ctx.isCreditsUiEnabled();
  const liveRooms = isLiveOnline()
    ? state.online.liveMatches.map((m) => mapLiveMatchToRoom(m, 'watch'))
    : state.rooms.filter((r) => r.status === 'watch');
  const watchPreviewIdx = buildCurrentMapPreviewIndex();
  if (creditsUiEnabled && liveRooms.length === 0) {
    if (!watchLiveCreditsSpotlight) {
      watchLiveCreditsSpotlight = pickWatchLiveCreditsSpotlight();
    }
  } else {
    watchLiveCreditsSpotlight = null;
  }

  setHtmlPreservingImages(
    stage,
    `
    <div class="shrink-0 mb-3 flex flex-wrap items-center justify-between gap-3">
      <h1 class="text-xl sm:text-2xl font-bold uppercase text-white title-glow leading-none">${esc(t.title)}</h1>
      ${
        creditsUiEnabled || isLiveOnline()
          ? `<div class="flex items-center gap-2">
              ${
                creditsUiEnabled
                  ? `<button id="watch-header-credits-btn" type="button" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer inline-flex items-center gap-1.5">
                      <span aria-hidden="true">▶</span>
                      <span>${esc(L('Credits', '制作人员', 'Abspann', 'เครดิต', 'Ghi công'))}</span>
                    </button>`
                  : ''
              }
              ${
                isLiveOnline()
                  ? `${!state.online.connected ? `<button id="watch-signin-btn" class="btn-amber h-8 px-4 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>` : ''}
                     <button id="watch-refresh-btn" class="btn-steel h-8 px-3 rounded-[2px] text-xs font-semibold uppercase cursor-pointer">${esc(tr().engineUi.refreshBtn)}</button>`
                  : ''
              }
            </div>`
          : ''
      }
    </div>
    ${
      liveRooms.length === 0
        ? `<div class="flex-1 min-h-0 overflow-y-auto pr-1">
            <div id="watch-empty-panel" class="floating-glass rounded-[4px] overflow-hidden">
              <div class="p-6 sm:p-7 flex flex-col items-center justify-center text-center gap-3.5">
                <div class="text-base font-bold text-white">${esc(ou.noWatchMatches)}</div>
                <p class="text-xs text-[#92b8e2] max-w-md">
                  ${esc(
                    !state.online.connected && isLiveOnline()
                      ? L(
                          'Sign in with a VERA 20000 Online account or join as a guest to discover and spectate live Cloudflare relay matches.',
                          '请先登录 VERA 20000 Online 账号或以访客连接，即可查看并实时观战正在进行的 Cloudflare 中继对局。',
                          'Melde dich mit einem Konto für VERA 20000 Online an oder tritt als Gast bei, um laufende Cloudflare-Relay-Partien anzusehen.',
                          'ลงชื่อเข้าใช้บัญชี VERA 20000 Online หรือเข้าแบบผู้เยี่ยมชมเพื่อค้นหาและรับชมแมตช์สดผ่านรีเลย์ Cloudflare',
                          'Đăng nhập tài khoản VERA 20000 Online hoặc vào với tư cách khách để khám phá và xem trực tiếp các trận đấu qua Cloudflare Relay.'
                        )
                      : L(
                          'Whenever a watchable multiplayer match is running on VERA 20000 Online, it will appear here with one-click VERA20k relay spectating.',
                          '当有玩家开启允许观战的多人对局时，这里会实时显示并支持一键启动 VERA20k 观战。',
                          'Sobald ein Mehrspielermatch mit Zuschauerfunktion auf VERA 20000 Online läuft, erscheint es hier zum direkten Zuschauen.',
                          'เมื่อมีแมตช์ออนไลน์ที่เปิดให้เข้าชมกำลังแข่งขัน รายการจะแสดงที่นี่และคลิกเดียวเพื่อเปิดชมผ่าน VERA20k ได้ทันที',
                          'Khi có trận đấu trực tuyến cho phép khán giả đang diễn ra trên VERA 20000 Online, trận sẽ hiện tại đây để vào xem chỉ với một cú nhấp.'
                        )
                  )}
                </p>
                <div class="flex flex-wrap items-center justify-center gap-2">
                  ${
                    !state.online.connected && isLiveOnline()
                      ? `<button id="watch-empty-signin" class="btn-amber h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
                         <button id="watch-empty-guest" class="btn-cobalt h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(ou.playAsGuestBtn)}</button>`
                      : `<button id="watch-empty-refresh" class="btn-cobalt h-9 px-5 rounded-[2px] text-xs font-bold uppercase cursor-pointer">${esc(tr().engineUi.refreshBtn)}</button>`
                  }
                </div>
              </div>
              ${
                creditsUiEnabled
                  ? renderWatchLiveCreditsShowcaseHtml(state.lang, { spotlight: watchLiveCreditsSpotlight ?? undefined })
                  : ''
              }
            </div>
          </div>`
        : `<div class="grid grid-cols-1 lg:grid-cols-2 2xl:grid-cols-3 gap-5 overflow-y-auto flex-1 min-h-0 lg:max-h-[860px] pr-1 content-start">
            ${liveRooms
              .map((w) => {
                const m = MAPS[w.mapId] || MAPS.heck;
                const mt = w.rawMapName ? { ...mapText(m.id), name: w.rawMapName } : mapText(m.id);
                const wName = localizeRoomTitle(w.name, w.nameZh, w.nameDe);
                const wPrev = resolvePreviewForMapName(w.rawMapName || mt.name, m, watchPreviewIdx, {
                  fullSize: true,
                  warmLocal: false,
                  allowFeaturedFallback: !w.rawMapName,
                });
                return `
                <div class="floating-glass rounded-[4px] overflow-hidden flex flex-col">
                  <div class="relative aspect-[16/9] overflow-hidden border-b border-[#52a0f2]/30 bg-[#040a14]">
                    <img src="${esc(wPrev.src)}" alt="${esc(mt.name)}" ${wPrev.isWeb ? 'referrerpolicy="no-referrer"' : ''} data-preview-fallback-src="${esc(wPrev.fallbackSrc)}" ${wPrev.isWeb && wPrev.onlineSha ? `data-preview-online-sha="${esc(wPrev.onlineSha)}"` : ''} class="w-full h-full object-cover" />
                    <div class="absolute inset-0 bg-gradient-to-t from-[#050c19] via-[#050c19]/25 to-transparent"></div>
                    <div class="absolute top-3 left-3 flex items-center gap-2">
                      <span class="px-2 py-0.5 rounded-[2px] text-xs font-mono font-bold bg-[#9a1b1b]/90 border border-[#ff6b6b] text-white">${esc(w.delaySeconds === 0 ? t.live0s : `${w.delaySeconds ?? 120}s`)}</span>
                      <span class="px-2 py-0.5 rounded-[2px] text-xs font-mono bg-[#061224]/85 border border-[#52a8ff]/45 text-[#c8e4ff]">${esc(w.elapsed || '00:00')}</span>
                    </div>
                    <div class="absolute bottom-3 left-3 right-3 flex items-end justify-between gap-2">
                      <div>
                        <div class="text-base font-bold text-white">${esc(wName)}</div>
                        <div class="text-xs text-[#a4ccf4]">${esc(mt.name)} · ${esc(w.format)} · ${w.watchers ?? 0}/${w.maxWatchers ?? 16} ${esc(t.watchersWord)}</div>
                      </div>
                      <div class="flex items-center gap-1.5 shrink-0">
                        <button data-share-watch-id="${esc(w.id)}" data-share-watch-name="${esc(wName)}" data-share-watch-map="${esc(mt.name)}" data-share-watch-fmt="${esc(w.format)}" class="btn-steel h-9 px-3 rounded-[3px] text-xs font-semibold cursor-pointer" title="${esc(L('Copy Discord Watch Invite', '复制 Discord 观战邀请', 'Discord-Zuschauereinladung kopieren', 'คัดลอกลิงก์ชวนชมสดสำหรับ Discord', 'Sao chép lời mời xem trực tiếp Discord'))}">${esc(L('Share', '分享', 'Teilen', 'แชร์', 'Chia sẻ'))}</button>
                        <button data-watch-id="${esc(w.id)}" class="btn-amber h-9 px-5 rounded-[3px] text-xs font-bold uppercase cursor-pointer">${esc(t.watchBtn)}</button>
                      </div>
                    </div>
                  </div>
                  <div class="p-3.5 grid grid-cols-2 gap-3 text-xs">
                    ${w.previewTeams
                      .slice(0, 2)
                      .map(
                        (tm) => `
                      <div class="space-y-1">
                        <div class="font-semibold text-[#84c0f8] uppercase tracking-wider">${esc(localizePreviewTeamTitle(tm.title, tm.titleZh, tm.titleDe))}</div>
                        ${tm.slots
                          .filter((s): s is PreviewSlot => Boolean(s))
                          .map((p) => {
                            const wb = resolvePlayerBadgeForDisplay(p.name, p.badge, p.os);
                            return `
                          <div class="flex items-center justify-between gap-1.5 text-[#e0efff]">
                            <span class="flex items-center gap-1.5 min-w-0">
                              <span class="w-2 h-2 rounded-[1px] shrink-0" style="background:${p.color}"></span>
                              ${wb ? renderRankBadgeSvg(wb, 16, { lang: state.lang }) : ''}
                              <span class="truncate">${esc(p.name)}</span>
                            </span>
                            ${p.os ? `<span class="font-mono text-[#82b2e4] shrink-0">${p.os.toFixed(1)}</span>` : ''}
                          </div>
                        `;
                          })
                          .join('')}
                      </div>
                    `
                      )
                      .join('')}
                  </div>
                </div>
              `;
              })
              .join('')}
          </div>`
    }
  `
  );

  wirePreviewFallbackImages(stage);

  const doRefresh = () => {
    if (ctx.isCreditsUiEnabled() && liveRooms.length === 0) {
      watchLiveCreditsSpotlight = pickWatchLiveCreditsSpotlight();
      renderWatchLive(stage, ctx);
    }
    if (state.online.connected) {
      if (!state.online.catalog) {
        state.online.catalogLastFailedMs = 0;
        void ctx.ensureOnlineMapCatalog(false, true);
      }
      void refreshLobbySnapshot()
        .then((snap) => ctx.applyLobbySnapshot(snap))
        .catch((e) => showToast(String(e), 'warning'));
    } else {
      state.online.catalogLastFailedMs = 0;
      void ctx.refreshOnlinePublicData();
    }
  };

  setStageDelegation(stage, {
    onClick: (_e, target) => {
      const watchBtn = target.closest<HTMLButtonElement>('[data-watch-id]');
      if (watchBtn?.dataset.watchId) {
        ctx.openWatchLaunchModal(watchBtn.dataset.watchId);
        return;
      }
      const shareBtn = target.closest<HTMLButtonElement>('[data-share-watch-id]');
      if (shareBtn?.dataset.shareWatchId) {
        const txt = buildDiscordWatchInviteText({
          matchId: shareBtn.dataset.shareWatchId,
          matchName: shareBtn.dataset.shareWatchName || 'VERA20k Match',
          mapName: shareBtn.dataset.shareWatchMap || 'Custom Map',
          format: shareBtn.dataset.shareWatchFmt || undefined,
          lang: state.lang,
        });
        void copyTextToClipboard(txt).then((ok) => {
          showToast(
            ok
              ? L(
                  'Copied Discord watch invite link ✓',
                  '已复制 Discord 观战邀请链接 ✓',
                  'Discord-Zuschauerlink kopiert ✓',
                  'คัดลอกลิงก์ชวนชมสดสำหรับ Discord แล้ว ✓',
                  'Đã sao chép liên kết mời xem trực tiếp Discord ✓'
                )
              : L('Failed to copy invite', '复制失败', 'Einladung konnte nicht kopiert werden', 'คัดลอกคำเชิญไม่สำเร็จ', 'Không thể sao chép lời mời'),
            ok ? 'success' : 'warning'
          );
        });
        return;
      }
      if (target.closest('#watch-signin-btn') || target.closest('#watch-empty-signin')) {
        ctx.openOnlineAuthModal();
        return;
      }
      if (target.closest('#watch-empty-guest')) {
        void ctx.performSignIn({ mode: 'guest', nickname: state.user.name });
        return;
      }
      if (target.closest('#watch-refresh-btn') || target.closest('#watch-empty-refresh')) {
        doRefresh();
        return;
      }
      if (target.closest('#watch-header-credits-btn') || target.closest('#watch-open-credits-btn')) {
        ctx.openCreditsRoll();
        return;
      }
      if (target.closest('#watch-open-replays-btn')) {
        ctx.setTopSection('replays', 'replays');
      }
    },
  });
}
