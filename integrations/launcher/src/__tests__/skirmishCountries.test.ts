import { describe, expect, it, vi } from 'vitest';
import { countryForSkirmishLaunch, skirmishSidePools } from '../features/skirmishCountries';
import { I18N } from '../i18n/translations';

describe('Skirmish country pools', () => {
  const pools = skirmishSidePools([
    { index: 8, name: 'A', label: 'A', side: 0, selectable: true },
    { index: 2, name: 'B', label: 'B', side: 1, selectable: true },
    { index: 4, name: 'C', label: 'C', side: 1, selectable: false },
    { index: -1, name: 'Bad', label: 'Bad', side: 0, selectable: true },
    { index: 9, name: 'D', label: 'D', side: 2, selectable: true },
    { index: 7, name: 'E', label: 'E', side: null, selectable: true },
    { index: 1, name: 'F', label: 'F', side: 0, selectable: true },
    { index: 0, name: 'G', label: 'G', side: 1, selectable: true },
  ]);

  it('can draw either end of each selectable side, including country zero', () => {
    expect(pools.map(p => p.indices)).toEqual([[8, 1], [2, 0]]);
    expect(countryForSkirmishLaunch(-2, pools, () => 0)).toBe(8);
    expect(countryForSkirmishLaunch(-2, pools, () => 0.999)).toBe(1);
    expect(countryForSkirmishLaunch(-3, pools, () => 0)).toBe(2);
    expect(countryForSkirmishLaunch(-3, pools, () => 0.999)).toBe(0);
  });

  it('leaves explicit countries and plain Random alone and never guesses a missing side', () => {
    const draw = vi.fn(() => 0);
    for (const choice of [-1, 0, 7, 9]) {
      expect(countryForSkirmishLaunch(choice, pools, draw)).toBe(choice);
    }
    expect(countryForSkirmishLaunch(-2, skirmishSidePools(), draw)).toBeNull();
    expect(draw).not.toHaveBeenCalled();
  });

  it('has a label for each choice and a recovery message in every language', () => {
    for (const { countries } of Object.values(I18N)) {
      expect(countries.RandomAllies?.trim()).toBeTruthy();
      expect(countries.RandomSoviets?.trim()).toBeTruthy();
      expect(countries.RandomAllies).not.toBe(countries.RandomSoviets);
      expect(countries.RandomSideUnavailable?.trim()).toBeTruthy();
    }
  });
});
