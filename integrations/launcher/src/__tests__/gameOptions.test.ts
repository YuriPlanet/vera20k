import { beforeEach, describe, expect, it, vi } from 'vitest';
import { gameOptions, type GameOptions } from '../backend/gameOptions';
import { mountGameOptions } from '../features/gameOptions';

vi.mock('../backend/gameOptions', () => ({ gameOptions: vi.fn() }));

const target = { veraBin: '/engine', ra2Dir: '/game', modFolder: 'test mod', lang: 'en' as const };
const call = vi.mocked(gameOptions);
const rules = vi.fn(async () => true);
let host: HTMLElement;
const find = <T extends HTMLElement = HTMLButtonElement>(selector: string) => host.querySelector<T>(selector)!;
const page = (name: string) => find('[data-page="' + name + '"]').click();
const input = (id: string) => find<HTMLInputElement>('#go-' + id);
const change = (id: string, value: string) => {
  const el = input(id);
  el.value = value;
  el.dispatchEvent(new Event(el.type === 'range' ? 'input' : 'change'));
};
const flush = () => new Promise(resolve => setTimeout(resolve, 0));
const initial: GameOptions = {
  version: 1, revision: 'one', rulesChanged: false, installed: true, keyboard: null,
  screens: [{ id: null, fullscreen:false, width: 1024, height: 768, zooms: [
    {value:'0',label:'Auto',original:'Auto (4:3)',sidebar:['100','150']},
    {value:'150',label:'150%',original:'150% (4:3)',sidebar:['100']},
  ] }],
  rows: [
    {id:'Zoom',label:'Zoom',page:'Display',kind:'select',value:'0'},
    {id:'Score',label:'Music',page:'Audio',kind:'range',min:0,max:100,step:10,unit:'%',value:40},
    {id:'FullScreen',label:'Full screen',page:'Display',kind:'toggle',value:false},
    {id:'PerformanceStats',label:'FPS',page:'Display',kind:'live',value:null},
    {id:'ExperimentalMaster',label:'Enable',page:'Experimental',kind:'toggle',value:false},
    {id:'PerFactoryQueues',label:'Queues',page:'Experimental',kind:'toggle',value:true},
    {id:'LeftSupportPowerBar',label:'Left bar',page:'Experimental',kind:'toggle',value:false},
    {id:'LeftSupportPowerNumbers',label:'Numbers',page:'Experimental',kind:'toggle',value:true},
    {id:'Sidebar',label:'Sidebar',page:'Interface',kind:'select',value:'100',choices:[
      {label:'Normal',value:'100'},{label:'Large',value:'150'},
    ]},
  ],
};

async function open(running = false) {
  const game = mountGameOptions(host,{target,running,refreshRules:rules,onSetup:vi.fn()});
  await flush();
  return game;
}

beforeEach(() => {
  document.body.replaceChildren();
  host=document.createElement('div');
  document.body.append(host);
  call.mockReset().mockResolvedValue(initial);
  rules.mockClear();
});

describe('Game Options editor', () => {
  it('can clear a missing co-pilot without a second selection or an automatic edit', async () => {
    const row = {id:'Copilot', label:'Co-pilot', page:'Extensions', kind:'select' as const,
      value:'', choices:[{value:'',label:'Off'}, {value:'Helper.wasm',label:'Helper'}]};
    call.mockResolvedValueOnce({...initial, rows:[...initial.rows, {...row, missingSelection:true}]});
    call.mockResolvedValueOnce({...initial, revision:'two', rows:[...initial.rows, row]});
    const game = await open();
    page('Extensions');
    const select = find<HTMLSelectElement>('#go-Copilot');
    expect(select.selectedOptions[0].disabled).toBe(true);
    expect([...select.options].filter(o => !o.hidden).map(o => o.value)).toEqual(['','Helper.wasm']);
    expect(game.canLeave()).toBe(true);
    change('Copilot','');
    page('Audio');
    page('Extensions');
    expect(input('Copilot').value).toBe('');
    expect(game.canLeave()).toBe(false);
    find('.go-apply').click();
    await flush();
    expect(call).toHaveBeenLastCalledWith(target, {
      revision:'one',changes:{Copilot:''},bindings:[],resetKeys:false,
    });
    expect(find<HTMLSelectElement>('#go-Copilot').selectedOptions[0].disabled).toBe(false);
    expect(game.canLeave()).toBe(true);
  });

  it('does not expose the retired Original AI checkbox from an older engine', async () => {
    call.mockResolvedValueOnce({ ...initial, rows: [
      ...initial.rows,
      { id: 'OriginalAi', label: 'Original AI', page: 'Gameplay', kind: 'toggle', value: true },
      { id: 'BuildingProductionQueue', label: 'Building queue', page: 'Gameplay', kind: 'toggle', value: false },
    ] });
    await open();
    const search = find<HTMLInputElement>('.go-find');
    search.value = 'Original AI';
    search.dispatchEvent(new Event('input'));
    expect(input('OriginalAi')).toBeNull();
    search.value = 'Building queue';
    search.dispatchEvent(new Event('input'));
    expect(input('BuildingProductionQueue')).not.toBeNull();
  });

  it('switches zoom choices between physical window and full-screen sizes', async () => {
    const screen = initial.screens[0];
    call.mockResolvedValueOnce({...initial,screens:[screen,
      {...screen,id:'Panel',fullscreen:true,width:3840,height:2160,zooms:[
        ...screen.zooms,{value:'400',label:'400%',original:'400%',sidebar:['100']},
      ]},
      {...screen,id:'Panel',fullscreen:false,width:2048,height:1536,zooms:[
        ...screen.zooms,{value:'300',label:'300%',original:'300%',sidebar:['100']},
      ]},
    ]});
    await open();
    expect(input('Zoom').textContent).toContain('300%');
    input('FullScreen').click();
    expect(input('Zoom').textContent).toContain('400%');
  });

  it('shares one draft, saves just the edited values and never re-probes for audio or zoom', async () => {
    const game = await open();
    expect(call).toHaveBeenCalledWith(target);
    change('Zoom','150');
    change('Score','60');
    page('Audio');
    expect(input('Score').value).toBe('60');
    expect(find('output').textContent).toBe('60%');
    expect(game.canLeave()).toBe(false);
    page('Interface');
    expect(find<HTMLSelectElement>('#go-Sidebar').options.length).toBe(1);
    find('.go-apply').click();
    await flush();
    expect(call).toHaveBeenLastCalledWith(target, {
      revision:'one',changes:{ Zoom:'150', Score:60 },bindings:[],resetKeys:false,
    });
    expect(rules).not.toHaveBeenCalled();
    expect(game.canLeave()).toBe(true);
  });

  it('keeps disabled ticks and refreshes rules after a gameplay change', async () => {
    await open();
    page('Experimental');
    expect(input('PerFactoryQueues').checked).toBe(true);
    expect(input('PerFactoryQueues').disabled).toBe(true);
    input('ExperimentalMaster').click();
    expect(input('PerFactoryQueues').disabled).toBe(false);
    expect(input('LeftSupportPowerNumbers').disabled).toBe(true);
    input('LeftSupportPowerBar').click();
    expect(input('LeftSupportPowerNumbers').disabled).toBe(false);
    call.mockResolvedValueOnce({...initial,rulesChanged:true});
    find('.go-apply').click();
    await flush();
    expect(rules).toHaveBeenCalledOnce();
  });

  it('re-reads after game exit and preserves unsaved input on write failure', async () => {
    await open(true);
    expect(input('Score').disabled).toBe(true);
    host.dispatchEvent(new Event('engine-exit'));
    await flush();
    expect(call).toHaveBeenCalledTimes(2);
    change('Score','10');
    call.mockRejectedValueOnce('PROFILE_BUSY');
    find('.go-apply').click();
    await flush();
    expect(input('Score').value).toBe('10');
    expect(find('.go-apply').disabled).toBe(false);
    find('.go-footer button').click();
    expect(input('Score').value).toBe('40');
  });

  it('does not retry a stale snapshot or expose runtime actions as preferences', async () => {
    await open();
    page('Display');
    expect(input('PerformanceStats')).toBeNull();
    input('FullScreen').click();
    call.mockRejectedValueOnce('PROFILE_CHANGED');
    find('.go-apply').click();
    await flush();
    expect(find('.go-apply').disabled).toBe(true);
    expect(find('.go-footer button').textContent).toBe('Reload');
  });

  it('loads the keyboard on demand, escapes command names, and stages assignments', async () => {
    await open();
    call.mockResolvedValueOnce({...initial, keyboard:[
      {command:'StopObject',label:'<b>Stop</b>',group:'Orders',help:'Stop',key:83,name:'S',defaultKey:83,defaultName:'S'},
    ]});
    page('Keyboard');
    await flush();
    expect(call).toHaveBeenLastCalledWith(target,{keyboard:true,revision:'one'});
    expect(find('b')).toBeNull();
    const key=find('.go-key');
    key.click();
    key.dispatchEvent(new KeyboardEvent('keydown',{key:'q',keyCode:81}));
    expect(find('.go-key').textContent).toBe('Q');
    call.mockResolvedValueOnce({...initial,revision:'two',keyboard:[
      {command:'StopObject',label:'Stop',group:'Orders',help:'Stop',key:81,name:'Q',defaultKey:83,defaultName:'S'},
    ]});
    find('.go-apply').click();
    await flush();
    expect(call).toHaveBeenLastCalledWith(target,expect.objectContaining({bindings:[
      {command:'StopObject',key:0},{command:'StopObject',key:81},
    ]}));
  });

  it('reserves Space and drops a rejected modifier when the shortcut is corrected', async () => {
    await open();
    const binding = {command:'TypeSelect',label:'Select type',group:'Orders',help:'',key:84,name:'T',defaultKey:84,defaultName:'T'};
    call.mockResolvedValueOnce({...initial,keyboard:[binding]});
    page('Keyboard');
    await flush();
    const press = (key: string, keyCode: number, shiftKey = false) => {
      const button = find('.go-key');
      if (button.getAttribute('aria-pressed') !== 'true') button.click();
      button.dispatchEvent(new KeyboardEvent('keydown',{key,keyCode,shiftKey}));
    };
    press(' ',32);
    expect(find('.go-apply').disabled).toBe(true);
    expect(find('.go-status').textContent).toContain('reserves');
    press('Q',81,true);
    call.mockRejectedValueOnce('That shortcut conflicts with a game modifier');
    find('.go-apply').click();
    await flush();
    press('q',81);
    call.mockResolvedValueOnce({...initial,revision:'two',keyboard:[{...binding,key:81,name:'Q'}]});
    find('.go-apply').click();
    await flush();
    expect(call).toHaveBeenLastCalledWith(target, expect.objectContaining({bindings:[
      {command:'TypeSelect',key:0},{command:'TypeSelect',key:81},
    ]}));
    expect(find('.go-apply').disabled).toBe(true);
  });

  it('explains how to use older engines without a fallback write', async () => {
    call.mockRejectedValueOnce('OPTIONS_UNSUPPORTED');
    await open();
    expect(host.textContent).toContain('Update VERA20k');
    expect(find('.go-apply').disabled).toBe(true);
  });
});
