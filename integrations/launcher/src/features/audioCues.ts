import type { AudioCueEvents } from '../backend/tauriBridge';
import { pickLang, type UiLang } from '../i18n/translations';

export type AudioCueKind = keyof AudioCueEvents;

export interface AudioCueConfig {
  enabled: boolean;
  volume: number;
  onlyWhenUnfocused: boolean;
  desktopAlertsEnabled: boolean;
  events: AudioCueEvents;
}

export interface AudioCueTriggerContext {
  isUnfocused: boolean;
  isEngineRunning: boolean;
  force?: boolean;
  title?: string;
  body?: string;
}

export interface AudioCueDispatchResult {
  playedAudio: boolean;
  requestedAttention: boolean;
  sentNotification: boolean;
  suppressedReason?: 'disabled' | 'event_disabled' | 'engine_running' | 'focused' | 'cooldown' | 'volume_zero';
}

interface ToneStep {
  freq: number;
  /** Offset in seconds from cue start */
  offsetSec: number;
  /** Note duration in seconds */
  durationSec: number;
  /** Oscillator waveform */
  wave: OscillatorType;
  /** Relative gain multiplier (0..1) */
  gain: number;
  /** Optional subtle fifth/octave harmonic overtone */
  overtoneRatio?: number;
  overtoneGain?: number;
}

export interface AudioCueSpec {
  kind: AudioCueKind;
  critical: boolean;
  cooldownMs: number;
  labelEn: string;
  labelZh: string;
  labelDe: string;
  labelTh: string;
  labelVi: string;
  descEn: string;
  descZh: string;
  descDe: string;
  descTh: string;
  descVi: string;
  tones: ToneStep[];
}

export const AUDIO_CUE_ORDER: AudioCueKind[] = [
  'matchFound',
  'matchStarting',
  'playerJoined',
  'allReady',
  'whisper',
  'roomAlert',
];

export const AUDIO_CUE_SPECS: Record<AudioCueKind, AudioCueSpec> = {
  matchFound: {
    kind: 'matchFound',
    critical: true,
    cooldownMs: 3000,
    labelEn: 'Quick Match Found / Queue Ready',
    labelZh: '快速匹配成功 / 排队房间开放',
    labelDe: 'Schnelles Spiel gefunden / Warteschlange bereit',
    labelTh: 'พบคู่จับคู่ด่วน / ห้องในคิวพร้อมแล้ว',
    labelVi: 'Tìm thấy Đấu Nhanh / Hàng chờ sẵn sàng',
    descEn: 'Urgent radar lock chime when paired or a queued room reopens.',
    descZh: '排位配对成功或排队中的房间重新开放时播放紧急雷达锁定提示音。',
    descDe: 'Dringender Radarton, wenn ein Match gefunden wird oder ein Raum in der Warteschlange öffnet.',
    descTh: 'เสียงเรดาร์แจ้งเตือนทันทีเมื่อจับคู่สำเร็จหรือห้องที่ต่อคิวไว้เปิดให้เข้า',
    descVi: 'Âm hiệu khóa mục tiêu khẩn khi ghép trận thành công hoặc phòng đang chờ mở lại.',
    tones: [
      { freq: 523.25, offsetSec: 0.0, durationSec: 0.11, wave: 'triangle', gain: 0.65, overtoneRatio: 2, overtoneGain: 0.22 },
      { freq: 659.25, offsetSec: 0.12, durationSec: 0.11, wave: 'triangle', gain: 0.7, overtoneRatio: 2, overtoneGain: 0.24 },
      { freq: 783.99, offsetSec: 0.24, durationSec: 0.12, wave: 'triangle', gain: 0.76, overtoneRatio: 1.5, overtoneGain: 0.24 },
      { freq: 1046.5, offsetSec: 0.36, durationSec: 0.32, wave: 'triangle', gain: 0.82, overtoneRatio: 0.5, overtoneGain: 0.28 },
    ],
  },
  matchStarting: {
    kind: 'matchStarting',
    critical: true,
    cooldownMs: 3000,
    labelEn: 'Match Starting',
    labelZh: '对局启动',
    labelDe: 'Match startet',
    labelTh: 'กำลังเริ่มแมตช์',
    labelVi: 'Trận đấu bắt đầu',
    descEn: 'Command confirmation chord when the host launches VERA20k.',
    descZh: '房主开始比赛并启动 VERA20k 时播放指挥确认和弦。',
    descDe: 'Bestätigungsakkord, wenn der Host VERA20k startet.',
    descTh: 'เสียงสัญญาณยืนยันเมื่อเจ้าของห้องเริ่มเกม VERA20k',
    descVi: 'Hợp âm xác nhận khi chủ phòng khởi chạy VERA20k.',
    tones: [
      { freq: 392.0, offsetSec: 0.0, durationSec: 0.14, wave: 'triangle', gain: 0.65, overtoneRatio: 1.5, overtoneGain: 0.3 },
      { freq: 523.25, offsetSec: 0.17, durationSec: 0.34, wave: 'triangle', gain: 0.72, overtoneRatio: 1.5, overtoneGain: 0.3 },
      { freq: 1046.5, offsetSec: 0.17, durationSec: 0.3, wave: 'sine', gain: 0.22 },
    ],
  },
  playerJoined: {
    kind: 'playerJoined',
    critical: false,
    cooldownMs: 1500,
    labelEn: 'Player Joined / Host Transfer',
    labelZh: '玩家加入房间 / 成为房主',
    labelDe: 'Spieler beigetreten / Host-Wechsel',
    labelTh: 'ผู้เล่นเข้าห้อง / โอนสิทธิ์เจ้าของห้อง',
    labelVi: 'Người chơi vào phòng / Chuyển chủ phòng',
    descEn: 'Warm two-tone ping when someone enters your room or you become host.',
    descZh: '有玩家进入房间或房主权限移交给你时播放双音提示。',
    descDe: 'Zweiton-Signal, wenn jemand deinen Raum betritt oder du Host wirst.',
    descTh: 'เสียงแจ้งเตือนสองจังหวะเมื่อมีคนเข้าห้องของคุณหรือคุณได้เป็นเจ้าของห้อง',
    descVi: 'Âm báo hai nốt ấm áp khi có người vào phòng hoặc bạn trở thành chủ phòng.',
    tones: [
      { freq: 659.25, offsetSec: 0.0, durationSec: 0.13, wave: 'triangle', gain: 0.58, overtoneRatio: 1.5, overtoneGain: 0.18 },
      { freq: 880.0, offsetSec: 0.11, durationSec: 0.22, wave: 'sine', gain: 0.66, overtoneRatio: 0.5, overtoneGain: 0.22 },
    ],
  },
  allReady: {
    kind: 'allReady',
    critical: false,
    cooldownMs: 2500,
    labelEn: 'All Players Ready',
    labelZh: '全员已准备',
    labelDe: 'Alle Spieler bereit',
    labelTh: 'ผู้เล่นทุกคนพร้อมแล้ว',
    labelVi: 'Tất cả người chơi sẵn sàng',
    descEn: 'Clean verification triad once every seated player marks ready.',
    descZh: '房间内所有玩家点击准备就绪时播放三音确认提示。',
    descDe: 'Dreiklang, sobald alle Spieler im Raum bereit sind.',
    descTh: 'เสียงคอร์ดสามจังหวะเมื่อผู้เล่นในที่นั่งทุกคนกดพร้อม',
    descVi: 'Hợp âm ba nốt xác nhận khi mọi người chơi trong phòng đều đã sẵn sàng.',
    tones: [
      { freq: 587.33, offsetSec: 0.0, durationSec: 0.12, wave: 'triangle', gain: 0.58 },
      { freq: 739.99, offsetSec: 0.105, durationSec: 0.12, wave: 'triangle', gain: 0.64 },
      { freq: 880.0, offsetSec: 0.21, durationSec: 0.28, wave: 'triangle', gain: 0.74, overtoneRatio: 0.5, overtoneGain: 0.24 },
    ],
  },
  whisper: {
    kind: 'whisper',
    critical: false,
    cooldownMs: 1200,
    labelEn: 'Private Whisper / @Mention',
    labelZh: '私聊 / 提及 (@昵称)',
    labelDe: 'Flüsternachricht / @Erwähnung',
    labelTh: 'ข้อความส่วนตัว / กล่าวถึง (@ชื่อ)',
    labelVi: 'Tin nhắn riêng / @Nhắc tên',
    descEn: 'Soft comm-channel blip for private messages or direct mentions.',
    descZh: '收到私聊消息或他人提及你的昵称时播放轻柔通讯提示音。',
    descDe: 'Sanfter Funkton bei privaten Nachrichten oder direkter Erwähnung.',
    descTh: 'เสียงวิทยุเบา ๆ เมื่อได้รับข้อความส่วนตัวหรือมีคนกล่าวถึงชื่อของคุณ',
    descVi: 'Âm báo liên lạc nhẹ khi có tin nhắn riêng hoặc người khác nhắc tên bạn.',
    tones: [
      { freq: 880.0, offsetSec: 0.0, durationSec: 0.1, wave: 'sine', gain: 0.52 },
      { freq: 1174.66, offsetSec: 0.1, durationSec: 0.16, wave: 'sine', gain: 0.58, overtoneRatio: 0.5, overtoneGain: 0.16 },
    ],
  },
  roomAlert: {
    kind: 'roomAlert',
    critical: false,
    cooldownMs: 1500,
    labelEn: 'Invites & Room Notices',
    labelZh: '邀请链接与房间通知',
    labelDe: 'Einladungen & Raumhinweise',
    labelTh: 'คำเชิญ & แจ้งเตือนห้อง',
    labelVi: 'Lời mời & Thông báo phòng',
    descEn: 'Notice tone for deep-link invites, kicks, or start rejections.',
    descZh: '打开邀请链接、被移出房间或开局被拒绝时播放提醒音。',
    descDe: 'Hinweiston für Einladungslinks, Rauswürfe oder abgelehnte Starts.',
    descTh: 'เสียงแจ้งเตือนสำหรับลิงก์คำเชิญ การเตะออกจากห้อง หรือการเริ่มเกมที่ถูกปฏิเสธ',
    descVi: 'Âm thông báo cho liên kết mời, bị đuổi khỏi phòng hoặc từ chối bắt đầu trận.',
    tones: [
      { freq: 698.46, offsetSec: 0.0, durationSec: 0.14, wave: 'triangle', gain: 0.62, overtoneRatio: 1.5, overtoneGain: 0.16 },
      { freq: 523.25, offsetSec: 0.13, durationSec: 0.24, wave: 'triangle', gain: 0.6, overtoneRatio: 0.5, overtoneGain: 0.2 },
    ],
  },
};

export const MASTER_GAIN_SCALE = 0.62;
export const LOOKAHEAD_SEC = 0.03;

export interface ToneEnvelopeTiming {
  attackEnd: number;
  sustainEnd: number;
  releaseEnd: number;
  sustainGain: number;
}

/**
 * Computes a warm Attack -> Sustain -> Smooth Release envelope so short chimes hold clear
 * acoustic energy instead of collapsing below -20 dB within milliseconds.
 */
export function computeToneEnvelope(
  start: number,
  duration: number,
  peakGain: number
): ToneEnvelopeTiming {
  const safeDur = Math.max(0.08, duration);
  const safePeak = Math.max(0.001, peakGain);
  const attack = Math.min(0.012, safeDur * 0.15);
  const attackEnd = start + attack;
  const sustainEnd = start + Math.max(attack + 0.025, safeDur * 0.65);
  const releaseEnd = start + safeDur + 0.06;
  return {
    attackEnd,
    sustainEnd,
    releaseEnd,
    sustainGain: Math.max(0.001, safePeak * 0.72),
  };
}

export function clampAudioVolume(raw: number): number {
  if (!Number.isFinite(raw)) return 70;
  return Math.max(0, Math.min(100, Math.round(raw)));
}

function escapeRegExp(str: string): string {
  return str.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

const CJK_SCRIPT_RE = /\p{Script=Han}|\p{Script=Hiragana}|\p{Script=Katakana}/u;
const CJK_BOUNDARY = '\\p{Script=Han}\\p{Script=Hiragana}\\p{Script=Katakana}';
const NON_WORD_OR_CJK = `(?:[^\\p{L}\\p{N}_]|[${CJK_BOUNDARY}])`;

/**
 * Returns true if an incoming chat message is a private whisper or directly mentions `myNickname`
 * (via `@Nick`, leading `Nick:`, standalone word match, or natural CJK text without spaces).
 */
export function isWhisperOrMention(
  text: string,
  myNickname: string | null | undefined,
  isPrivate: boolean
): boolean {
  if (isPrivate) return true;
  const nick = (myNickname || '').trim();
  if (nick.length < 2) return false;
  if (CJK_SCRIPT_RE.test(nick)) {
    return text.toLowerCase().includes(nick.toLowerCase());
  }
  const escaped = escapeRegExp(nick);
  // Allow spaces, @, ASCII/CJK punctuation, or adjacent CJK ideographs/kana as boundaries,
  // while rejecting partial hits inside Latin/Cyrillic/alphanumeric words (e.g. "halvorian").
  const re = new RegExp(`(?:^|${NON_WORD_OR_CJK})${escaped}(?=$|${NON_WORD_OR_CJK})`, 'iu');
  return re.test(text);
}

/**
 * Checks whether all seated human players are ready (requiring >= 2 human seats so solo rooms stay quiet).
 */
export function areAllRoomHumansReady(
  seats: ReadonlyArray<{ isAi: boolean; isHost: boolean; ready: boolean }>
): boolean {
  const humans = seats.filter((s) => !s.isAi);
  if (humans.length < 2) return false;
  return humans.every((s) => s.isHost || s.ready);
}

/**
 * Returns true only on the edge transition from not-all-ready -> all-ready.
 */
export function shouldTriggerAllReadyCue(
  wasAllReady: boolean,
  seats: ReadonlyArray<{ isAi: boolean; isHost: boolean; ready: boolean }>
): boolean {
  return !wasAllReady && areAllRoomHumansReady(seats);
}

export function getAudioCueLabel(kind: AudioCueKind, lang: UiLang): { label: string; desc: string } {
  const spec = AUDIO_CUE_SPECS[kind];
  return {
    label: pickLang(lang, spec.labelEn, spec.labelZh, spec.labelDe, spec.labelTh, spec.labelVi),
    desc: pickLang(lang, spec.descEn, spec.descZh, spec.descDe, spec.descTh, spec.descVi),
  };
}

export interface AudioContextLike {
  state: AudioContextState | 'interrupted' | string;
  currentTime: number;
  destination: AudioDestinationNode;
  resume(): Promise<void>;
  createOscillator(): OscillatorNode;
  createGain(): GainNode;
  createBiquadFilter(): BiquadFilterNode;
}

export interface LobbyAudioCueManagerDeps {
  createAudioContext?: () => AudioContextLike | null;
  now?: () => number;
  requestAttention?: (critical: boolean) => Promise<boolean> | boolean;
  sendNotification?: (title: string, body?: string) => boolean;
}

function defaultCreateAudioContext(): AudioContextLike | null {
  if (typeof window === 'undefined') return null;
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (typeof Ctor !== 'function') return null;
  try {
    return new Ctor();
  } catch {
    return null;
  }
}

function defaultSendNotification(title: string, body?: string): boolean {
  if (typeof window === 'undefined' || typeof window.Notification !== 'function') return false;
  if (window.Notification.permission !== 'granted') return false;
  try {
    const n = new window.Notification(title, {
      body: body || undefined,
      silent: true,
    });
    n.onclick = () => {
      try {
        window.focus();
      } catch {
        // ignore
      }
      n.close();
    };
    return true;
  } catch {
    return false;
  }
}

export function requestBrowserNotificationPermission(): void {
  if (typeof window === 'undefined' || typeof window.Notification !== 'function') return;
  if (window.Notification.permission !== 'default') return;
  try {
    void window.Notification.requestPermission().catch(() => {});
  } catch {
    // ignore
  }
}

export class LobbyAudioCueManager {
  private audioCtx: AudioContextLike | null = null;
  private lastPlayedAt = new Map<AudioCueKind, number>();
  private readonly createAudioContext: () => AudioContextLike | null;
  private readonly now: () => number;
  private readonly requestAttention?: (critical: boolean) => Promise<boolean> | boolean;
  private readonly sendNotification: (title: string, body?: string) => boolean;

  constructor(deps: LobbyAudioCueManagerDeps = {}) {
    this.createAudioContext = deps.createAudioContext ?? defaultCreateAudioContext;
    this.now = deps.now ?? (() => Date.now());
    this.requestAttention = deps.requestAttention;
    this.sendNotification = deps.sendNotification ?? defaultSendNotification;
  }

  /** Lazily initializes and resumes the AudioContext after a user gesture. */
  unlock(): void {
    const ctx = this.ensureContext();
    if (!ctx) return;
    if (ctx.state !== 'running') {
      void ctx.resume().catch(() => {});
    }
  }

  resetCooldowns(): void {
    this.lastPlayedAt.clear();
  }

  private ensureContext(): AudioContextLike | null {
    if (this.audioCtx && this.audioCtx.state === 'closed') {
      this.audioCtx = null;
    }
    if (!this.audioCtx) {
      this.audioCtx = this.createAudioContext();
    }
    return this.audioCtx;
  }

  /**
   * Triggers a synthesized lobby audio cue and optional unfocused desktop attention/notification.
   */
  trigger(
    kind: AudioCueKind,
    cfg: AudioCueConfig,
    ctx: AudioCueTriggerContext
  ): AudioCueDispatchResult {
    const spec = AUDIO_CUE_SPECS[kind];
    const force = Boolean(ctx.force);
    const nowMs = this.now();

    if (!force) {
      if (ctx.isEngineRunning) {
        return { playedAudio: false, requestedAttention: false, sentNotification: false, suppressedReason: 'engine_running' };
      }
      if (!cfg.events[kind]) {
        return { playedAudio: false, requestedAttention: false, sentNotification: false, suppressedReason: 'event_disabled' };
      }
      const prev = this.lastPlayedAt.get(kind);
      if (prev !== undefined && nowMs - prev < spec.cooldownMs) {
        return { playedAudio: false, requestedAttention: false, sentNotification: false, suppressedReason: 'cooldown' };
      }
    }

    let requestedAttention = false;
    let sentNotification = false;

    if (!force && cfg.desktopAlertsEnabled && ctx.isUnfocused) {
      if (this.requestAttention) {
        try {
          void Promise.resolve(this.requestAttention(spec.critical)).catch(() => {});
          requestedAttention = true;
        } catch {
          // ignore
        }
      }
      if (ctx.title) {
        sentNotification = this.sendNotification(ctx.title, ctx.body);
      }
    }

    const recordCooldownIfActed = (acted: boolean) => {
      if (!force && acted) {
        this.lastPlayedAt.set(kind, nowMs);
      }
    };

    if (!force && !cfg.enabled) {
      recordCooldownIfActed(requestedAttention || sentNotification);
      return {
        playedAudio: false,
        requestedAttention,
        sentNotification,
        suppressedReason: 'disabled',
      };
    }

    if (!force && cfg.onlyWhenUnfocused && !ctx.isUnfocused) {
      recordCooldownIfActed(requestedAttention || sentNotification);
      return {
        playedAudio: false,
        requestedAttention,
        sentNotification,
        suppressedReason: 'focused',
      };
    }

    const vol = clampAudioVolume(cfg.volume);
    if (vol <= 0) {
      recordCooldownIfActed(requestedAttention || sentNotification);
      return {
        playedAudio: false,
        requestedAttention,
        sentNotification,
        suppressedReason: 'volume_zero',
      };
    }

    const playedAudio = this.synthesize(spec, vol / 100, nowMs, force);
    recordCooldownIfActed(playedAudio || requestedAttention || sentNotification);
    return { playedAudio, requestedAttention, sentNotification };
  }

  private synthesize(
    spec: AudioCueSpec,
    masterVolume: number,
    triggeredAtMs: number,
    force: boolean
  ): boolean {
    const ctx = this.ensureContext();
    if (!ctx) return false;
    try {
      if (ctx.state === 'running') {
        this.scheduleSpec(ctx, spec, masterVolume);
        return true;
      }
      // Never schedule tones onto a suspended/interrupted timeline (would queue a stale burst on next click).
      // Attempt to resume and schedule only if it transitions to running while still fresh.
      const maxResumeWaitMs = force ? 1500 : 1000;
      void ctx
        .resume()
        .then(() => {
          if (ctx.state !== 'running') return;
          const nowAfterResume = this.now();
          const elapsed = nowAfterResume - triggeredAtMs;
          if (elapsed < 0 || elapsed >= maxResumeWaitMs) return;
          if (!force) {
            const prev = this.lastPlayedAt.get(spec.kind);
            // Allow this same trigger's own attention-recorded timestamp (prev === triggeredAtMs)
            // while still deduplicating concurrent/other triggers within cooldownMs.
            if (prev !== undefined && prev !== triggeredAtMs && nowAfterResume - prev < spec.cooldownMs) {
              return;
            }
            this.lastPlayedAt.set(spec.kind, nowAfterResume);
          }
          this.scheduleSpec(ctx, spec, masterVolume);
        })
        .catch(() => {});
      return false;
    } catch {
      return false;
    }
  }

  private scheduleSpec(ctx: AudioContextLike, spec: AudioCueSpec, masterVolume: number): void {
    const master = ctx.createGain();
    // Loud, clear output (~0.62 max scale, ~0.43 at default 70%) with safe headroom against clipping.
    master.gain.setValueAtTime(Math.max(0.0001, masterVolume * MASTER_GAIN_SCALE), ctx.currentTime);

    const filter = ctx.createBiquadFilter();
    filter.type = 'lowpass';
    filter.frequency.setValueAtTime(4800, ctx.currentTime);
    filter.Q.setValueAtTime(0.7, ctx.currentTime);

    filter.connect(master);
    master.connect(ctx.destination);

    let activeVoices = 0;
    const onVoiceEnded = () => {
      activeVoices = Math.max(0, activeVoices - 1);
      if (activeVoices === 0) {
        try {
          filter.disconnect?.();
          master.disconnect?.();
        } catch {
          // ignore
        }
      }
    };

    const baseTime = ctx.currentTime + LOOKAHEAD_SEC;
    for (const step of spec.tones) {
      activeVoices += 1;
      this.scheduleOscillator(
        ctx,
        filter,
        step.wave,
        step.freq,
        baseTime + step.offsetSec,
        step.durationSec,
        step.gain,
        onVoiceEnded
      );
      if (step.overtoneRatio && step.overtoneGain) {
        activeVoices += 1;
        this.scheduleOscillator(
          ctx,
          filter,
          'sine',
          step.freq * step.overtoneRatio,
          baseTime + step.offsetSec,
          step.durationSec * 0.9,
          step.overtoneGain,
          onVoiceEnded
        );
      }
    }
  }

  private scheduleOscillator(
    ctx: AudioContextLike,
    dest: AudioNode,
    wave: OscillatorType,
    freq: number,
    start: number,
    duration: number,
    peakGain: number,
    onEnded: () => void
  ): void {
    const osc = ctx.createOscillator();
    const env = ctx.createGain();
    osc.type = wave;
    osc.frequency.setValueAtTime(freq, start);

    const safePeak = Math.max(0.001, peakGain);
    const timing = computeToneEnvelope(start, duration, safePeak);
    // Anchor gain at 0.0001 from currentTime so it never sits at default 1.0 before `start`.
    env.gain.setValueAtTime(0.0001, ctx.currentTime);
    env.gain.setValueAtTime(0.0001, start);
    env.gain.linearRampToValueAtTime(safePeak, timing.attackEnd);
    env.gain.linearRampToValueAtTime(timing.sustainGain, timing.sustainEnd);
    env.gain.exponentialRampToValueAtTime(0.0001, timing.releaseEnd);

    osc.connect(env);
    env.connect(dest);
    osc.onended = () => {
      try {
        osc.disconnect?.();
        env.disconnect?.();
      } catch {
        // ignore
      }
      onEnded();
    };
    osc.start(start);
    osc.stop(timing.releaseEnd + 0.02);
  }
}
