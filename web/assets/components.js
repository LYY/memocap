export const PAGE_SIZE = 12;

export function node(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value == null) continue;
    if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value);
  }
  for (const child of children.flat()) {
    if (child != null) el.append(child instanceof Node ? child : document.createTextNode(child));
  }
  return el;
}

export const p = (text, cls) => node('p', { class: cls }, text);
export const heading = (text, level = 'h2') => node(level, {}, text);
export const button = (text, click, cls) => node('button', { type: 'button', onclick: click, class: cls }, text);
export const submit = text => node('button', { type: 'submit', class: 'primary' }, text);
export const field = (label, input, wide = false) => node('label', { class: wide ? 'field wide' : 'field' }, label, input);
export const input = (name, value, attrs = {}) => node('input', { name, value, ...attrs });
export const select = (name, choices, value) => {
  const el = node('select', { name }, choices.map(([key, label]) => node('option', { value: key }, label)));
  el.value = value;
  return el;
};
export const waiting = (text = 'Loading…') => node('p', { class: 'notice', role: 'status' }, text);
export const empty = (title, text) => node('div', { class: 'stack' }, heading(title, 'h3'), p(text, 'muted'));

const errors = {
  network_error: ['Local service unreachable', 'Check that memocap web is still running. If it restarted, open its new local address.'],
  invalid_response: ['Unexpected service response', 'Reload the Workbench or check that the local service is still running.'],
  not_initialized: ['Library not initialized', 'Create a library with the memocap CLI, then check again. This page will not initialize it.'],
  upgrade_needed: ['Library upgrade required', 'Back up your library and follow the CLI upgrade instructions. This page will not upgrade it.'],
  future_schema: ['Library needs a newer memocap', 'Open it using a version that supports its schema.'],
  unavailable: ['Library unavailable or access denied', 'Check file permissions and whether another local process is using the library.'],
  corrupt: ['Library could not be read safely', 'Inspect the library with the CLI or recover it from a known good backup.'],
  denied: ['Request denied', 'Open the exact address printed by memocap web and reload the page.'],
  invalid_request: ['Request not accepted', 'Check the values and try again.'],
  invalid_link: ['Invalid memory reference', 'Open a memory from the list using its exact ID and placement.'],
  busy: ['Local service busy', 'Wait for the current operation to finish, then try again.'],
  not_found: ['Memory not found', 'It may have been removed, or this reference has a different placement.'],
  stale: ['Preview no longer valid', 'Check the current counts and request a new preview before confirming.'],
  stale_preview: ['Preview no longer valid', 'Your draft is still here. Check the current comparison and preview again.'],
  target_changed: ['Target changed', 'Your draft is still here. Check the current comparison before previewing again.'],
  target_required: ['Explicit target required', 'A matching fact exists. This proposal cannot save over it automatically.'],
  already_reviewed: ['Proposal already reviewed', 'Another review has finished. Your draft was not saved.'],
  revision_conflict: ['Revision changed or action no longer available', 'Review the current version and choose an action again. Your draft has not been saved.'],
  outcome_unknown: ['Outcome not verified', 'Check the operation again. Do not send another confirmation.'],
  candidate_rejected: ['Proposal not eligible to save', 'The proposed change did not pass capture admission.'],
};

export function problem(error, retry, label = 'Try again') {
  const code = error.code ?? 'unexpected_error';
  const [title, text] = errors[code] ?? (/^(invalid_(host|origin|csrf)|same_origin_required|request_proof_required)$/.test(code)
    ? errors.denied : ['Request failed', 'Check the local service and try again.']);
  return node('div', { class: 'notice error stack' },
    node('div', { role: 'alert' }, heading(title, 'h3'), p(text),
      p(error.operationId ? `${code} · operation ${error.operationId}` : code, 'mono small')),
    retry ? node('div', {}, button(label, retry)) : null);
}

export function facts(entries) {
  return node('dl', { class: 'facts' }, entries.map(([key, value]) => node('div', {},
    node('dt', {}, key), node('dd', {}, value ?? 'Unknown'))));
}

export const section = (title, ...content) => node('section', { class: 'stack section' }, heading(title, 'h3'), content);
export const comparison = (before, after) => node('div', { class: 'comparison stack' },
  section('Before', p(before ?? 'No existing record', 'body-text')),
  section('After', p(after, 'body-text')));

export const operationIdPattern = /^[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}$/;
export const badge = text => node('span', { class: 'badge' }, text);
export const mono = text => node('span', { class: 'mono' }, text);
export const time = value => value ? node('time', { datetime: value, class: 'mono small' },
  /(?:Z|\+00:00)$/.test(value) ? `${value.slice(0, 19).replace('T', ' ')} UTC` : value) : 'Unknown';

export function pager(page, change) {
  const back = button('Previous', () => change(Math.max(0, page.offset - page.limit)));
  const next = button('Next', () => change(page.offset + page.limit));
  back.disabled = page.offset === 0;
  next.disabled = !page.has_more;
  const range = page.items.length ? `${page.offset + 1}–${page.offset + page.items.length}` : '0 on this page';
  return node('div', { class: 'pager row spread', role: 'group', 'aria-label': 'Pagination' },
    node('span', { class: 'small muted', role: 'status' }, `${range}${page.total == null ? '' : ` of ${page.total}`}`),
    node('div', { class: 'row' }, back, next));
}

export function record(title, meta, open, preview) {
  return node('button', { type: 'button', class: 'record', onclick: open },
    node('span', { class: 'record-title' }, title), meta,
    preview && node('span', { class: 'record-preview' }, preview));
}

export const records = rows => node('ul', { class: 'results surface' }, rows.map(row => node('li', {}, row)));

export function table(title, columns, rows) {
  return node('div', { class: 'table-wrap' }, node('table', {}, node('caption', {}, title),
    node('thead', {}, node('tr', {}, columns.map(col => node('th', { scope: 'col' }, col)))),
    node('tbody', {}, rows.map(([first, ...rest]) => node('tr', {}, node('th', { scope: 'row' }, first),
      rest.map(value => node('td', {}, value)))))));
}

export function validPlacement(value) {
  if (typeof value !== 'string') return false;
  if (value === 'universal' || /^repository:[0-9a-f]{64}$/.test(value)) return true;
  if (!/^domain:[a-z0-9][a-z0-9._-]*(?:\/[a-z0-9][a-z0-9._-]*)*$/.test(value)) return false;
  return !['domain:global', 'domain:universal', 'domain:repository'].includes(value);
}

export function memoryHash(tab, id, placement) {
  if (typeof id !== 'string' || !/^[1-9][0-9]{0,18}$/.test(id)
    || (id.length === 19 && id > '9223372036854775807') || !validPlacement(placement)) return null;
  return `#${tab}/${id}/${encodeURIComponent(placement)}`;
}

export function placementSelect(name, placements, value, all) {
  const choices = placements.map(({ placement, count }) => [placement, `${placement} · ${count}`]);
  return select(name, [['', all], ...choices], value);
}

export function utcInputs(range, required = false) {
  return ['from', 'to'].map(key => node('label', { class: 'field utc-field' },
    key === 'from' ? 'From (UTC, inclusive)' : 'To (UTC, exclusive)',
    input(key, range[key] ?? '', { type: 'datetime-local', step: '1', required: required ? '' : null })));
}

export function utcRange(data) {
  const parse = name => {
    const s = data.get(name);
    return s ? new Date(`${s}Z`).toISOString() : undefined;
  };
  const from = parse('from');
  const to = parse('to');
  if (from && to && from >= to) return null;
  return { from, to };
}

export function lastSevenDays() {
  const now = Date.now();
  return { from: new Date(now - 7 * 86400000).toISOString().slice(0, 19), to: new Date(now + 1000).toISOString().slice(0, 19) };
}
