import { describe, expect, it } from 'vitest';
import {
  buildRmgOptionsPayload,
  CHAT_TRANSLATION_LANGUAGES,
  DEFAULT_RMG_ADVANCED,
  formatOnlineMapCardTags,
  matchesOnlineMapCategory,
  normalizeTranslateLang,
  ONLINE_MAP_CATEGORIES,
  parseChatCommand,
  RMG_ADVANCED_FIELDS,
  RMG_PLAYER_OPTIONS,
  RMG_PRESETS,
  RMG_RESOURCES,
  RMG_SIZES,
  RMG_TIMES,
  translateTargetCode,
} from '../features/rmgAndChat';

describe('VERA20k Phase C RMG, Online Gallery & Chat Helpers', () => {
  it('defines all 5 VERA RMG presets with headless-safe theaters and full size/player ranges', () => {
    expect(RMG_PRESETS.map((p) => p.id)).toEqual(['duel', 'brawl', 'citywar', 'islands', 'teams']);
    for (const preset of RMG_PRESETS) {
      // Headless `vera20k --generate-map` only accepts Temperate (0) or Snow (1)
      expect(preset.theater === null || preset.theater === 0 || preset.theater === 1).toBe(true);
      expect(preset.players).toBeGreaterThanOrEqual(2);
      expect(preset.players).toBeLessThanOrEqual(120);
      expect(preset.size).toBeGreaterThanOrEqual(0);
      expect(preset.size).toBeLessThanOrEqual(7);
      expect(preset.advanced.tiberium).toBeGreaterThanOrEqual(1);
    }
    expect(RMG_SIZES.map((s) => s.value)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    expect(RMG_PLAYER_OPTIONS[0]).toBe(2);
    expect(RMG_PLAYER_OPTIONS[RMG_PLAYER_OPTIONS.length - 1]).toBe(120);
    expect(RMG_TIMES.length).toBe(4);
    expect(RMG_RESOURCES.length).toBe(4);
    expect(RMG_ADVANCED_FIELDS.length).toBe(12);
  });

  it('builds clamped RMG payloads and only attaches the 12 advanced sliders when enabled', () => {
    const basic = buildRmgOptionsPayload({
      seed: 999999,
      players: 200,
      size: 12,
      mapType: 9,
      theater: 3, // clamped to headless-safe 1
      time: 8,
      resources: -1,
      fairStarts: true,
      useAdvanced: false,
      advanced: DEFAULT_RMG_ADVANCED,
    });
    expect(basic).toEqual({
      seed: 65535,
      players: 120,
      size: 7,
      mapType: 4,
      theater: 1,
      fairStarts: true,
      time: 3,
      resources: 0,
    });
    expect(basic.waterAmount).toBeUndefined();
    expect(basic.techBuildings).toBeUndefined();

    const adv = buildRmgOptionsPayload({
      seed: 4242,
      players: 30,
      size: 7,
      mapType: 3,
      theater: 0,
      time: 2,
      resources: 2,
      fairStarts: false,
      useAdvanced: true,
      advanced: {
        ...DEFAULT_RMG_ADVANCED,
        waterAmount: -5,
        tiberium: 0, // min 1 per engine contract
        techBuildings: 150,
        wild: 45,
      },
    });
    expect(adv.waterAmount).toBe(0);
    expect(adv.tiberium).toBe(1);
    expect(adv.techBuildings).toBe(100);
    expect(adv.wild).toBe(45);
    expect(adv.ruggedness).toBe(DEFAULT_RMG_ADVANCED.ruggedness);
    expect(adv.accessibility).toBe(DEFAULT_RMG_ADVANCED.accessibility);
  });

  it('exposes meaningful Online Library categories with accurate matching and clean card tags', () => {
    expect(ONLINE_MAP_CATEGORIES.map((c) => c.id)).toEqual([
      'all',
      'duels',
      'teams_2v2',
      'teams_big',
      'massive',
      'survival',
      'rich',
      'navalwar',
    ]);
    expect(matchesOnlineMapCategory({ players: 120, categories: ['large'] }, 'massive')).toBe(true);
    expect(matchesOnlineMapCategory({ players: 120, categories: ['large'] }, 'teams_big')).toBe(false);
    expect(matchesOnlineMapCategory({ players: 8, categories: ['large'] }, 'teams_big')).toBe(true);
    expect(matchesOnlineMapCategory({ players: 4, categories: ['small'] }, 'teams_2v2')).toBe(true);
    expect(matchesOnlineMapCategory({ players: 8, categories: ['missions'] }, 'survival')).toBe(true);
    expect(matchesOnlineMapCategory({ players: 4, categories: ['oil'] }, 'rich')).toBe(true);
    expect(matchesOnlineMapCategory({ players: 8, categories: ['megawealth'] }, 'rich')).toBe(true);
    expect(matchesOnlineMapCategory({ players: 2, categories: ['duels'] }, 'duels')).toBe(true);
    expect(formatOnlineMapCardTags({ players: 120, categories: ['large', 'oil'] }, 'en')).toEqual([
      'Massive',
      'Oil',
    ]);
    expect(formatOnlineMapCardTags({ players: 120, categories: ['large', 'oil'] }, 'de')).toEqual([
      'Groß',
      'Öl',
    ]);
    expect(formatOnlineMapCardTags({ players: 4, categories: ['small'] }, 'en')).toEqual([]);
    expect(RMG_PRESETS.every((p) => p.labelDe.length > 0)).toBe(true);
    expect(RMG_SIZES.every((s) => s.labelDe.length > 0)).toBe(true);
    expect(RMG_TIMES.every((t) => t.labelDe.length > 0)).toBe(true);
    expect(RMG_RESOURCES.every((r) => r.labelDe.length > 0)).toBe(true);
    expect(RMG_ADVANCED_FIELDS.every((f) => f.labelDe.length > 0)).toBe(true);
    expect(ONLINE_MAP_CATEGORIES.every((c) => c.labelDe.length > 0)).toBe(true);
  });

  it('supports all 14 VERA chat translation languages and normalizes legacy config values', () => {
    expect(CHAT_TRANSLATION_LANGUAGES.map((l) => l.tag)).toEqual([
      'en',
      'zh-Hans',
      'zh-Hant',
      'ja',
      'ko',
      'de',
      'fr',
      'es',
      'pt',
      'ru',
      'ar',
      'th',
      'tr',
      'sv',
    ]);
    expect(normalizeTranslateLang('EN')).toBe('en');
    expect(normalizeTranslateLang('中文')).toBe('zh-Hans');
    expect(normalizeTranslateLang('RU')).toBe('ru');
    expect(normalizeTranslateLang('Off')).toBe('Off');
    expect(normalizeTranslateLang('ZH-HANT')).toBe('zh-Hant');
    expect(normalizeTranslateLang('unknown-lang')).toBe('Off');
    expect(translateTargetCode('Off')).toBeNull();
    expect(translateTargetCode('中文')).toBe('zh-Hans');
    expect(translateTargetCode('ja')).toBe('ja');
  });

  it('parses all VERA / WOL chat slash commands and validation notices', () => {
    expect(parseChatCommand('/balance', null)).toEqual({ kind: 'balance' });
    expect(parseChatCommand('/help', null)).toEqual({ kind: 'help' });
    expect(parseChatCommand('/?', null)).toEqual({ kind: 'help' });

    expect(parseChatCommand('/page Kironix ready for 2v2?', null)).toEqual({
      kind: 'page',
      name: 'Kironix',
      text: 'ready for 2v2?',
    });
    expect(parseChatCommand('/w Kironix gl hf', null)).toEqual({
      kind: 'page',
      name: 'Kironix',
      text: 'gl hf',
    });
    expect(parseChatCommand('/msg Kironix swap side?', null)).toEqual({
      kind: 'page',
      name: 'Kironix',
      text: 'swap side?',
    });
    expect(parseChatCommand('/whisper Kironix secret strat', null)).toEqual({
      kind: 'page',
      name: 'Kironix',
      text: 'secret strat',
    });
    expect(parseChatCommand('/w Kironix', null).kind).toBe('notice');
    expect(parseChatCommand('/page Kironix', null).kind).toBe('notice');
    expect(parseChatCommand('/page', null).kind).toBe('notice');

    expect(parseChatCommand('/reply On my way!', 'Kironix')).toEqual({
      kind: 'reply',
      name: 'Kironix',
      text: 'On my way!',
    });
    expect(parseChatCommand('/r gg', 'Kironix')).toEqual({
      kind: 'reply',
      name: 'Kironix',
      text: 'gg',
    });
    expect(parseChatCommand('/R upper works', 'Kironix')).toEqual({
      kind: 'reply',
      name: 'Kironix',
      text: 'upper works',
    });
    const badReply = parseChatCommand('/r hi', null);
    expect(badReply.kind).toBe('notice');
    if (badReply.kind === 'notice') {
      expect(badReply.messageDe.length).toBeGreaterThan(10);
    }
    expect(parseChatCommand('/reply', 'Kironix').kind).toBe('notice');

    expect(parseChatCommand('/locate HaoJun0823', null)).toEqual({
      kind: 'locate',
      name: 'HaoJun0823',
    });
    expect(parseChatCommand('/online NordicTank', null)).toEqual({
      kind: 'locate',
      name: 'NordicTank',
    });
    expect(parseChatCommand('/locate', null).kind).toBe('notice');

    expect(parseChatCommand('/me deploys MCV', null)).toEqual({
      kind: 'emote',
      text: 'deploys MCV',
    });
    expect(parseChatCommand('/emote builds Kirov', null)).toEqual({
      kind: 'emote',
      text: 'builds Kirov',
    });
    expect(parseChatCommand('/me', null).kind).toBe('notice');

    expect(parseChatCommand('gl hf!', null)).toEqual({
      kind: 'say',
      text: 'gl hf!',
    });
  });
});
