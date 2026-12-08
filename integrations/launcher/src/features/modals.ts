function esc(s: string): string {
  return String(s)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

export interface TextPromptOptions {
  title: string;
  label: string;
  placeholder?: string;
  initialValue?: string;
  maxLength?: number;
  confirmLabel: string;
  cancelLabel: string;
  openModal: (html: string) => HTMLElement;
  closeModal: () => void;
  onSubmit: (value: string) => void | Promise<void>;
}

export function openTextPromptModal(opts: TextPromptOptions): void {
  const root = opts.openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,460px)] max-h-[88vh] flex flex-col overflow-hidden">
      <div class="shrink-0 px-5 py-3.5 border-b border-[#52a0f2]/30 bg-[#08162c]/85 flex items-center justify-between">
        <h2 class="font-bold text-sm uppercase tracking-wider text-white">${esc(opts.title)}</h2>
        <button id="tp-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <form id="tp-form" class="p-5 space-y-4 text-xs overflow-y-auto min-h-0">
        <label class="block space-y-1.5">
          <span class="text-[#94bce6]">${esc(opts.label)}</span>
          <input id="tp-input" type="text" autofocus maxlength="${opts.maxLength ?? 80}" value="${esc(opts.initialValue || '')}" placeholder="${esc(opts.placeholder || '')}" class="sc-input w-full h-9 px-3 rounded-[2px] text-sm text-white" />
        </label>
        <div class="flex justify-end gap-2 pt-2 border-t border-[#52a0f2]/25">
          <button type="button" id="tp-cancel" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(opts.cancelLabel)}</button>
          <button type="submit" class="btn-cobalt h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer">${esc(opts.confirmLabel)}</button>
        </div>
      </form>
    </div>
  `);

  const inp = root.querySelector('#tp-input') as HTMLInputElement;
  inp?.focus();
  inp?.select();
  root.querySelector('#tp-close')?.addEventListener('click', opts.closeModal);
  root.querySelector('#tp-cancel')?.addEventListener('click', opts.closeModal);
  root.querySelector('#tp-form')?.addEventListener('submit', (e) => {
    e.preventDefault();
    const val = inp.value.trim();
    if (!val) return;
    opts.closeModal();
    void opts.onSubmit(val);
  });
}

export interface ConfirmModalOptions {
  title: string;
  message: string;
  detail?: string;
  confirmLabel: string;
  cancelLabel: string;
  danger?: boolean;
  openModal: (html: string) => HTMLElement;
  closeModal: () => void;
  onConfirm: () => void | Promise<void>;
}

export function openConfirmModal(opts: ConfirmModalOptions): void {
  const root = opts.openModal(`
    <div class="glass-modal rounded-[4px] w-[min(94vw,460px)] max-h-[88vh] flex flex-col overflow-hidden">
      <div class="shrink-0 px-5 py-3.5 border-b ${opts.danger ? 'border-[#f87171]/35 bg-[#1a0a10]/85' : 'border-[#52a0f2]/30 bg-[#08162c]/85'} flex items-center justify-between">
        <h2 class="font-bold text-sm uppercase tracking-wider ${opts.danger ? 'text-[#fecaca]' : 'text-white'}">${esc(opts.title)}</h2>
        <button id="cm-close" class="text-[#82a8d4] hover:text-white cursor-pointer">✕</button>
      </div>
      <div class="p-5 space-y-3.5 text-xs overflow-y-auto min-h-0">
        <p class="text-[#d4ebff] leading-relaxed">${esc(opts.message)}</p>
        ${opts.detail ? `<div class="recessed-panel rounded-[2px] px-3 py-2 font-mono text-[11px] text-[#9ec4ea] break-all">${esc(opts.detail)}</div>` : ''}
        <div class="flex justify-end gap-2 pt-2 border-t border-[#52a0f2]/25">
          <button id="cm-cancel" class="btn-steel h-8 px-4 rounded-[2px] uppercase cursor-pointer">${esc(opts.cancelLabel)}</button>
          <button id="cm-confirm" class="${opts.danger ? 'bg-[#7f1d1d] hover:bg-[#991b1b] border border-[#f87171]/60 text-white' : 'btn-cobalt'} h-8 px-5 rounded-[2px] font-bold uppercase cursor-pointer">${esc(opts.confirmLabel)}</button>
        </div>
      </div>
    </div>
  `);

  root.querySelector('#cm-close')?.addEventListener('click', opts.closeModal);
  root.querySelector('#cm-cancel')?.addEventListener('click', opts.closeModal);
  root.querySelector('#cm-confirm')?.addEventListener('click', () => {
    opts.closeModal();
    void opts.onConfirm();
  });
}
