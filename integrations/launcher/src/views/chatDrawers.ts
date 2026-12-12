import { renderRankBadgeSvg } from '../features/rankBadges';
import type { ChatMessage } from '../state/catalog';
import { L, esc, isLiveOnline, socialPanelGroup, state, tr } from '../state/store';
import { launcherViewportScale, rankChevronSvg, resolveEventElement, wireOncePerElement } from '../ui/dom';
import { lookupLadderEntry, resolvePlayerBadgeForDisplay } from '../ui/rosterAndLobbyFormat';
import type { OnlineAuthTab, SignInInput } from './modals/authAndPlayerModals';

export interface ChatDrawersContext {
  setTopSection: (section: string, preferredSub?: string) => void;
  openOnlineAuthModal: (tab?: OnlineAuthTab, prefill?: string) => void;
  performSignIn: (req: SignInInput) => Promise<string | null>;
  openPlayerCard: (name: string) => void;
  maybeStartLobbyVisit: () => void;
  maybeEndLobbyVisit: () => void;
}

interface RenderedChatBoxSnapshot {
  sig: string;
  messages: ChatMessage[];
}

const wiredChatBoxes = new WeakSet<Element>();
const wiredSocialBoxes = new WeakSet<Element>();
const chatBoxSnapshots = new WeakMap<HTMLElement, RenderedChatBoxSnapshot>();
const chatMsgToDomId = new WeakMap<ChatMessage, string>();
let nextChatDomSeq = 1;
let activeChatCtx: ChatDrawersContext | null = null;

function getChatMsgDomId(msg: ChatMessage): string {
  let id = chatMsgToDomId.get(msg);
  if (!id) {
    id = `cmsg-${nextChatDomSeq++}`;
    chatMsgToDomId.set(msg, id);
  }
  return id;
}

function renderSingleChatLineHtml(item: ChatMessage): string {
  const domId = getChatMsgDomId(item);
  return `
    <div data-chat-msg-id="${domId}" data-chat-msg-time="${esc(item.time)}">
      <div class="text-[13px] leading-snug text-[#ebf4ff] break-words">${esc(item.text)}</div>
      <div data-chat-msg-trans="${domId}">${
        item.translated && state.translateLang !== 'Off'
          ? `<div class="mt-0.5 pl-2 text-[12px] text-[#96bee6] border-l-2 border-[#54b0ff]/55 break-words">${esc(item.translated)}</div>`
          : ''
      }</div>
    </div>
  `;
}

function renderSystemChatBlockHtml(m: ChatMessage): string {
  const domId = getChatMsgDomId(m);
  return `
    <div data-chat-block="system" data-chat-notice="${m.notice || 'info'}" data-chat-msg-id="${domId}">
      ${m.details
        ? `<details><summary>${esc(m.text)}</summary><p>${esc(m.details)}</p></details>`
        : `<span>${esc(m.text)}</span>`}
      <time>${esc(m.time)}</time>
    </div>`;
}

function renderPlayerChatGroupHtml(group: readonly ChatMessage[], myNickLower: string): string {
  const m = group[0];
  const senderLower = m.from.toLowerCase();
  const isMe = senderLower === myNickLower;
  const senderBadge = resolvePlayerBadgeForDisplay(m.from);
  const senderBadgeKey = senderBadge ? `${senderBadge}|${state.lang}` : '';
  const linesHtml = group
    .map((item, idx) => `${idx > 0 ? '<div class="h-1"></div>' : ''}${renderSingleChatLineHtml(item)}`)
    .join('');

  return `
    <div data-chat-block="group" data-chat-group-sender="${esc(senderLower)}" class="px-2 py-1 -mx-2 rounded-[4px] hover:bg-[#52a0f2]/8 transition-colors">
      <div class="flex items-center gap-1.5 mb-0.5">
        <span data-chat-group-badge="${esc(m.from)}" data-badge-key="${esc(senderBadgeKey)}" class="inline-flex items-center">${senderBadge ? renderRankBadgeSvg(senderBadge, 16, { lang: state.lang }) : ''}</span>
        <button data-chat-player="${esc(m.from)}" class="font-semibold text-[12.5px] ${isMe ? 'text-[#5ef0a2]' : 'text-[#7cc8ff]'} hover:underline cursor-pointer shrink-0">${esc(m.from)}</button>
        <span data-chat-group-time class="font-mono text-[10px] text-[#5679a0] shrink-0">${esc(m.time)}</span>
      </div>
      <div data-chat-group-lines>${linesHtml}</div>
    </div>`;
}

function ensureChatMessagesDelegation(box: HTMLElement): void {
  wireOncePerElement(box, wiredChatBoxes, (el) => {
    el.addEventListener('click', (e) => {
      const target = resolveEventElement(e.target);
      if (!target || !activeChatCtx) return;
      if (target.closest('#chat-signin-btn')) {
        activeChatCtx.openOnlineAuthModal();
        return;
      }
      if (target.closest('#chat-guest-btn')) {
        void activeChatCtx.performSignIn({ mode: 'guest', nickname: state.user.name });
        return;
      }
      const playerBtn = target.closest<HTMLButtonElement>('[data-chat-player]');
      if (playerBtn?.dataset.chatPlayer) {
        const who = playerBtn.dataset.chatPlayer;
        const myNick = (state.online.nickname || state.user.name || '').toLowerCase();
        if (myNick && who.toLowerCase() === myNick) {
          activeChatCtx.setTopSection('multiplayer', 'profile');
        } else {
          activeChatCtx.openPlayerCard(who);
        }
      }
    });
  });
}

function ensureSocialListDelegation(box: HTMLElement): void {
  wireOncePerElement(box, wiredSocialBoxes, (el) => {
    el.addEventListener('click', (e) => {
      const target = resolveEventElement(e.target);
      if (!target || !activeChatCtx) return;
      if (target.closest('#social-signin-btn')) {
        activeChatCtx.openOnlineAuthModal();
        return;
      }
      if (target.closest('#social-guest-btn')) {
        void activeChatCtx.performSignIn({ mode: 'guest', nickname: state.user.name });
        return;
      }
      const row = target.closest<HTMLElement>('[data-social-player]');
      if (row?.dataset.socialPlayer) {
        activeChatCtx.openPlayerCard(row.dataset.socialPlayer);
      }
    });
  });
}

// One grip per view, with a shared size for each edge of the workspace.
// The grid clamps both dimensions to the room left for the game panels.
export function wireSocialDock(): void {
  const layout = document.getElementById('play-layout');
  if (!layout) return;
  for (const handle of layout.querySelectorAll<HTMLElement>('.chat-resize-handle')) {
    const panel = handle.parentElement!;
    const onRight = () => handle.offsetHeight > handle.offsetWidth;
    const size = () => onRight() ? panel.offsetWidth : panel.offsetHeight;
    const property = () => onRight() ? '--dock-width' : '--dock-height';

    handle.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || !event.isPrimary) return;
      event.preventDefault();
      handle.setPointerCapture(event.pointerId);
      const horizontal = onRight();
      const start = size();
      const scale = launcherViewportScale(window.innerWidth, window.innerHeight);
      const move = (next: PointerEvent) => {
        if (next.pointerId !== event.pointerId || horizontal !== onRight()) return;
        const delta = horizontal ? event.clientX - next.clientX : event.clientY - next.clientY;
        layout.style.setProperty(property(), `${Math.round(start + delta / scale)}px`);
      };
      handle.addEventListener('pointermove', move);
      handle.addEventListener('lostpointercapture', () => handle.removeEventListener('pointermove', move), { once: true });
    });
    handle.addEventListener('dblclick', () => layout.style.removeProperty(property()));
    handle.addEventListener('keydown', (event) => {
      const [grow, shrink] = onRight() ? ['ArrowLeft', 'ArrowRight'] : ['ArrowUp', 'ArrowDown'];
      if (event.key !== grow && event.key !== shrink && event.key !== 'Home') return;
      event.preventDefault();
      if (event.key === 'Home') layout.style.removeProperty(property());
      else layout.style.setProperty(property(), `${size() + (event.key === grow ? 24 : -24)}px`);
    });
    if (typeof ResizeObserver !== 'undefined') {
      const resize = new ResizeObserver(() => {
        if (!size()) return;
        const extent = onRight() ? layout.clientWidth : layout.clientHeight;
        handle.setAttribute('aria-orientation', onRight() ? 'vertical' : 'horizontal');
        handle.setAttribute('aria-valuenow', String(Math.round(100 * size() / extent)));
      });
      resize.observe(panel);
      resize.observe(layout);
    }
  }

  // Follow the latest message through a resize unless the player scrolled up.
  const messages = document.getElementById('chat-messages');
  if (messages && typeof ResizeObserver !== 'undefined') {
    let follow = true;
    messages.addEventListener('scroll', () => {
      if (messages.clientHeight) follow = messages.scrollHeight - messages.clientHeight - messages.scrollTop <= 40;
    });
    new ResizeObserver(() => {
      if (follow && messages.clientHeight && messages.querySelector('[data-chat-block]')) {
        messages.scrollTop = messages.scrollHeight;
      }
    }).observe(messages);
  }
}

function channelName(channel: 'lobby' | 'room'): string {
  const t = tr().chat;
  return (channel === 'room' ? t.prefixRoom : t.prefixLobby).replace(/^\[|\]$/g, '');
}

export function renderChatHeaderIndicators(): void {
  const t = tr().chat;
  if (state.chatOpen) state.chatUnread[state.chatChannel] = false;
  for (const kind of ['chat', 'players'] as const) {
    const open = kind === 'chat' ? state.chatOpen : state.playersOpen;
    const drawer = document.getElementById(`${kind}-drawer`);
    const toggle = document.getElementById(`${kind}-toggle-btn`);
    if (!open && drawer?.contains(document.activeElement)) toggle?.focus();
    drawer?.classList.toggle('hidden', !open);
    toggle?.classList.toggle('drawer-toggle-active', open);
    toggle?.setAttribute('aria-expanded', String(open));
  }
  document.getElementById('chat-channel-prefix')?.setAttribute('aria-expanded', String(state.chatOpen));
  const cLobby = document.getElementById('ctab-lobby');
  if (cLobby) {
    const onlineDot =
      state.online.connected || !isLiveOnline()
        ? `<span class="w-1.5 h-1.5 rounded-full bg-[#36e388] shadow-[0_0_6px_rgba(54,227,136,0.75)] shrink-0"></span>`
        : '';
    const unreadDot = state.chatUnread.lobby
      ? `<span data-chat-unread-dot class="absolute top-1.5 -right-2 w-1.5 h-1.5 rounded-full bg-[#62c2ff] shadow-[0_0_6px_rgba(98,194,255,0.9)] pointer-events-none"></span>`
      : '';
    cLobby.innerHTML = `${onlineDot}<span class="full-channel">${esc(t.lobbyTab)}</span><span class="short-channel">${esc(channelName('lobby'))}</span>${unreadDot}`;
  }
  const cRoom = document.getElementById('ctab-room');
  if (cRoom) {
    const unreadDot = state.chatUnread.room
      ? `<span data-chat-unread-dot class="absolute top-1.5 -right-2 w-1.5 h-1.5 rounded-full bg-[#62c2ff] shadow-[0_0_6px_rgba(98,194,255,0.9)] pointer-events-none"></span>`
      : '';
    cRoom.innerHTML = `<span class="full-channel">${esc(t.roomTab)}</span><span class="short-channel">${esc(channelName('room'))}</span>${unreadDot}`;
  }
  const anyUnread = !state.chatOpen && (state.chatUnread.lobby || state.chatUnread.room);
  document.getElementById('chat-unread-dot')?.classList.toggle('hidden', !anyUnread);
}

export function toggleChatDrawer(ctx: ChatDrawersContext, force?: boolean): void {
  const open = force ?? !state.chatOpen;
  if (open || state.chatOpen) state.socialPanels[socialPanelGroup(state)] = open ? 'chat' : null;
  renderChatHeaderIndicators();
  if (state.chatOpen) renderChatDrawer(ctx);
}

export function togglePlayersDrawer(ctx: ChatDrawersContext, force?: boolean): void {
  const open = force ?? !state.playersOpen;
  if (open || state.playersOpen) state.socialPanels[socialPanelGroup(state)] = open ? 'players' : null;
  renderChatHeaderIndicators();
  if (state.playersOpen) {
    renderSocialList((document.getElementById('social-filter') as HTMLInputElement | null)?.value || '', ctx);
  }
}

export function setChatChannel(ch: 'lobby' | 'room', ctx: ChatDrawersContext): void {
  state.chatChannel = ch;
  if (state.chatOpen) state.chatUnread[ch] = false;
  if (ch === 'lobby') {
    ctx.maybeStartLobbyVisit();
  } else if (state.subTab === 'room') {
    ctx.maybeEndLobbyVisit();
  }
  renderChatHeaderIndicators();
  renderChatDrawer(ctx);
}

export function appendLocalChatNotice(text: string, ctx: ChatDrawersContext): void {
  const now = new Date();
  const time = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
  if (isLiveOnline()) {
    const target = state.chatChannel === 'room' ? state.online.room.roomChatLines : state.online.chatLines;
    target.push({ time, from: 'System', text, system: true });
    if (target.length > 200) target.shift();
  } else {
    state.chat[state.chatChannel].push({ time, from: 'System', text, system: true });
  }
  toggleChatDrawer(ctx, true);
  renderChatDrawer(ctx);
}

/**
 * Patches an asynchronous translation onto an already-rendered chat message node in-place,
 * avoiding a full `#chat-messages` innerHTML rebuild or scroll jump.
 */
export function patchChatMessageTranslationDom(msg: ChatMessage, ctx: ChatDrawersContext): void {
  const box = document.getElementById('chat-messages');
  if (!box) return;
  const domId = chatMsgToDomId.get(msg);
  const transHost = domId ? box.querySelector<HTMLElement>(`[data-chat-msg-trans="${domId}"]`) : null;
  if (transHost) {
    const wasNearBottom = box.scrollHeight - box.scrollTop - box.clientHeight <= 40;
    transHost.innerHTML =
      msg.translated && state.translateLang !== 'Off'
        ? `<div class="mt-0.5 pl-2 text-[12px] text-[#96bee6] border-l-2 border-[#54b0ff]/55 break-words">${esc(msg.translated)}</div>`
        : '';
    if (wasNearBottom) {
      box.scrollTop = box.scrollHeight;
    }
    return;
  }
  if (state.chatOpen) {
    renderChatDrawer(ctx);
  }
}

/**
 * Patches sender rank badges on already-rendered `[data-chat-block="group"]` headers
 * when async `ladder` records arrive after a chat message was already appended.
 */
export function patchChatSenderBadgesDom(): boolean {
  const box = document.getElementById('chat-messages');
  if (!box) return false;
  const badgeHosts = box.querySelectorAll<HTMLElement>('[data-chat-group-badge]');
  if (badgeHosts.length === 0) return false;
  badgeHosts.forEach((badgeHost) => {
    const sender = badgeHost.dataset.chatGroupBadge;
    if (!sender) return;
    const badge = resolvePlayerBadgeForDisplay(sender);
    const nextKey = badge ? `${badge}|${state.lang}` : '';
    if (badgeHost.dataset.badgeKey !== nextKey) {
      badgeHost.dataset.badgeKey = nextKey;
      badgeHost.innerHTML = badge ? renderRankBadgeSvg(badge, 16, { lang: state.lang }) : '';
    }
  });
  return true;
}

export function renderChatDrawer(ctx: ChatDrawersContext): void {
  activeChatCtx = ctx;
  const pref = document.getElementById('chat-channel-prefix');
  if (pref) {
    const clean = channelName(state.chatChannel);
    const dotColor =
      state.chatChannel === 'room'
        ? 'bg-[#62c2ff] shadow-[0_0_5px_rgba(98,194,255,0.8)]'
        : state.online.connected || !isLiveOnline()
          ? 'bg-[#36e388] shadow-[0_0_5px_rgba(54,227,136,0.75)]'
          : 'bg-[#6a8eb5]';
    pref.innerHTML = `<span class="w-1.5 h-1.5 rounded-full ${dotColor} shrink-0"></span><span>${esc(clean)}</span>`;
  }
  document.querySelectorAll('.ctab-btn').forEach((b) => {
    const on = b.getAttribute('data-ctab') === state.chatChannel;
    b.classList.toggle('active', on);
    b.setAttribute('aria-pressed', String(on));
  });
  const box = document.getElementById('chat-messages');
  if (!box) return;
  ensureChatMessagesDelegation(box);

  if (isLiveOnline() && state.chatChannel === 'lobby' && !state.online.connected) {
    chatBoxSnapshots.delete(box);
    const ou = tr().onlineUi;
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-3 px-6 py-4 text-xs text-[#9ac2ec]">
        <svg class="w-7 h-7 text-[#529ae6]/55" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"></path></svg>
        <div class="max-w-[280px] leading-relaxed">${esc(ou.chatSignInPrompt)}</div>
        <div class="flex items-center gap-2 pt-0.5">
          <button id="chat-signin-btn" class="btn-amber h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
          <button id="chat-guest-btn" class="btn-cobalt h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.playAsGuestBtn)}</button>
        </div>
      </div>
    `;
    return;
  }

  if (isLiveOnline() && state.chatChannel === 'room' && !state.online.room.inRoom) {
    chatBoxSnapshots.delete(box);
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-1.5 px-6 py-4">
        <svg class="w-5 h-5 text-[#529ae6]/40 mb-0.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"></path></svg>
        <div class="text-xs font-medium text-[#b6d4f2]">${esc(L('Not in a room yet', '当前未加入任何房间', 'Noch in keinem Raum', 'ยังไม่ได้อยู่ในห้อง', 'Chưa ở trong phòng nào'))}</div>
        <div class="text-[11px] text-[#6d91b8] max-w-[250px]">${esc(L('Join or create a room in Multiplayer to chat here.', '前往多人联机加入或创建房间后即可使用房间聊天。', 'Tritt im Mehrspieler-Bereich einem Raum bei oder erstelle einen, um hier zu chatten.', 'เข้าร่วมหรือสร้างห้องในโหมดผู้เล่นหลายคนเพื่อแชทในห้อง', 'Tham gia hoặc tạo phòng trong mục Nhiều người chơi để trò chuyện tại đây.'))}</div>
      </div>
    `;
    return;
  }

  const msgs = isLiveOnline()
    ? state.chatChannel === 'room'
      ? state.online.room.roomChatLines
      : state.online.chatLines
    : state.chat[state.chatChannel] || [];

  if (msgs.length === 0) {
    chatBoxSnapshots.delete(box);
    const channelName = state.chatChannel === 'room' ? tr().chat.roomTab : tr().chat.lobbyTab;
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-1 px-6 py-4">
        <svg class="w-5 h-5 text-[#529ae6]/38 mb-0.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z"></path></svg>
        <div class="text-xs font-medium text-[#a4c6e8]">${esc(L(`No messages in ${channelName} yet`, `${channelName} 暂无消息`, `Noch keine Nachrichten in ${channelName}`, `ยังไม่มีข้อความใน ${channelName}`, `Chưa có tin nhắn nào trong ${channelName}`))}</div>
        <div class="text-[11px] text-[#668ab2]">${esc(L('Type below to start chatting.', '在下方输入框输入内容即可发送。', 'Schreibe unten eine Nachricht, um den Chat zu starten.', 'พิมพ์ข้อความด้านล่างเพื่อเริ่มสนทนา', 'Nhập bên dưới để bắt đầu trò chuyện.'))}</div>
      </div>
    `;
    return;
  }

  const myNick = (state.online.nickname || state.user.name || '').toLowerCase();
  const sig = `${isLiveOnline() ? '1' : '0'}|${state.chatChannel}|${state.lang}|${state.translateLang}|${myNick}`;
  const prevSnap = chatBoxSnapshots.get(box);

  // Fast path 1: Exact same message array snapshot -> patch any late-arriving sender badges, keep scroll position intact!
  if (
    prevSnap &&
    prevSnap.sig === sig &&
    prevSnap.messages.length === msgs.length &&
    prevSnap.messages.every((m, idx) => m === msgs[idx])
  ) {
    patchChatSenderBadgesDom();
    return;
  }

  // Fast path 2: Incremental append (with optional front ring-buffer eviction up to 250 cap)
  if (prevSnap && prevSnap.sig === sig && prevSnap.messages.length > 0 && box.children.length > 0) {
    const wasNearBottom = box.scrollHeight - box.scrollTop - box.clientHeight <= 40;
    // Resolved notices can disappear between player messages. Keep the rest of the
    // conversation mounted so readers don't lose their place or open disclosures.
    let previous = prevSnap.messages;
    if (previous.some((m, i) => m.notice && msgs[i] !== m)) {
      const current = new Set(msgs);
      previous = previous.filter(m => {
        if (!m.notice || current.has(m)) return true;
        const id = chatMsgToDomId.get(m);
        if (id) box.querySelector(`[data-chat-msg-id="${id}"]`)?.remove();
        return false;
      });
    }
    const droppedCount = previous.length ? previous.indexOf(msgs[0]) : 0;
    const overlapLen = droppedCount >= 0 ? previous.length - droppedCount : -1;
    const prefixMatches =
      droppedCount >= 0 &&
      overlapLen <= msgs.length &&
      previous.slice(droppedCount).every((m, idx) => m === msgs[idx]);

    if (prefixMatches && msgs.length >= overlapLen) {
      // Remove evicted front messages if the 250-message cap dropped items
      for (let d = 0; d < droppedCount; d++) {
        const evictedId = chatMsgToDomId.get(previous[d]);
        if (!evictedId) continue;
        const msgNode = box.querySelector<HTMLElement>(`[data-chat-msg-id="${evictedId}"]`);
        if (!msgNode) continue;
        if (msgNode.dataset.chatBlock === 'system') {
          msgNode.remove();
        } else {
          const groupLines = msgNode.parentElement;
          const nextSpacer = msgNode.nextElementSibling;
          msgNode.remove();
          if (nextSpacer && !nextSpacer.hasAttribute('data-chat-msg-id')) {
            nextSpacer.remove();
          }
          if (groupLines) {
            const surviving = groupLines.querySelectorAll<HTMLElement>('[data-chat-msg-id]');
            const groupEl = groupLines.closest<HTMLElement>('[data-chat-block="group"]');
            if (surviving.length === 0) {
              groupEl?.remove();
            } else {
              const timeEl = groupEl?.querySelector<HTMLElement>('[data-chat-group-time]');
              if (timeEl && surviving[0].dataset.chatMsgTime) {
                timeEl.textContent = surviving[0].dataset.chatMsgTime;
              }
            }
          }
        }
      }

      // Append newly arrived messages incrementally
      const appended = msgs.slice(overlapLen);
      let selfSent = false;
      for (const m of appended) {
        if (m.system) {
          box.insertAdjacentHTML('beforeend', renderSystemChatBlockHtml(m));
          continue;
        }
        const senderLower = m.from.toLowerCase();
        if (myNick && senderLower === myNick) selfSent = true;
        const lastBlock = box.lastElementChild as HTMLElement | null;
        if (
          lastBlock &&
          lastBlock.dataset.chatBlock === 'group' &&
          lastBlock.dataset.chatGroupSender === senderLower
        ) {
          const linesContainer = lastBlock.querySelector<HTMLElement>('[data-chat-group-lines]');
          if (linesContainer) {
            linesContainer.insertAdjacentHTML(
              'beforeend',
              `<div class="h-1"></div>${renderSingleChatLineHtml(m)}`
            );
            continue;
          }
        }
        box.insertAdjacentHTML('beforeend', renderPlayerChatGroupHtml([m], myNick));
      }

      chatBoxSnapshots.set(box, { sig, messages: [...msgs] });
      if (wasNearBottom || selfSent) {
        box.scrollTop = box.scrollHeight;
      }
      return;
    }
  }

  // Full initial/channel-switch render
  const blocks: string[] = [];
  let i = 0;
  while (i < msgs.length) {
    const m = msgs[i];
    if (m.system) {
      blocks.push(renderSystemChatBlockHtml(m));
      i += 1;
      continue;
    }

    const group: ChatMessage[] = [m];
    const senderLower = m.from.toLowerCase();
    let j = i + 1;
    while (j < msgs.length && !msgs[j].system && msgs[j].from.toLowerCase() === senderLower) {
      group.push(msgs[j]);
      j += 1;
    }
    blocks.push(renderPlayerChatGroupHtml(group, myNick));
    i = j;
  }

  box.innerHTML = blocks.join('');
  chatBoxSnapshots.set(box, { sig, messages: [...msgs] });
  box.scrollTop = box.scrollHeight;
}

/**
 * Targeted in-place rating/badge refresh on `#social-list` rows when `ladder` records arrive,
 * without replacing `#social-list` innerHTML or disturbing hover/scroll state.
 */
export function patchSocialListRatingsDom(): boolean {
  if (!isLiveOnline() || !state.online.connected) return false;
  const box = document.getElementById('social-list');
  if (!box) return false;
  const rows = box.querySelectorAll<HTMLElement>('[data-social-player]');
  if (rows.length === 0) return false;

  rows.forEach((row) => {
    const name = row.dataset.socialPlayer;
    if (!name) return;
    const lad = lookupLadderEntry(name);
    const badgeHost = row.querySelector<HTMLElement>('[data-social-badge]');
    if (badgeHost) {
      badgeHost.innerHTML = lad?.badge ? rankChevronSvg(lad.badge, 18) : '';
    }
    const osEl = row.querySelector<HTMLElement>('[data-social-os]');
    if (osEl) {
      const hasRanked = Boolean(lad && lad.rank > 0);
      osEl.textContent = hasRanked && lad ? `OS ${lad.os.toFixed(1)}` : tr().online;
      osEl.classList.toggle('text-[#7ec2ff]', hasRanked);
      osEl.classList.toggle('text-[#6c92ba]', !hasRanked);
    }
  });
  return true;
}

export function renderSocialList(q: string, ctx: ChatDrawersContext): void {
  activeChatCtx = ctx;
  const box = document.getElementById('social-list');
  if (!box) return;
  const prevScrollTop = box.scrollTop;
  ensureSocialListDelegation(box);

  const needle = q.trim().toLowerCase();
  const usersIcon = `<svg class="w-5 h-5 text-[#529ae6]/38 mb-0.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"></path><circle cx="9" cy="7" r="4"></circle><path d="M23 21v-2a4 4 0 0 0-3-3.87"></path><path d="M16 3.13a4 4 0 0 1 0 7.75"></path></svg>`;

  if (isLiveOnline()) {
    const ou = tr().onlineUi;
    if (!state.online.connected) {
      box.innerHTML = `
        <div class="h-full flex flex-col items-center justify-center text-center gap-3 px-6 py-4 text-xs text-[#9ac2ec]">
          ${usersIcon}
          <div class="max-w-[240px] leading-relaxed">${esc(ou.chatSignInPrompt)}</div>
          <div class="flex items-center gap-2 pt-0.5">
            <button id="social-signin-btn" class="btn-amber h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.signInBtn)}</button>
            <button id="social-guest-btn" class="btn-cobalt h-8 px-4 rounded-[3px] font-bold uppercase cursor-pointer">${esc(ou.playAsGuestBtn)}</button>
          </div>
        </div>
      `;
      return;
    }

    const sorted = [...state.online.members]
      .filter((m) => !needle || m.name.toLowerCase().includes(needle))
      .sort((a, b) => {
        const ab = state.online.buddies.has(a.name) ? 0 : 1;
        const bb = state.online.buddies.has(b.name) ? 0 : 1;
        if (ab !== bb) return ab - bb;
        return a.name.localeCompare(b.name);
      });

    if (sorted.length === 0) {
      box.innerHTML = `
        <div class="h-full flex flex-col items-center justify-center text-center gap-1 px-6 py-4">
          ${usersIcon}
          <div class="text-xs font-medium text-[#a4c6e8]">${esc(
            needle
              ? L('No matching commanders', '未找到匹配的指挥官', 'Keine passenden Kommandanten', 'ไม่พบผู้บัญชาการที่ตรงกัน', 'Không tìm thấy chỉ huy phù hợp')
              : L('No commanders online right now', '当前频道暂无其他指挥官', 'Derzeit keine Kommandanten online', 'ยังไม่มีผู้บัญชาการออนไลน์ในขณะนี้', 'Hiện chưa có chỉ huy nào trực tuyến')
          )}</div>
          <div class="text-[11px] text-[#668ab2]">${esc(
            needle
              ? L('Try a different search filter.', '尝试输入其他名称关键词。', 'Versuche einen anderen Suchfilter.', 'ลองเปลี่ยนคำค้นหาอื่น', 'Hãy thử từ khóa tìm kiếm khác.')
              : L('Players in VERA20K Online will appear here.', '在线玩家加入频道后将显示在这里。', 'Spieler in VERA20K Online erscheinen hier.', 'ผู้เล่นที่ออนไลน์ใน VERA20K Online จะแสดงที่นี่', 'Người chơi trong VERA20K Online sẽ hiển thị tại đây.')
          )}</div>
        </div>
      `;
      return;
    }

    box.innerHTML = sorted
      .map((m) => {
        const lad = lookupLadderEntry(m.name);
        const isBuddy = state.online.buddies.has(m.name);
        const badge = lad?.badge || null;
        return `
        <div data-social-player="${esc(m.name)}" class="px-2.5 py-1.5 rounded-[4px] hover:bg-[#52a0f2]/10 transition-colors flex items-center justify-between gap-2 text-xs cursor-pointer">
          <div class="flex items-center gap-2 min-w-0">
            <span class="w-1.5 h-1.5 rounded-full shrink-0 bg-[#36e388] shadow-[0_0_5px_rgba(54,227,136,0.7)]"></span>
            <span data-social-badge class="contents">${badge ? rankChevronSvg(badge, 18) : ''}</span>
            <span class="font-medium text-[#eef6ff] truncate">${esc(m.name)}</span>
            ${m.clan_tag ? `<span class="text-[10.5px] font-mono text-[#7cb8ff]">[${esc(m.clan_tag)}]</span>` : ''}
            ${isBuddy ? `<span class="text-[#fbbf24] text-[11px]">★</span>` : ''}
          </div>
          <span data-social-os class="font-mono text-[11px] shrink-0 ${lad && lad.rank > 0 ? 'text-[#7ec2ff]' : 'text-[#6c92ba]'}">${esc(lad && lad.rank > 0 ? `OS ${lad.os.toFixed(1)}` : tr().online)}</span>
        </div>
      `;
      })
      .join('');
    box.scrollTop = prevScrollTop;
    return;
  }

  const filteredDemo = state.onlinePlayers.filter((p) => !needle || p.name.toLowerCase().includes(needle));
  if (filteredDemo.length === 0) {
    box.innerHTML = `
      <div class="h-full flex flex-col items-center justify-center text-center gap-1 px-6 py-4">
        ${usersIcon}
        <div class="text-xs font-medium text-[#a4c6e8]">${esc(L('No matching commanders', '未找到匹配的指挥官', 'Keine passenden Kommandanten', 'ไม่พบผู้บัญชาการที่ตรงกัน', 'Không tìm thấy chỉ huy phù hợp'))}</div>
      </div>
    `;
    return;
  }

  box.innerHTML = filteredDemo
    .map(
      (p) => `
      <div data-social-player="${esc(p.name)}" class="px-2.5 py-1.5 rounded-[4px] hover:bg-[#52a0f2]/10 transition-colors flex items-center justify-between gap-2 text-xs cursor-pointer">
        <div class="flex items-center gap-2 min-w-0">
          <span class="w-1.5 h-1.5 rounded-full shrink-0" style="background:${p.status === 'In Match' ? '#fbbf24' : '#36e388'}; box-shadow:0 0 5px ${p.status === 'In Match' ? 'rgba(251,191,36,0.65)' : 'rgba(54,227,136,0.7)'};"></span>
          ${rankChevronSvg(p.badge, 18)}
          <span class="font-medium text-[#eef6ff] truncate">${esc(p.name)}</span>
          ${p.buddy ? `<span class="text-[#fbbf24] text-[11px]">★</span>` : ''}
        </div>
        <span class="font-mono text-[11px] text-[#7ec2ff] shrink-0">OS ${p.os.toFixed(1)}</span>
      </div>
    `
    )
    .join('');
  box.scrollTop = prevScrollTop;
}
