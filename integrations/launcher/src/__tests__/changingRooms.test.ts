import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { flushAsync, mocks, mountFreshDom, resetLauncherState, type LauncherTestApp } from './helpers/launcherHarness';

vi.mock('../backend/tauriBridge', async () => (await import('./helpers/launcherHarness')).mocks);
vi.mock('../earth/spinningEarth', async () => {
  const { mockEarthCtrl } = await import('./helpers/launcherHarness');
  return { initSpinningEarth: vi.fn(() => mockEarthCtrl) };
});

let app: LauncherTestApp;
let sequence = 80_000;

beforeAll(async () => {
  (window as unknown as { __VERA_DISABLE_AUTOBOOT__?: boolean }).__VERA_DISABLE_AUTOBOOT__ = true;
  mountFreshDom();
  app = (await import('../main')).__test;
});

describe('Changing rooms', () => {
  const room = (id: string, name: string, flags = 0) => ({ id, name, kind: 41, users: 1, max_users: 4, flags });
  const next = room('next', 'Next room');
  const locked = room('locked', 'Locked room', 256);
  const queue = { name: 'Lob_40_0', kind: 40 };
  const event = (kind: string, payload: Record<string, unknown> = {}) => ({ sequence: ++sequence, kind, payload });
  const reply = (...events: ReturnType<typeof event>[]) => ({ cursor: sequence, events }) as any;
  const joined = (channel: object) => reply(event('joined', { channel, members: [{ name: 'Tanya', flags: 1 }, { name: 'Boris', flags: 0 }] }));
  const toasts = () => document.getElementById('toast-root')?.textContent ?? '';
  const click = (selector: string) => document.querySelector<HTMLButtonElement>(selector)!.click();
  const listRooms = (...channels: ReturnType<typeof room>[]) =>
    app.applyLobbySnapshot({ channels, matches: [], running: [], stats: null } as any);
  const pick = (id: string) => {
    app.state.subTab = 'lobbies';
    app.state.selectedRoomId = id;
    app.renderAll();
  };
  const invite = (roomName: string, password: string | null = null) =>
    app.handleDeepLinkAction({ kind: 'join', roomName, password, raw: '' });
  const enterPassword = async () => {
    document.querySelector<HTMLInputElement>('#jp-pass')!.value = 'secret';
    document.querySelector('#jp-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
    await flushAsync();
  };
  const createRoom = (name: string) => {
    app.openCreateRoomModal();
    document.querySelector<HTMLInputElement>('#cr-name')!.value = name;
    document.querySelector('#cr-form')!.dispatchEvent(new Event('submit', { cancelable: true }));
  };
  type Held = { answer: (reply: any) => void; refuse: (error: string) => void };
  let unanswered: Held[] = [];
  /** Holds back the answer to the next request of its kind. */
  const slow = (request: { mockReturnValueOnce: (answer: any) => unknown }) => {
    const held = {} as Held;
    request.mockReturnValueOnce(new Promise((answer, refuse) => { Object.assign(held, { answer, refuse }); }));
    unanswered.push(held);
    return held;
  };
  /** Presses Find match, which first checks the game. The answer lets the search go on. */
  const searchSlowly = () => {
    Object.assign(app.state.engine, { veraBin: '/bin/vera20k', liveProbeJson: null });
    const { answer } = slow(mocks.runVeraProbe);
    app.toggleQuickMatch();
    return async () => { answer({ version: '0.5.4:abc', rules_digest: 'a'.repeat(64) }); await flushAsync(); };
  };
  const search = () => { slow(mocks.startQuickMatchQueue); app.toggleQuickMatch(); };
  /** The ways to pick the room that is selected in the list. */
  const picks = {
    'from an invite': () => void invite('Next room'),
    'with Join': () => click('#cta-primary-lobby'),
    'with Spectate': () => click('#cta-spectate-lobby'),
  };
  const ways = Object.keys(picks) as (keyof typeof picks)[];
  const pressJoinOfVeraBot = () => {
    app.state.online.room.inRoom = false;
    listRooms();
    pick('__verabot-open-lobby__');
    click('#cta-primary-lobby');
  };
  /** What the launcher itself asked the lobby for, beside the player's own joins and standings. */
  const asked = () => (mocks.sendLobbyCommand.mock.calls as unknown as [string, any][]).filter(([operation]) => operation !== 'ladder');
  const backToLobby = ['join', { channel: 'Lob_41_2', key: '' }];

  beforeEach(() => {
    resetLauncherState(app);
    mocks.isTauriRuntime.mockReturnValue(true);
    Object.assign(app.state.online, { connected: true, nickname: 'Boris', liveChannels: [] });
    Object.assign(app.state.online.room, { inRoom: true, isHost: true, channelId: 'old', channelName: 'Old room' });
    app.state.queuedRunningIds.clear();
    document.getElementById('toast-root')?.replaceChildren();
  });

  afterEach(async () => {
    for (const { refuse } of unanswered) refuse('timed out');
    unanswered = [];
    await flushAsync();
  });

  it.each([
    ['another room', 'joined', next],
    ['a room of their own', 'created', next],
    ['the Quick Match search', 'joined', queue],
    ['the public lobby', 'joined', { name: 'Lob_41_2', kind: 1 }],
    ['nowhere, as the room has closed', 'channel_left', null],
    ['nowhere, as the host has kicked them', 'kicked', null],
  ])('returns a player to the public lobby only if they left for %s', async (_where, kind, channel) => {
    const left = event('channel_left');
    const then = event(kind, { channel, members: [] });
    app.applyLobbyEvents(reply(...(kind === 'kicked' ? [then, left] : channel ? [left, then] : [left])));
    await flushAsync();
    expect(asked()).toEqual(channel ? [] : [backToLobby]);
    expect(toasts().includes('Room closed')).toBe(kind === 'channel_left');
    expect(app.state.online.room.channelName).toBe(channel?.kind === 41 ? 'Next room' : '');
    expect(app.state.online.qm.inQueue).toBe(channel?.kind === 40);
  });

  it('joins a room once, however often Join is pressed', async () => {
    listRooms(next, room('other', 'Other room'));
    pick('next');
    const { answer } = slow(mocks.joinLobbyRoom);
    click('#cta-primary-lobby');
    click('#cta-primary-lobby');
    await invite('Next room');
    expect(mocks.joinLobbyRoom.mock.calls).toEqual([['Next room', '']]);
    answer(joined(next));
    await flushAsync();
    expect(app.state.online.room.channelId).toBe('next');
    expect(toasts()).toBe('Joined room from invite: Next room');
    document.getElementById('toast-root')!.replaceChildren();

    // A room it could not join can be asked for again, and so can another while a join is under way.
    mocks.joinLobbyRoom.mockRejectedValueOnce('This room is full. (room_full)');
    pick('other');
    click('#cta-primary-lobby');
    await flushAsync();
    expect(toasts()).toBe('This room is full. (room_full)');
    slow(mocks.joinLobbyRoom);
    click('#cta-primary-lobby');
    app.state.online.room.inRoom = false;
    pick('next');
    click('#cta-primary-lobby');
    expect(mocks.joinLobbyRoom.mock.calls.slice(1)).toEqual([['Other room', ''], ['Other room', ''], ['Next room', '']]);
  });

  it.each(['Join', 'Create Room'])('goes on to the room of %s when the last one closes on the way', async (button) => {
    const [request, press] = button === 'Join'
      ? [mocks.joinLobbyRoom, () => { pick('next'); click('#cta-primary-lobby'); }]
      : [mocks.createLobbyRoom, () => createRoom('Next room')];
    const oldRoomCloses = async () => {
      app.applyLobbyEvents(reply(event('kicked'), event('channel_left')));
      await flushAsync();
      expect(asked()).toEqual([]);
    };
    listRooms(next);
    const { refuse } = slow(request);
    press();
    await oldRoomCloses();
    refuse('This room is full. (room_full)');
    await flushAsync();
    expect(asked()).toEqual([backToLobby]);
    mocks.sendLobbyCommand.mockClear();

    Object.assign(app.state.online.room, { inRoom: true, channelId: 'old', channelName: 'Old room' });
    const { answer } = slow(request);
    press();
    await oldRoomCloses();
    answer(joined(next));
    await flushAsync();
    expect(app.state.online.room.channelId).toBe('next');
    expect(asked()).not.toContainEqual(backToLobby);
    expect(toasts()).not.toContain('Room closed');
  });

  it.each(['answered', 'refused'])('goes on to the last room asked for when an earlier one is %s on the way', async (outcome) => {
    const earlier = slow(mocks.joinLobbyRoom);
    void invite('Other room');
    const last = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    if (outcome === 'answered') earlier.answer(joined(room('other', 'Other room')));
    else earlier.refuse('This room is full. (room_full)');
    await flushAsync();
    app.applyLobbyEvents(reply(event('channel_left')));
    await flushAsync();
    expect(asked()).toEqual([]);
    last.answer(joined(next));
    await flushAsync();
    expect(app.state.online.room.channelId).toBe('next');
  });

  it('waits for a room that a full answer leaves to the next one, and goes back from one that has closed already', async () => {
    const full = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    full.answer(reply(event('channel_left')));
    await flushAsync();
    app.applyLobbyEvents(joined(next));
    expect(app.state.online.room.channelId).toBe('next');
    expect(asked()).toEqual([]);

    const late = slow(mocks.joinLobbyRoom);
    void invite('Other room');
    const answer = joined(room('other', 'Other room'));
    app.applyLobbyEvents(answer);
    app.applyLobbyEvents(reply(event('kicked'), event('channel_left')));
    late.answer(answer);
    await flushAsync();
    expect(asked()).toEqual([backToLobby]);
  });

  it('brings a player back from the room they have joined as soon as it closes, whatever its answer', async () => {
    const { answer } = slow(mocks.joinLobbyRoom);
    void invite('NEXT ROOM');
    const news = joined(next);
    app.applyLobbyEvents(news);
    app.applyLobbyEvents(reply(event('channel_left')));
    expect(asked()).toEqual([backToLobby]);
    expect(toasts()).toContain('Room closed');
    answer(news);
    await flushAsync();
    expect(asked()).toEqual([backToLobby]);
  });

  it('brings a player back from a room that closes, though an older pick is still unanswered', async () => {
    const older = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    slow(mocks.joinLobbyRoom);
    void invite('Other room');
    app.applyLobbyEvents(joined(room('other', 'Other room')));
    app.applyLobbyEvents(reply(event('channel_left')));
    expect(asked()).toEqual([backToLobby]);
    older.refuse('This room is full. (room_full)');
    await flushAsync();
    expect(asked()).toEqual([backToLobby]);
  });

  it.each([true, false])('says once that the last room has closed, and only if the next one is full: %s', async (full) => {
    const { answer, refuse } = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    app.applyLobbyEvents(reply(event('channel_left')));
    await flushAsync();
    expect(toasts()).toBe('');
    if (full) refuse('This room is full. (room_full)');
    else answer(joined(next));
    await flushAsync();
    expect(asked()).toEqual(full ? [backToLobby] : []);

    app.state.online.room.inRoom = false;
    mocks.joinLobbyRoom.mockRejectedValueOnce('This room is full. (room_full)');
    await invite('Other room');
    expect(toasts().split('Room closed')).toHaveLength(full ? 2 : 1);
  });

  it("goes back once both another room and VeraBOT's have kept out a player whose room has closed", async () => {
    const first = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    app.applyLobbyEvents(reply(event('channel_left')));
    const second = slow(mocks.createLobbyRoom);
    pressJoinOfVeraBot();
    first.refuse('This room is full. (room_full)');
    await flushAsync();
    expect(asked()).toEqual([]);
    second.refuse('Try again later. (rate_limited)');
    await flushAsync();
    expect(asked()).toEqual([backToLobby]);
  });

  it('forgets with the sign-in which room the player was on the way to, and which one had closed', async () => {
    slow(mocks.joinLobbyRoom);
    void invite('Next room');
    app.applyLobbyEvents(reply(event('channel_left')));
    const status = { lobbyUrl: '', streamMode: 'ws', playerId: 'p', nickname: 'Boris', account: false, features: [], motd: null, error: null };
    app.applyLobbyStatus({ ...status, connected: false } as any);
    app.applyLobbyStatus({ ...status, connected: true } as any);
    mocks.sendLobbyCommand.mockClear();
    mocks.joinLobbyRoom.mockRejectedValueOnce('This room is full. (room_full)');
    await invite('Other room');
    expect(asked()).toEqual([backToLobby]);
    expect(toasts()).not.toContain('Room closed');
  });

  it('waits for a room asked for again after another, though the other one closes, but not once it has opened', async () => {
    for (const name of ['Next room', 'Other room', 'Next room']) {
      slow(mocks.joinLobbyRoom);
      void invite(name);
    }
    app.applyLobbyEvents(joined(next));
    app.applyLobbyEvents(reply(event('channel_left')));
    app.applyLobbyEvents(joined(room('other', 'Other room')));
    app.applyLobbyEvents(reply(event('channel_left')));
    expect(asked()).toEqual([]);
    expect(toasts()).toBe('');
    app.applyLobbyEvents(joined(next));
    app.applyLobbyEvents(reply(event('channel_left')));
    expect(asked()).toEqual([backToLobby]);
  });

  const cancelSearch = () => { slow(mocks.cancelQuickMatchQueue); app.toggleQuickMatch(); };
  const leave = () => { slow(mocks.leaveLobbyRoom); app.leaveActiveRoom(); };
  it.each([
    ['goes on to another', () => {}, () => { slow(mocks.joinLobbyRoom); void invite('Other room'); }],
    ['begins a search', () => {}, search],
    ['cancels the last search', search, cancelSearch],
    ['leaves their last room', () => {}, leave],
  ])('chooses nothing in a room to spectate for a player who then %s', async (_, before, then) => {
    before();
    listRooms(next);
    pick('next');
    const { answer } = slow(mocks.joinLobbyRoom);
    click('#cta-spectate-lobby');
    then();
    answer(joined(next));
    await flushAsync();
    expect(asked()).toEqual([]);
  });

  it.each([
    ['cancels a search', () => { search(); cancelSearch(); }],
    ['leaves', leave],
    ['hears that it has closed', () => {}],
  ])('does not say that a player has joined from an invite who %s before the answer', async (_, then) => {
    const { answer } = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    then();
    app.applyLobbyEvents(reply(event('channel_left'), event('joined', { channel: next, members: [{ name: 'Tanya', flags: 1 }] }), event('channel_left')));
    answer(reply());
    await flushAsync();
    expect(toasts()).not.toContain('Joined room from invite');
    expect(app.state.subTab).not.toBe('room');
  });

  it('says that a player has joined from an invite only when the page shows that room', async () => {
    const [first, , last] = ['Next room', 'Other room', 'Next room'].map((name) => {
      const held = slow(mocks.joinLobbyRoom);
      void invite(name);
      return held;
    });
    const enters = (channel: object) => [event('channel_left'), event('joined', { channel, members: [] })];
    first.answer(reply(...enters(next), ...enters(room('other', 'Other room'))));
    await flushAsync();
    expect(app.state.online.room.channelId).toBe('other');
    expect(toasts()).toBe('');
    last.answer(reply(...enters(next)));
    await flushAsync();
    expect(toasts()).toBe('Joined room from invite: Next room');
  });

  it.each([
    ['spectates in', '#cta-primary-lobby', '#cta-spectate-lobby', [['choices', expect.objectContaining({ observer: true })]]],
    ['takes a seat in', '#cta-spectate-lobby', '#cta-primary-lobby', []],
  ])('%s a room that the player is already joining, if they ask for that last', async (_, first, last, choices) => {
    listRooms(next);
    pick('next');
    const { answer } = slow(mocks.joinLobbyRoom);
    click(first);
    click(last);
    answer(joined(next));
    await flushAsync();
    expect(mocks.joinLobbyRoom).toHaveBeenCalledTimes(1);
    expect(asked()).toEqual(choices);
  });

  it('joins an open room as a spectator', async () => {
    app.state.online.room.inRoom = false;
    listRooms(next);
    pick('next');
    mocks.joinLobbyRoom.mockResolvedValueOnce(joined(next));
    click('#cta-spectate-lobby');
    await flushAsync();
    expect(app.state.online.room.channelId).toBe('next');
    expect(asked()).toEqual([['choices', expect.objectContaining({ observer: true })]]);
  });

  it.each(['before', 'after'])('joins a room as a spectator, though they have begun a search and cancel it %s the room opens', async (when) => {
    app.state.online.room.inRoom = false;
    listRooms(next);
    pick('next');
    const { answer } = slow(mocks.joinLobbyRoom);
    click('#cta-spectate-lobby');
    searchSlowly();
    if (when === 'before') app.toggleQuickMatch();
    answer(joined(next));
    await flushAsync();
    if (when === 'after') app.toggleQuickMatch();
    expect(asked()).toEqual([['choices', expect.objectContaining({ observer: true })]]);
  });

  it.each(['the room list', 'Spectate', 'an invite', 'the queue'])('asks for the password of a room that has one, from %s', async (from) => {
    app.state.online.room.inRoom = false;
    listRooms(locked);
    pick('locked');
    if (from === 'an invite') await invite('locked room');
    else if (from === 'the queue') {
      app.state.queuedRunningIds.add('locked');
      listRooms(locked);
    } else click(from === 'Spectate' ? '#cta-spectate-lobby' : '#cta-primary-lobby');
    expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();
    expect(toasts()).toBe('');

    mocks.joinLobbyRoom.mockResolvedValueOnce(joined(locked));
    await enterPassword();
    expect(mocks.joinLobbyRoom).toHaveBeenCalledWith('Locked room', 'secret');
    expect(app.state.online.room.channelId).toBe('locked');
    expect(asked().map(([operation, payload]) => [operation, payload.observer])).toEqual(from === 'Spectate' ? [['choices', true]] : []);
    expect(toasts()).toBe(from === 'an invite' ? 'Joined room from invite: locked room' : '');
  });

  it.each([null, 'old password'])('asks for the password of a room that refuses an invite with the password %s', async (password) => {
    mocks.joinLobbyRoom.mockRejectedValueOnce('The room password is incorrect. (room_password)');
    await invite('Locked room', password);
    expect(toasts()).toBe(password ? 'The room password is incorrect. (room_password)' : '');
    await enterPassword();
    expect(mocks.joinLobbyRoom).toHaveBeenLastCalledWith('Locked room', 'secret');
    expect(toasts()).toContain('Joined room from invite: Locked room');
  });

  it('does not ask for the password over another dialog, or of a room the player no longer wants', async () => {
    const { refuse } = slow(mocks.joinLobbyRoom);
    void invite('Locked room');
    app.openCreateRoomModal();
    refuse('The room password is incorrect. (room_password)');
    await flushAsync();
    expect(document.querySelector('#cr-form')).not.toBeNull();
    expect(toasts()).toBe('The room password is incorrect. (room_password)');
    app.closeModal();

    const first = slow(mocks.joinLobbyRoom);
    void invite('Locked room');
    const second = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    second.answer(joined(next));
    await flushAsync();
    first.refuse('The room password is incorrect. (room_password)');
    await flushAsync();
    expect(document.querySelector('#jp-form')).toBeNull();
    expect(app.state.online.room.channelId).toBe('next');
  });

  it.each([
    ['they have left it in between', () => app.applyLobbyEvents(reply(event('channel_left'))), 'Tanya'],
    ['it has another host by now', () => {}, 'Yuri'],
  ])('keeps the settings of a room the player has joined twice, unless %s', (_, meanwhile, host) => {
    const rm = app.state.online.room, settings = { map_metadata: {} };
    app.applyLobbyEvents(joined(next));
    rm.hostOptions = settings;
    app.state.subTab = 'lobbies';
    app.applyLobbyEvents(joined(next));
    expect(rm.hostOptions).toBe(settings);
    expect(app.state.subTab).toBe('room');
    meanwhile();
    app.applyLobbyEvents(reply(event('joined', { channel: next, members: [{ name: host, flags: 1 }, { name: 'Boris', flags: 0 }] })));
    expect(rm).toMatchObject({ hostOptions: null, hostName: host });
  });

  it('asks again for a room picked before the player left their last one', async () => {
    slow(mocks.joinLobbyRoom);
    void invite('Next room');
    app.leaveActiveRoom();
    slow(mocks.joinLobbyRoom);
    void invite('Next room');
    expect(mocks.joinLobbyRoom).toHaveBeenCalledTimes(2);
  });

  it('forgets a queued room once the player is in it', () => {
    app.state.queuedRunningIds.add('next');
    app.applyLobbyEvents(joined(next));
    expect(app.state.queuedRunningIds.size).toBe(0);
  });

  it('waits with the password of a queued room while another dialog is open', () => {
    app.state.online.room.inRoom = false;
    app.state.queuedRunningIds.add('locked');
    app.openCreateRoomModal();
    document.querySelector<HTMLInputElement>('#cr-name')!.value = 'Half a na';
    listRooms(locked);
    expect(document.querySelector<HTMLInputElement>('#cr-name')?.value).toBe('Half a na');
    app.closeModal();
    listRooms(locked);
    expect(document.querySelector('#jp-form')?.textContent).toContain('Locked room');
    app.closeModal();
    listRooms(locked);
    expect(document.querySelector('#jp-form')).toBeNull();
  });

  it.each(['host', 'guest'])('takes the %s of a found match to its room, whatever else is refused', async (role) => {
    app.state.online.room.inRoom = false;
    const [us, them] = [{ name: 'Boris', country: 0, color: 0 }, { name: 'Tanya', country: 1, color: 1 }];
    const find = () => app.handleQuickMatchPairing({ seed: 7, host: role === 'host' ? us : them, guest: role === 'host' ? them : us });
    const request = role === 'host' ? mocks.createLobbyRoom : mocks.joinPairedQuickMatch;
    const { answer } = slow(request);
    void find();
    mocks.joinLobbyRoom.mockRejectedValueOnce('This room is full. (room_full)');
    await invite('Full room');
    await flushAsync();
    expect(asked()).toEqual([]);
    answer(joined(next));
    await flushAsync();
    expect(app.state.online.room.channelId).toBe('next');

    app.state.online.room.inRoom = false;
    mocks.sendLobbyCommand.mockClear();
    request.mockRejectedValueOnce('timed out');
    await find();
    expect(asked()).toEqual([backToLobby]);
  });

  it.each([
    ['whose room has closed', 'timed out', true, null, [backToLobby]],
    ['who is still in a room', 'timed out', false, null, []],
    ['whose match is still on', 'Finish the active match before joining another. (match_active)', true, { matchId: 'on' }, []],
    ['whose match has been called off', 'Finish the active match before joining another. (match_active)', true, null, [backToLobby]],
    ['who is still offered a match that is over', 'timed out', true, { matchId: 'over' }, [backToLobby]],
  ])('takes a player %s to the public lobby when their search fails', async (_who, error, closed, match, expected) => {
    app.state.online.resumableMatch = match as any;
    const { refuse } = slow(mocks.startQuickMatchQueue);
    app.toggleQuickMatch();
    if (closed) app.applyLobbyEvents(reply(event('channel_left')));
    await flushAsync();
    expect(asked()).toEqual([]);
    refuse(error);
    await flushAsync();
    expect(app.state.qm.searching).toBe(false);
    expect(asked()).toEqual(expected);
  });

  it('goes on with a search begun in a new room before the answer that has opened it', async () => {
    const { answer } = slow(mocks.createLobbyRoom);
    createRoom('Next room');
    const news = reply(event('channel_left'), event('created', { channel: next, members: [{ name: 'Boris', flags: 1 }] }));
    app.applyLobbyEvents(news);
    slow(mocks.startQuickMatchQueue);
    app.toggleQuickMatch();
    answer(news);
    await flushAsync();
    expect(app.state.qm.searching).toBe(true);
  });

  it.each([
    ['Join', 'opens with its answer'],
    ['Create Room', 'opens with its answer'],
    ['Join', 'opens after its answer'],
    ['Join', 'opens though its answer was lost'],
    ['Join', 'was picked before a Cancel'],
  ])('goes on with a search begun on the way to a room of %s that %s, even if it closes', async (button, how) => {
    if (how.includes('Cancel')) app.toggleQuickMatch();
    const { answer, refuse } = slow(button === 'Join' ? mocks.joinLobbyRoom : mocks.createLobbyRoom);
    if (button === 'Join') void invite('Next room');
    else createRoom('Next room');
    if (how.includes('Cancel')) app.toggleQuickMatch();
    await flushAsync();
    mocks.startQuickMatchQueue.mockClear();
    app.setTopSection('multiplayer', 'quickmatch');
    const search = searchSlowly();
    if (how.includes('lost')) refuse('Lobby offline');
    else answer(how.includes('after') ? reply(event('channel_left')) : joined(next));
    await flushAsync();
    if (/after|lost/.test(how)) app.applyLobbyEvents(joined(next));
    expect(app.state.online.room.channelId).toBe('next');
    expect(app.state.subTab).toBe('quickmatch');
    app.applyLobbyEvents(reply(event('channel_left')));
    expect(app.state.qm.searching).toBe(true);
    expect(asked()).toEqual([]);
    await search();
    expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['cancels the search begun on the way there', () => app.toggleQuickMatch(), 1],
    ['picks it again', () => void invite('Next room'), 2],
  ])('opens a room after all for a player who %s', async (_, meanwhile, joins) => {
    listRooms(next);
    pick('next');
    const { answer } = slow(mocks.joinLobbyRoom);
    click('#cta-primary-lobby');
    searchSlowly();
    if (joins > 1) slow(mocks.joinLobbyRoom);
    meanwhile();
    expect(mocks.joinLobbyRoom).toHaveBeenCalledTimes(joins);
    answer(joined(next));
    await flushAsync();
    app.applyLobbyEvents(joined(next));
    expect(app.state.subTab).toBe('room');
    expect(app.state.qm.searching).toBe(false);
  });

  it.each(['Join', 'Create Room', "Join of VeraBOT's room"].flatMap((button) =>
    [[button, false, false], [button, false, true], [button, true, false], [button, true, true]] as const))(
    'leaves a player to the room of %s pressed while their search still checks the game, unless it is full: %s (answered first: %s)', async (button, full, first) => {
      const search = searchSlowly();
      const { answer, refuse } = slow(button === 'Join' ? mocks.joinLobbyRoom : mocks.createLobbyRoom);
      if (button === 'Join') void invite('Next room');
      else if (button === 'Create Room') createRoom('Next room');
      else pressJoinOfVeraBot();
      if (!first) await search();
      expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
      if (full) refuse('This room is full. (room_full)');
      else answer(reply(event('channel_left')));
      await flushAsync();
      if (first) await search();
      // A full answer leaves the new room to the next one.
      if (!full) app.applyLobbyEvents(joined(button.includes('Vera') ? { ...next, name: "Boris's_game" } : next));
      expect(app.state.qm.searching).toBe(full);
      expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(full ? 1 : 0);
      expect(app.state.online.room.channelId).toBe(full ? 'old' : 'next');
    });

  it('searches once every room picked since is full, and at once if they were all picked before', async () => {
    slow(mocks.joinLobbyRoom);
    void invite('Old pick');
    const search = searchSlowly();
    const picks = ['Next room', 'Other room'].map((name) => {
      const held = slow(mocks.joinLobbyRoom);
      void invite(name);
      return held;
    });
    await search();
    for (const { refuse } of picks.reverse()) {
      expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
      refuse('This room is full. (room_full)');
      await flushAsync();
    }
    expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['takes them out of their room and from the way to another', true, true],
    ['leaves them there and on the way to another if the lobby has not heard of the search', false, true],
    ['leaves them on the way to a room if the lobby has not heard of the search', false, false],
  ])("a player's Cancel %s", async (_, told, inRoom) => {
    app.state.online.room.inRoom = inRoom;
    if (told) {
      slow(mocks.cancelQuickMatchQueue);
      app.toggleQuickMatch();
    } else searchSlowly();
    const { refuse } = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    app.toggleQuickMatch();
    expect(app.state.qm.searching).toBe(false);
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(told ? 1 : 0);
    // Without a Cancel at the lobby, the player is still on their way to the next room.
    app.applyLobbyEvents(reply(event('channel_left')));
    await flushAsync();
    expect(asked()).toEqual([]);
    refuse('This room is full. (room_full)');
    await flushAsync();
    expect(asked()).toEqual(told ? [] : [backToLobby]);
  });

  it('leaves a player in their room after a Cancel if the lobby has not heard of the search', () => {
    searchSlowly();
    app.toggleQuickMatch();
    expect(app.state.qm.searching).toBe(false);
    expect(mocks.cancelQuickMatchQueue).not.toHaveBeenCalled();
    expect(app.state.online.room.inRoom).toBe(true);
  });

  it.each(['', ', and a search since then has been cancelled too'])('brings a player back from a room that closes, though an older Cancel is still unanswered%s', (again) => {
    slow(mocks.cancelQuickMatchQueue);
    app.toggleQuickMatch();
    app.toggleQuickMatch();
    slow(mocks.joinLobbyRoom);
    void invite('Next room');
    if (again) {
      app.toggleQuickMatch();
      app.toggleQuickMatch();
    }
    app.applyLobbyEvents(joined(next));
    app.applyLobbyEvents(reply(event('channel_left')));
    expect(asked()).toEqual([backToLobby]);
  });

  it('leaves a place in the queue that comes after the Cancel to the room picked since', async () => {
    app.toggleQuickMatch();
    app.toggleQuickMatch();
    await flushAsync();
    const { refuse } = slow(mocks.joinLobbyRoom);
    void invite('Next room');
    app.applyLobbyEvents(reply(event('channel_left'), event('joined', { channel: queue, members: [] })));
    await flushAsync();
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
    refuse('This room is full. (room_full)');
    await flushAsync();
    expect(asked()).toEqual([backToLobby]);
  });

  it.each([
    ['from an invite', 'is still on the page'],
    ['with Join', 'is still on the page'],
    ['with Spectate', 'is still on the page'],
    ['from an invite', 'has opened since the Cancel'],
    ['from an invite', 'has yet to open for the first pick'],
    ['from an invite', 'they had picked during that search'],
  ] as const)('brings a player back who cancels a search and picks their last room again %s, which %s', async (how, room) => {
    const opens = () => app.applyLobbyEvents(joined(next)), again = picks[how];
    const steps = [() => { slow(mocks.joinLobbyRoom); void invite('Next room'); }, search];
    if (room.includes('during')) steps.reverse();
    steps[0]();
    if (room.includes('page')) opens();
    steps[1]();
    const { answer } = slow(mocks.cancelQuickMatchQueue);
    app.toggleQuickMatch();
    if (room.includes('since')) opens();
    listRooms(next);
    pick('next');
    slow(mocks.joinLobbyRoom);
    again();
    expect(mocks.joinLobbyRoom).toHaveBeenCalledTimes(2);
    if (room.includes('yet')) opens();
    answer(reply(...[queue, { name: 'Lob_41_2', kind: 1 }].flatMap((channel) =>
      [event('channel_left'), event('joined', { channel, members: [] })])));
    await flushAsync();
    expect(app.state.online.room.inRoom).toBe(false);
    opens();
    expect(app.state.online.room.channelId).toBe('next');
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
    // The Cancel is over now, so the room that they are in opens without another join.
    pick('next');
    again();
    expect(app.state.subTab).toBe('room');
    expect(mocks.joinLobbyRoom).toHaveBeenCalledTimes(2);
  });

  it.each(ways.flatMap((how) => [[how, 'a search'], [how, 'another room']] as const))('brings a player back who picks their room again %s after %s', async (how, last) => {
    app.applyLobbyEvents(joined(next));
    if (last === 'a search') search();
    else { slow(mocks.joinLobbyRoom); void invite('Other room'); }
    listRooms(next);
    pick('next');
    slow(mocks.joinLobbyRoom);
    picks[how]();
    expect(mocks.joinLobbyRoom).toHaveBeenLastCalledWith('Next room', '');
    for (const channel of [last === 'a search' ? queue : room('other', 'Other room'), next]) {
      app.applyLobbyEvents(reply(event('channel_left'), event('joined', { channel, members: [{ name: 'Tanya', flags: 1 }] })));
    }
    expect(app.state.qm.searching).toBe(false);
    expect(app.state.online.room.channelId).toBe('next');
  });

  it.each(ways)('ends a search that the lobby has not heard of when the player picks their room again %s', async (how) => {
    app.applyLobbyEvents(joined(next));
    const goOn = searchSlowly();
    listRooms(next);
    pick('next');
    picks[how]();
    expect(app.state.subTab).toBe('room');
    await goOn();
    expect(mocks.startQuickMatchQueue).not.toHaveBeenCalled();
    expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();
    expect(app.state.online.room.channelId).toBe('next');
  });

  it.each(['is on its way', 'still checks the game'])('goes on with a search that %s when the last room opens again after its match', async (when) => {
    app.state.online.room.inRoom = false;
    const goOn = when === 'is on its way' ? (search(), flushAsync) : searchSlowly();
    // Without its last host, the room has a new name.
    const channel = room('next', "Yuri's_game");
    app.applyLobbyEvents(reply(event('room_reopened', { channel, members: [{ name: 'Yuri', flags: 1 }, { name: 'Boris', flags: 0 }] })));
    expect(app.state.online.room.channelName).toBe("Yuri's_game");
    expect(app.state.subTab).not.toBe('room');
    await goOn();
    expect(mocks.startQuickMatchQueue).toHaveBeenCalledTimes(1);
    app.applyLobbyEvents(reply(event('channel_left'), event('joined', { channel: queue, members: [] })));
    expect(app.state.online.qm.inQueue).toBe(true);
    expect(mocks.cancelQuickMatchQueue).not.toHaveBeenCalled();
  });

  it('opens the room that the page still shows once a Cancel has failed', async () => {
    search();
    mocks.cancelQuickMatchQueue.mockRejectedValueOnce('Lobby offline');
    app.toggleQuickMatch();
    await flushAsync();
    await invite('old room');
    expect(mocks.joinLobbyRoom).not.toHaveBeenCalled();
    expect(app.state.subTab).toBe('room');
  });

  it('leaves the queue again if it takes a player in only after they have gone to a room', async () => {
    slow(mocks.startQuickMatchQueue);
    app.toggleQuickMatch();
    mocks.joinLobbyRoom.mockResolvedValueOnce(joined(next));
    await invite('Next room');
    app.applyLobbyEvents(reply(event('channel_left'), event('joined', { channel: queue, members: [] })));
    expect(app.state.qm.searching).toBe(false);
    expect(mocks.cancelQuickMatchQueue).toHaveBeenCalledTimes(1);
  });

  it('suggests a room name that is not taken', () => {
    const suggested = () => {
      app.openCreateRoomModal();
      return document.querySelector<HTMLInputElement>('#cr-name')!.value;
    };
    expect(suggested()).toBe("Boris's_game");
    app.state.online.room.channelName = "Boris's_game";
    expect(suggested()).toBe("Boris's_game_2");
    app.state.online.liveChannels = [room('two', "boris's_game_2")] as any;
    expect(suggested()).toBe("Boris's_game_3");
  });
});
