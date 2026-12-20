import { request, requests, WorkbenchError } from './api.js';
import { PAGE_SIZE, node, p, heading, button, field, input, submit, placementSelect, time, mono,
  badge, facts, section, waiting, empty, problem, pager, record, records } from './components.js';

export function memoryDetail(context, list, slots) {
  const panel = node('article', { class: 'detail surface stack panel', 'aria-label': 'Memory detail' });
  const split = node('div', { class: 'split' }, list, panel);
  let selection;
  let trigger;

  function updateRows() {
    for (const row of list.querySelectorAll('[data-memory-id]')) {
      if (row.dataset.memoryId === selection?.id && row.dataset.placement === selection.placement) {
        row.setAttribute('aria-current', 'true');
      } else row.removeAttribute('aria-current');
    }
  }

  function select(route, previous) {
    if (previous && route.id === previous.id && route.placement === previous.placement && route.invalid === previous.invalid) return;
    const focused = previous && (route.id || route.invalid);
    selection = route;
    slots.cancel('detail');
    updateRows();
    const open = Boolean(route.id || route.invalid);
    split.classList.toggle('has-detail', open);
    panel.classList.toggle('detail-placeholder', !open);
    if (!open) {
      panel.replaceChildren(empty('No memory selected', 'Choose a record to see its full original, placement and known history.'));
      if (previous?.id || previous?.invalid) {
        const row = trigger?.isConnected ? trigger : [...list.querySelectorAll('[data-memory-id]')]
          .find(el => el.dataset.memoryId === previous.id && el.dataset.placement === previous.placement);
        (row ?? list).focus();
      }
      trigger = undefined;
      return;
    }
    const back = button('← Back to results', context.closeMemory);
    const header = node('div', { class: 'row' }, back);
    const body = node('div', { class: 'stack' });
    panel.replaceChildren(header, body);
    if (focused) back.focus();
    if (route.invalid) {
      body.append(problem(new WorkbenchError('invalid_link')));
      return;
    }
    const load = () => {
      body.replaceChildren(waiting('Loading memory…'));
      slots.run('detail', signal => request(`memories/${route.id}`, { query: { placement: route.placement }, signal }),
        detail => body.replaceChildren(renderMemory(detail)),
        error => body.replaceChildren(problem(error, error.code === 'not_found' ? null : load)));
    };
    load();
  }

  return { split, select, updateRows, open(memory, event) {
    trigger = event.currentTarget;
    context.openMemory(context.route.tab, memory.id, memory.placement);
  } };
}

function renderMemory(detail) {
  const { memory: m, provenance, repository_context: repository } = detail;
  const receipt = node('p', { role: 'status', class: 'small muted' });
  const copy = button('Copy reference', async () => {
    try {
      await navigator.clipboard.writeText(JSON.stringify({ id: m.id, placement: m.placement }));
      receipt.textContent = 'Copied ID and placement only.';
    } catch {
      receipt.textContent = 'Clipboard unavailable. Select and copy the ID and placement below.';
    }
  });
  return node('div', { class: 'stack' },
    node('div', { class: 'row spread' }, badge(m.kind), copy),
    heading(m.topic_key || 'Untitled memory'), receipt,
    facts([['ID', mono(m.id)], ['Placement', mono(m.placement)], ['Created', time(m.created_at)],
      ['Updated', time(m.updated_at)], ['Tags', m.tags || 'None recorded']]),
    section('Full original', p(m.content, 'body-text')),
    section('Source & history',
      provenance ? facts([['Action', provenance.action], ['Source ID', mono(provenance.source_memory_id)],
        ['Source placement', mono(provenance.source_placement)], ['Operation', mono(provenance.operation_id)],
        ['Recorded', time(provenance.created_at)], ['Applicability', provenance.applicability_note]])
        : p('Source, applicability and prior versions: unknown.', 'muted'),
      repository ? node('details', {}, node('summary', {}, 'Recorded repository context'),
        node('pre', { class: 'body-text mono small' }, JSON.stringify(repository, null, 2))) : null,
      provenance ? p('Earlier body versions: unknown.', 'muted small') : null));
}

export function memoryRow(memory, open, preview, rank) {
  const row = record((memory.topic ?? memory.topic_key) || 'Untitled memory',
    node('span', { class: 'row small' }, rank == null ? null : badge(`#${rank}`), badge(memory.kind), mono(memory.placement), mono(memory.id), time(memory.updated_at)),
    event => open(memory, event), preview);
  row.dataset.memoryId = memory.id;
  row.dataset.placement = memory.placement;
  return row;
}

export function memories(context) {
  const { root, state, placements, route } = context;
  const slots = requests();
  state.placement ??= '';
  state.kind ??= '';
  state.offset ??= 0;
  const placement = placementSelect('placement', placements, state.placement, 'All placements');
  const kind = input('kind', state.kind, { placeholder: 'Any kind' });
  const results = node('div', { class: 'stack', 'aria-label': 'Memory results' });
  const form = node('form', { class: 'filters', onsubmit: event => {
    event.preventDefault();
    const newKind = kind.value.trim();
    if (placement.value !== state.placement || newKind !== state.kind) state.offset = 0;
    state.placement = placement.value;
    state.kind = newKind;
    context.clearMemory();
    load();
  } }, field('Placement', placement), field('Kind', kind), submit('Apply filters'));
  const total = placements.reduce((sum, { count }) => sum + count, 0);
  const inventory = node('details', { class: 'small' }, node('summary', {}, `${total} ${total === 1 ? 'memory' : 'memories'} across ${placements.length} placements`),
    placements.length ? node('ul', { class: 'placement-list' }, placements.map(entry => node('li', {}, mono(entry.placement), ` · ${entry.count}`)))
      : p('No placements are recorded.', 'muted'));
  const list = node('section', { class: 'list-side stack', tabindex: '-1', 'aria-label': 'Memory list' },
    node('div', { class: 'panel surface stack' }, node('div', { class: 'stack' }, heading('Inventory'), form, inventory)), results);
  const detail = memoryDetail(context, list, slots);
  root.append(detail.split);
  detail.select(route);
  load();
  return { select: detail.select, dispose: slots.close };

  function load(focus = false) {
    results.replaceChildren(waiting('Loading memories…'));
    slots.run('list', signal => request('memories', { signal, query: { placement: state.placement, kind: state.kind, limit: PAGE_SIZE, offset: state.offset } }), page => {
      const content = page.items.length ? records(page.items.map(m => memoryRow(m, detail.open, m.summary)))
        : node('div', { class: 'surface panel' }, empty('No memories here', state.placement || state.kind ? 'Try another placement or kind.' : 'Save a memory with the CLI to see it here.'));
      results.replaceChildren(content, page.items.length || page.offset ? pager(page, offset => {
        state.offset = offset;
        context.clearMemory();
        load(true);
      }) : document.createTextNode(''));
      detail.updateRows();
      if (focus) (results.querySelector('.record') ?? list).focus();
    }, error => results.replaceChildren(problem(error, load)));
  }
}
