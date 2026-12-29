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
  /** What the launcher itself asked the lobby for, beside the player's own joins. */
  const asked = () => mocks.sendLobbyCommand.mock.calls as unknown as [string, any][];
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
    ['the Quick Match search', 'joined', { name: 'Lob_40_0', kind: 40 }],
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

  it('joins an open room as a spectator, unless the player has gone on to another', async () => {
    listRooms(next);
    pick('next');
    const { answer } = slow(mocks.joinLobbyRoom);
    click('#cta-spectate-lobby');
    slow(mocks.joinLobbyRoom);
    void invite('Other room');
    answer(joined(next));
    await flushAsync();
    expect(asked()).toEqual([]);

    app.state.online.room.inRoom = false;
    pick('next');
    mocks.joinLobbyRoom.mockResolvedValueOnce(joined(next));
    click('#cta-spectate-lobby');
    await flushAsync();
    expect(app.state.online.room.channelId).toBe('next');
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
