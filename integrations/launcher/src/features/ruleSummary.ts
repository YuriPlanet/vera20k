import { esc, L } from '../state/store';

/** Keep the full summary available while reserving space for the action on narrow panels. */
export function renderRuleSummary(mode: 'sk' | 'room', rules: string[]): string {
  const label = L('More Options', '更多选项', 'Weitere Optionen', 'ตัวเลือกเพิ่มเติม', 'Tùy chọn thêm');
  const summary = rules.join(' · ');
  return `
    <div class="rule-strip">
      <button id="${mode}-more-options-btn" type="button" class="rule-summary"
        aria-label="${esc(summary ? label + ' — ' + summary : label)}" title="${esc(summary || label)}">
        ${rules.length ? `<span data-${mode}-open-more class="rule-first">${esc(rules[0])}</span>` : ''}
        ${rules.length > 1 ? `<span class="rule-count">+${rules.length - 1}</span>` : ''}
        <span class="rule-link">${esc(label)} <span aria-hidden="true">›</span></span>
      </button>
    </div>`;
}
