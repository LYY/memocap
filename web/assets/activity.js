import { request, requests, WorkbenchError } from './api.js';
import { PAGE_SIZE, node, p, heading, button, field, input, select, submit, badge, facts, section, time, mono,
  waiting, empty, problem, pager, record, records, table, memoryHash, utcInputs, utcRange, lastSevenDays } from './components.js';

export const phases = [['write', 'Write'], ['recall', 'Recall'], ['injection_prepared', 'Injection prepared'],
  ['injection_observed', 'Injection observed'], ['capture_review', 'Capture review']];
export const label = key => (key ?? 'unknown').replaceAll('_', ' ');
const phaseLabel = key => phases.find(([phase]) => phase === key)?.[1] ?? label(key);
const ids = values => values?.length ? mono(values.join(', ')) : 'None recorded';
const page_id = crypto.randomUUID();

export function activityRows(items, show) {
  return records(items.map(row => {
    const entry = record(`${phaseLabel(row.phase)} · ${label(row.status)}`,
      node('span', { class: 'row small' }, time(row.started_at), mono(row.operation_id)),
      event => show(row, event.currentTarget),
      Object.entries(row.counts).map(([key, count]) => `${label(key)}: ${count}`).join(' · '));
    entry.dataset.phase = row.phase;
    entry.dataset.operationId = row.operation_id;
    return entry;
  }));
}

export function operationDetail(slots, panel, go) {
  let trigger;
  panel.classList.add('detail-placeholder');
  function reset(focus = false) {
    slots.cancel('operation');
    panel.replaceChildren(empty('No operation selected', 'Choose a recorded phase to see its evidence and known references.'));
    panel.parentElement.classList.remove('has-detail');
    panel.classList.add('detail-placeholder');
    if (focus && trigger?.isConnected) trigger.focus();
    trigger = undefined;
  }
  reset();
  return { reset, show(row, source) {
    trigger = source;
    panel.classList.remove('detail-placeholder');
    panel.parentElement.classList.add('has-detail');
    const back = button('← Back to operations', () => reset(true));
    const body = node('div', { class: 'stack' });
    panel.replaceChildren(node('div', {}, back), body);
    if (source) back.focus();
    const load = () => {
      body.replaceChildren(waiting('Loading recorded phase…'));
      slots.run('operation', signal => request(`activity/${encodeURIComponent(row.operation_id)}`,
        { query: { phase: row.phase }, signal }), events => {
        body.replaceChildren(...(events.length ? events.map(event => renderOperation(event, go)) : [
          empty('Operation no longer visible', 'The phase may have expired or been removed. Check the inventory for current records.'),
          node('div', {}, button('Open Memories', () => go('#memories'))),
        ]));
      }, error => body.replaceChildren(problem(error, load)));
    };
    load();
  } };
}

function renderOperation(event, go) {
  const { detail: { phase, metadata: m }, receipt, context } = event;
  const phaseFacts = [];
  const references = [];
  if (phase === 'write') {
    phaseFacts.push(['Action', label(m.action)], ['Recent write IDs', ids(m.memory_ids)], ['Recorded placements', ids(m.placements)]);
    // A transfer stores source then destination, with only the destination ID.
    const placement = ['copy', 'move'].includes(m.action) && m.placements.length === 2 ? m.placements[1]
      : m.placements.length === 1 ? m.placements[0] : null;
    for (const id of m.memory_ids) references.push({ id, placement });
  } else if (phase === 'recall') {
    phaseFacts.push(['Searched placements', ids(m.searched_placements)], ['Matched IDs', ids(m.matched_ids)], ['Returned IDs', ids(m.returned_ids)]);
  } else {
    phaseFacts.push(['Memory IDs', ids(m.injected_ids ?? m.memory_ids)]);
    for (const ref of m.references ?? []) references.push({ id: ref.id, placement: ref.placement });
  }
  const links = references.flatMap(({ id, placement }) => {
    const hash = memoryHash('memories', id, placement);
    return hash ? [node('li', {}, node('a', { href: hash }, `Open current memory ${id} · ${placement}`))] : [];
  });
  return node('article', { class: 'stack' },
    node('div', { class: 'row' }, badge(label(m.status))), heading(phaseLabel(phase)),
    facts([['Operation ID', mono(event.operation_id)], ['Event ID', mono(event.event_id)],
      ['Started', time(event.started_at)], ['Recorded', time(event.recorded_at)], ['Elapsed', `${event.elapsed_ms} ms`],
      ['Origin', label(context.origin)], ['Backend', label(context.backend)], ['Repositories', ids(context.repository_ids)]]),
    section('Recorded result', facts(phaseFacts),
      links.length ? node('ul', { class: 'placement-list' }, links) : p('No exact current-memory reference available.', 'muted'),
      p(phase === 'write' ? 'Readback and earlier versions: unknown. A current record is not proof of its historical contents.'
        : 'Only recorded metadata is shown; unobserved outcomes are unknown.', 'muted')),
    section('Receipt & warnings', receipt ? facts([['Truncated', receipt.truncated ? 'Yes' : 'No'], ['Result limit', receipt.result_limit],
      ['Character budget', receipt.max_chars], ['Warning code', receipt.error_code ?? 'None recorded']])
      : p('Receipt and warnings: unknown.', 'muted'),
      m.status === 'outcome_unknown' ? p('Core outcome is unknown. Verify the current inventory before repeating the operation.', 'notice warning') : null,
      phase === 'write' ? node('div', {}, button('Browse Memories', () => go('#memories'))) : null));
}

export function activity(context) {
  const { root, state, go } = context;
  const slots = requests();
  state.filters ??= {};
  state.dates ??= {};
  state.offset ??= 0;
  const phase = select('phase', [['', 'All phases'], ...phases], state.filters.phase ?? '');
  const status = input('status', state.filters.status ?? '', { placeholder: 'Any status' });
  const operation = input('operation_id', state.filters.operation_id ?? '', { placeholder: 'Exact operation ID', autocomplete: 'off' });
  const repository = input('repository', state.filters.repository ?? '', { placeholder: 'Exact repository ID', autocomplete: 'off' });
  const feedback = node('div', {});
  const form = node('form', { class: 'stack', onsubmit: event => {
    event.preventDefault();
    const values = new FormData(form);
    const range = utcRange(values);
    if (!range) { feedback.replaceChildren(problem(new WorkbenchError('invalid_request'))); return; }
    feedback.replaceChildren();
    state.dates = { from: values.get('from'), to: values.get('to') };
    state.filters = { ...range, phase: phase.value, status: status.value.trim(),
      operation_id: operation.value.trim(), repository: repository.value.trim() };
    state.offset = 0;
    load();
  } }, node('div', { class: 'filters' }, field('Phase', phase), field('Status', status), field('Operation ID', operation), field('Repository', repository)),
  node('details', { open: state.dates.from || state.dates.to ? '' : null }, node('summary', {}, 'UTC time range'),
    node('div', { class: 'filters' }, utcInputs(state.dates))), feedback, node('div', { class: 'row' }, submit('Apply filters')));
  const results = node('div', { class: 'stack', 'aria-label': 'Activity results' });
  const cleanupNotice = node('div');
  const panel = node('article', { class: 'surface detail panel stack', 'aria-label': 'Operation detail' });
  root.append(node('div', { class: 'surface panel stack' },
    node('div', { class: 'row spread' }, heading('Recorded activity'), button('Preview cleanup…', () => cleanup.show())), form),
  cleanupNotice, node('div', { class: 'split' }, node('section', { class: 'list-side stack', 'aria-label': 'Operation list' }, results), panel));
  const detail = operationDetail(slots, panel, go);
  const cleanup = cleanupDialog(root, slots, publishCleanup, load);
  renderCleanup();
  load();
  return { dispose() { cleanup.dispose(); slots.close(); } };

  function publishCleanup(message, kind = '', verify = false) {
    state.cleanupNotice = { message, kind, verify };
    renderCleanup();
  }

  function renderCleanup() {
    if (!state.cleanupNotice) return;
    const { message, kind, verify } = state.cleanupNotice;
    cleanupNotice.replaceChildren(node('div', { class: `notice stack ${kind}`, role: 'status' }, p(message), verify ?
      node('div', { class: 'row' }, button('Refresh activity for verification', () => load()), button('Check Analytics', () => go('#analytics'))) : null));
  }

  function load(focus = false) {
    detail.reset();
    results.replaceChildren(waiting('Loading activity…'));
    slots.run('activity', signal => request('activity', { signal, query: { ...state.filters, limit: PAGE_SIZE, offset: state.offset } }), page => {
      const coverage = p(`Visible activity only · ${page.total} in this view. ${page.coverage.notes.map(label).join(' · ')}`, 'small muted');
      results.replaceChildren(coverage, page.items.length ? activityRows(page.items, detail.show) :
        node('div', { class: 'surface panel' }, empty('No activity found', 'Change the filters or run a local operation. Older reads may not be visible.')),
      page.total || page.offset ? pager(page, offset => { state.offset = offset; load(true); }) : null);
      if (focus) results.querySelector('.record')?.focus();
    }, error => results.replaceChildren(problem(error, load)));
  }
}

function cleanupDialog(root, slots, publish, refresh) {
  const dialog = node('dialog', { class: 'dialog surface', 'aria-labelledby': 'cleanup-title' });
  const content = node('div', { class: 'stack' });
  const title = node('h2', { id: 'cleanup-title', tabindex: '-1' }, 'Activity cleanup');
  dialog.append(node('div', { class: 'stack' }, title, content));
  root.append(dialog);
  let pending, busy, expiry, range;

  const close = () => { clearTimeout(expiry); pending = undefined; dialog.close(); };
  dialog.addEventListener('cancel', event => { event.preventDefault(); if (!busy) cancel(); });

  function cancel() {
    if (busy) return;
    const id = pending?.preview_id;
    close();
    if (id) slots.run('cleanup-cancel', signal => request('activity/cleanup/cancel', { body: { page_id, preview_id: id }, signal }),
      () => publish('Preview canceled. No activity was deleted.'),
      error => publish(`Nothing was confirmed. The preview may remain until expiry (${error.code}).`, 'warning'));
  }

  function edit(error) {
    const feedback = node('div', {}, error ? problem(error) : null);
    const form = node('form', { class: 'stack', onsubmit: event => {
      event.preventDefault();
      const data = new FormData(form);
      const window = utcRange(data);
      range = { from: data.get('from'), to: data.get('to') };
      if (!window) { feedback.replaceChildren(problem(new WorkbenchError('invalid_request'))); return; }
      busy = true;
      content.replaceChildren(waiting('Checking cleanup impact…'));
      slots.run('cleanup', signal => request('activity/cleanup/preview', { signal, body: { ...window, page_id } }), preview => {
        busy = false;
        pending = preview;
        showPreview();
      }, error => { busy = false; edit(error); });
    } }, p('Deletes activity records only, never memories. Nothing is deleted by previewing.'),
    node('div', { class: 'filters' }, utcInputs(range, true)), feedback,
    node('div', { class: 'row' }, submit('Preview range'), button('Cancel', cancel)));
    content.replaceChildren(form);
    content.querySelector('input').focus();
  }

  function invalidate(error) {
    pending = undefined;
    clearTimeout(expiry);
    refresh();
    edit(error);
  }

  function showPreview() {
    const preview = pending;
    const expires = Date.parse(preview.expires_at) - Date.now();
    const confirm = button('Confirm deletion', () => confirmPreview(preview), 'danger');
    confirm.disabled = preview.count === 0;
    const { aggregate_before: before, aggregate_after: after } = preview;
    const phasesChanged = phases.flatMap(([key, title]) => before.per_phase[key] || after.per_phase[key] ? [[title,
      phaseCount(before, key), phaseCount(after, key)]] : []);
    const metricsChanged = Object.entries(before.metrics).flatMap(([key, m]) => {
      const next = after.metrics[key];
      return m.numerator !== next.numerator || m.denominator !== next.denominator || m.unknown_count !== next.unknown_count
        ? [[label(key), fraction(m), fraction(next)]] : [];
    });
    content.replaceChildren(p('Deletion is permanent for the selected activity records.', 'notice warning'), facts([
      ['From UTC (inclusive)', time(preview.from)], ['To UTC (exclusive)', time(preview.to)],
      ['Physical rows to delete', preview.count], ['Visible rows affected', preview.visible_count],
      ['Projected physical rows remaining', preview.remaining], ['Preview expires', time(preview.expires_at)],
    ]), table('Projected visible statistics', ['Category / phase', 'Before', 'After'], [
      ['Reads', before.per_category.read.count, after.per_category.read.count], ['Writes', before.per_category.write.count, after.per_category.write.count], ...phasesChanged]),
    metricsChanged.length ? table('Affected metric fractions', ['Metric', 'Before', 'After'], metricsChanged) : null,
    node('div', { class: 'row' }, button('Cancel preview', cancel), confirm));
    title.focus({ preventScroll: true });
    dialog.scrollTop = 0;
    expiry = setTimeout(() => invalidate(new WorkbenchError('stale')), Math.max(0, expires));
  }

  function confirmPreview(preview) {
    if (busy || pending !== preview) return;
    if (Date.now() >= Date.parse(preview.expires_at)) { invalidate(new WorkbenchError('stale')); return; }
    busy = true;
    clearTimeout(expiry);
    content.replaceChildren(waiting('Confirming once and checking remaining rows…'));
    const { preview_id, from, to } = preview;
    slots.run('cleanup', signal => request('activity/cleanup/confirm', { signal, body: { page_id, preview_id, from, to, confirmation: true } }), result => {
      busy = false;
      close();
      if (result.readback_unknown) publish(`Deleted ${result.deleted} activity rows; actual remaining count is unknown. Verify before further cleanup.`, 'warning', true);
      else publish(`Deleted ${result.deleted} activity rows. Readback: ${result.readback_count} physical rows remain.`);
      refresh();
    }, error => {
      busy = false;
      if (error.code === 'stale') { invalidate(error); return; }
      close();
      publish(`Cleanup could not be verified (${error.code}${error.operationId ? ` · operation ${error.operationId}` : ''}). Check Activity or Analytics before any further cleanup; confirmation was not retried.`, 'warning', true);
      refresh();
    });
  }

  return { show() { range = lastSevenDays(); dialog.showModal(); edit(); }, dispose() { clearTimeout(expiry); } };
}

const phaseCount = (aggregate, key) => Object.values(aggregate.per_phase[key] ?? {}).reduce((sum, n) => sum + n, 0);
const fraction = m => `${m.numerator}/${m.denominator} · ${m.unknown_count} unknown`;
