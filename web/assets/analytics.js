import { request, requests, WorkbenchError } from './api.js';
import { PAGE_SIZE, node, p, heading, button, field, select, submit, time, waiting, empty,
  problem, pager, table, utcInputs, utcRange, lastSevenDays } from './components.js';
import { activityRows, operationDetail, phases, label } from './activity.js';

const roles = [['numerator', 'Numerator'], ['denominator', 'Denominator'], ['unknown', 'Unknown']];
const metrics = [['recall_success', 'Recall success'], ['recall_empty', 'Empty recalls'],
  ['recall_truncated', 'Truncated recalls'], ['recall_failed', 'Failed recalls'], ['recall_skipped', 'Skipped recalls'],
  ['write_inserted', 'Inserted writes'], ['write_updated', 'Updated writes'], ['write_deleted', 'Deleted writes'],
  ['write_failed', 'Failed writes'], ['write_rejected', 'Rejected writes'], ['write_outcome_unknown', 'Unknown write outcome']];
const percent = n => n == null ? '—' : new Intl.NumberFormat('en', { style: 'percent', maximumFractionDigits: 1 }).format(n);
const latencyNames = [['recall', 'Recall latency'], ['write', 'Write latency']];
const observedTime = ms => {
  if (ms == null) return 'Unknown';
  const iso = new Date(ms).toISOString();
  return node('time', { datetime: iso, class: 'mono small' }, iso.replace('T', ' ').replace('Z', ' UTC'));
};

export function analytics(context) {
  const { root, state, go } = context;
  const slots = requests();
  state.dates ??= lastSevenDays();
  let snapshot, chosen;
  const alerts = node('div', { role: 'status' });
  const body = node('div', { class: 'stack' });
  const drill = node('section', { class: 'surface panel stack', 'aria-label': 'Metric drilldown', hidden: '' });
  const drillTitle = node('h2', { tabindex: '-1' });
  const drillResults = node('div', { class: 'stack' });
  const role = select('role', roles, 'numerator');
  const detailPanel = node('article', { class: 'detail surface panel stack', 'aria-label': 'Operation detail' });
  drill.append(drillTitle, node('div', { class: 'filters' }, field('Population role', role), button('Close drilldown', () => reset(true))),
    node('div', { class: 'split' }, node('div', { class: 'list-side' }, drillResults), detailPanel));
  const detail = operationDetail(slots, detailPanel, go);
  role.addEventListener('change', () => loadDrill(0));

  function filterForm() {
    const form = node('form', { class: 'filters', onsubmit: event => {
      event.preventDefault();
      const values = new FormData(form);
      const range = utcRange(values);
      if (!range) { alerts.replaceChildren(problem(new WorkbenchError('invalid_request'))); return; }
      state.dates = { from: range.from.slice(0, 19), to: range.to.slice(0, 19) };
      load();
    } }, utcInputs(state.dates, true), submit('Apply window'), button('Last 7 days', () => {
      state.dates = lastSevenDays();
      form.elements.from.value = state.dates.from;
      form.elements.to.value = state.dates.to;
      load();
    }));
    return form;
  }
  root.append(node('div', { class: 'surface panel stack' }, heading('Observation window'), filterForm()), alerts, body, drill);
  load();
  return { dispose: slots.close };

  function reset(focus = false) {
    const trigger = chosen?.trigger;
    chosen = undefined;
    slots.cancel('drill');
    detail.reset();
    drill.hidden = true;
    drillResults.replaceChildren();
    if (focus) trigger?.focus();
  }

  function load(changed = false) {
    reset();
    snapshot = undefined;
    alerts.replaceChildren(...(changed ? [p('Snapshot changed. The old drilldown was closed; refreshing the counts.', 'notice warning')] : []));
    body.replaceChildren(waiting('Loading analytics…'));
    const { from, to } = state.dates;
    slots.run('analytics', signal => request('analytics', { signal, query: { from: `${from}Z`, to: `${to}Z` } }), data => {
      snapshot = data.snapshot;
      body.replaceChildren(aggregateView(data));
      if (changed) {
        alerts.replaceChildren(p('Snapshot changed. Counts refreshed. Select a metric to open a new drilldown.', 'notice warning'));
        body.querySelector('h2').focus();
      }
    }, error => body.replaceChildren(problem(error, () => load(changed))));
  }

  function open(metric, name, initialRole, trigger) {
    chosen = { metric, name, trigger };
    role.value = initialRole;
    drill.hidden = false;
    drillTitle.textContent = `${name} · drilldown`;
    drillTitle.focus();
    loadDrill(0);
  }

  function loadDrill(offset) {
    detail.reset();
    drillResults.replaceChildren(waiting('Loading matching operations…'));
    const { from, to, as_of, revision } = snapshot;
    slots.run('drill', signal => request('activity', { signal, query: { from, to, as_of, revision,
      metric: chosen.metric, role: role.value, limit: PAGE_SIZE, offset } }), page => {
      drillResults.replaceChildren(...(page.items.length ? [activityRows(page.items, detail.show), pager(page, loadDrill)] :
        [empty('No operations in this role', 'Choose another population role or metric.')]));
    }, error => {
      if (error.code === 'snapshot_changed') load(true);
      else drillResults.replaceChildren(problem(error, () => loadDrill(offset)));
    });
  }

  function aggregateView(data) {
    const { read, write } = data.per_category;
    const stat = (title, value) => node('div', { class: 'surface stat' }, node('strong', {}, value), p(title, 'small muted'));
    const entries = metrics.map(([key, name]) => [key, name, data.metrics[key]]);
    const chart = node('figure', { class: 'stack' }, node('figcaption', {}, 'Observed share · known samples only'),
      node('div', { class: 'chart' }, entries.filter(([key]) => ['recall_success', 'recall_empty', 'recall_truncated', 'write_failed'].includes(key))
        .map(([key, name, m]) => {
          const pick = button(name, event => open(key, name, 'numerator', event.currentTarget));
          return node('div', { class: 'chart-row' }, pick, m.value == null ? p(m.denominator ? 'Rate not provided' : 'No known sample', 'small muted') :
            node('meter', { min: 0, max: 1, value: m.value, 'aria-label': name }), p(percent(m.value), 'mono small'));
        })));
    const fractions = table('Metric populations', ['Metric', 'Yes / known', 'Observed', 'Coverage', 'Unknown'],
      entries.map(([key, name, m]) => [button(name, event => open(key, name, 'numerator', event.currentTarget), 'table-button'),
        `${m.numerator} / ${m.denominator}`, percent(m.value), `${m.denominator} / ${m.eligible_count} · ${percent(m.coverage)}`, m.unknown_count]));
    const latencies = table('Latency (milliseconds)', ['Metric', 'N', 'P50', 'P95'], latencyNames.map(([key, name]) => {
      const m = data.latency[key];
      return [button(name, event => open(`${key}_latency`, name, 'denominator', event.currentTarget), 'table-button'), m.n,
        m.p50_ms ?? '—', m.p95_ms ?? '—'];
    }));
    const phaseRows = phases.flatMap(([key, name]) => {
      const statuses = Object.entries(data.per_phase[key] ?? {}).sort(([a], [b]) => a.localeCompare(b));
      return statuses.length ? statuses.map(([status, n]) => [name, label(status), n]) : [[name, 'No observed rows', 0]];
    });
    const coverage = table('Observed coverage by category', ['Category', 'Phase rows', 'Earliest (UTC)', 'Latest (UTC)'],
      [['Reads', read], ['Writes', write]].map(([name, category]) =>
        [name, category.count, observedTime(category.min_ms), observedTime(category.max_ms)]));
    return node('div', { class: 'stack' },
      node('div', { class: 'stats' }, stat('Visible phase rows', read.count + write.count), stat('Read-category events', read.count), stat('Write-category events', write.count)),
      node('section', { class: 'surface panel stack' }, node('h2', { tabindex: '-1' }, 'Outcomes'),
        p('Coverage is known samples divided by eligible samples. A dash means the rate is unavailable, not 0%.', 'small muted'),
        read.count + write.count === 0 ? empty('No activity in this window', 'Change the UTC range or run a local operation.') : null,
        chart, fractions),
      node('section', { class: 'surface panel stack' }, latencies, table('Recorded phases', ['Phase', 'Status', 'Count'], phaseRows),
        coverage, p('Earliest and latest visible rows; gaps between them may be unobserved.', 'small muted'),
        node('p', { class: 'small muted' }, 'As of ', time(data.snapshot.as_of), `. ${data.coverage.notes.map(label).join(' · ')}`)));
  }
}
