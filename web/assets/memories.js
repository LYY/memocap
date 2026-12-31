import { request, requests, WorkbenchError, confirmOperation, pendingOperation, checkOperation } from './api.js';
import { PAGE_SIZE, node, p, heading, button, field, input, submit, placementSelect, time, mono, select,
  badge, facts, section, waiting, empty, problem, pager, record, records, comparison } from './components.js';

const lifecycle = [['active', 'Active'], ['needs_review', 'Needs review'], ['superseded', 'Superseded'],
  ['invalid', 'Invalid'], ['archived', 'Archived']];
const stateLabel = key => lifecycle.find(([value]) => value === key)?.[1] ?? key;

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
    slots.cancel('history');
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
      const query = { placement: route.placement, state: context.state.lifecycle };
      const detailPath = `memories/${route.id}`;
      slots.run('detail', async signal => {
        try { return await request(detailPath, { query, signal }); }
        catch (error) {
          if (route.tab !== 'memories' || error.code !== 'not_found') throw error;
          const history = await request(`${detailPath}/history`, { query: { placement: route.placement, limit: 1 }, signal });
          return request(detailPath, { query: { ...query, state: history.current.state }, signal });
        }
      },
        detail => {
          const original = node('div', {}, renderMemory(detail));
          body.replaceChildren(original);
          if (route.tab === 'memories') body.append(revisionPanel(context, route, slots, () => body.isConnected, status => {
            context.revisionSaved(status);
            slots.run('detail', signal => request(detailPath, { query: { ...query, state: status }, signal }),
              updated => original.replaceChildren(renderMemory(updated)), error => original.replaceChildren(problem(error, load)));
          }));
        },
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
    node('div', { class: 'row spread' }, node('div', { class: 'row' }, badge(m.kind), badge(stateLabel(detail.state))), copy),
    heading(m.topic_key || 'Untitled memory'), receipt,
    facts([['ID', mono(m.id)], ['Placement', mono(m.placement)], ['Created', time(m.created_at)],
      ['Updated', time(m.updated_at)], ['Tags', m.tags || 'None recorded']]),
    section('Full original', p(m.content, 'body-text')),
    section('Recorded source',
      provenance ? facts([['Action', provenance.action], ['Source ID', mono(provenance.source_memory_id)],
        ['Source placement', mono(provenance.source_placement)], ['Operation', mono(provenance.operation_id)],
        ['Recorded', time(provenance.created_at)], ['Applicability', provenance.applicability_note]])
        : p('No transfer provenance recorded.', 'muted'),
      repository ? node('details', {}, node('summary', {}, 'Recorded repository context'),
        node('pre', { class: 'body-text mono small' }, JSON.stringify(repository, null, 2))) : null));
}

function revisionPanel(context, route, slots, isCurrent, refreshOriginal) {
  const path = `memories/${route.id}/revise`;
  const key = `${route.placement}/${route.id}`;
  context.state.revisionDrafts ??= new Map();
  const drafts = context.state.revisionDrafts;
  const panel = section('Revision history');
  const notices = node('div', { class: 'stack' });
  const versions = node('div', { class: 'stack' });
  const controls = node('div', { class: 'stack' });
  panel.append(notices, versions, controls);
  let shown, historical;
  load();
  return panel;

  function load(offset = 0, failure, message) {
    notices.replaceChildren(waiting('Loading revisions…'));
    versions.replaceChildren();
    controls.replaceChildren();
    slots.run('history', signal => request(`memories/${route.id}/history`, { signal, query: { placement: route.placement, limit: PAGE_SIZE, offset } }), data => {
      shown = data.current;
      historical = data.items.find(item => item.revision === historical?.revision) ?? data.items[0];
      renderVersions(data);
      renderActions();
      notices.replaceChildren(...(failure ? [problem(failure)] : message ? [waiting(message)] : []));
    }, error => { notices.replaceChildren(problem(error, () => load(offset))); controls.replaceChildren(); });
  }

  function renderVersions(data) {
    const selector = select('history_revision', data.items.map(item => [item.revision, `Revision ${item.revision} · ${stateLabel(item.state)}`]), historical?.revision);
    const diff = node('div', { class: 'stack' });
    const renderDiff = () => {
      diff.replaceChildren(node('div', { class: 'stack' }, facts([['Current revision', mono(shown.revision)], ['Current state', stateLabel(shown.state)],
        ['Source', shown.origin], ['Applicability', shown.applicability], ['Verified', time(shown.verified_at)],
        ['Replacement', shown.replacement ? mono(shown.replacement) : 'None']]),
      historical && historical.revision !== shown.revision ? comparison(historical.content, shown.content) : null,
      historical?.evidence ? section('Recorded evidence (text only)', p(historical.evidence, 'body-text')) : null));
    };
    selector.addEventListener('change', () => {
      historical = data.items.find(item => item.revision === selector.value);
      renderDiff();
      renderActions();
    });
    versions.replaceChildren(field('Compare revision', selector), diff, pager(data, offset => load(offset)));
    renderDiff();
  }

  function renderActions() {
    if (pendingOperation(path)) {
      controls.replaceChildren(waiting(`Unverified operation ${pendingOperation(path)}.`), button('Check operation result', () => send()));
      return;
    }
    const options = [];
    if (shown.state === 'active') options.push(['edit', 'Edit body'], ['supersede', 'Supersede']);
    if (shown.state === 'needs_review') options.push(['verify', 'Verify']);
    if (shown.state !== 'superseded') {
      if (shown.state !== 'needs_review') options.push(['mark-review', 'Mark for review']);
      if (shown.state !== 'invalid') options.push(['invalidate', 'Invalidate']);
      if (shown.state !== 'archived') options.push(['archive', 'Archive']);
    }
    if (historical && BigInt(historical.revision) < BigInt(shown.revision)) options.push(['restore', `Restore revision ${historical.revision}`]);
    const draft = drafts.get(key) ?? { action: options[0]?.[0], content: shown.content, reason: '', evidence: '', target: '', targetRevision: '' };
    drafts.set(key, draft);
    if (!options.some(([action]) => action === draft.action)) draft.action = options[0]?.[0];
    if (!draft.action) { controls.replaceChildren(p('No lifecycle action available for this version.', 'muted')); return; }
    const action = select('revision_action', options, draft.action);
    action.addEventListener('change', () => { draft.action = action.value; renderActions(); controls.querySelector('select').focus(); });
    const keep = (el, property) => { el.addEventListener('input', () => { draft[property] = el.value; }); return el; };
    const reason = keep(input('revision_reason', draft.reason, { required: '' }), 'reason');
    const body = keep(node('textarea', { name: 'revision_body', rows: '5', required: '' }, draft.content), 'content');
    const evidence = keep(node('textarea', { name: 'revision_evidence', rows: '3', required: '' }, draft.evidence), 'evidence');
    const target = keep(input('target_memory_id', draft.action === 'verify' ? shown.replacement : draft.target,
      { required: '', pattern: '[1-9][0-9]*', readonly: draft.action === 'verify' ? '' : null }), 'target');
    const targetRevision = keep(input('target_revision', draft.targetRevision, { required: '', pattern: '[1-9][0-9]*' }), 'targetRevision');
    const needsTarget = draft.action === 'supersede' || (draft.action === 'verify' && shown.replacement);
    const form = node('form', { class: 'stack', onsubmit: event => {
      event.preventDefault();
      const change = { placement: route.placement, expected_revision: shown.revision, expected_hash: shown.content_hash,
        action: action.value, reason: reason.value };
      if (change.action === 'edit') change.content = body.value;
      if (change.action === 'verify') change.evidence = evidence.value;
      if (needsTarget) Object.assign(change, { target_memory_id: target.value, target_revision: targetRevision.value });
      if (change.action === 'restore') change.restore_revision = historical.revision;
      preview(change, action.selectedOptions[0].textContent);
    } }, field('Action', action), field('Reason', reason), draft.action === 'edit' ? field('Complete replacement body', body, true) : null,
    draft.action === 'verify' ? field('Verification evidence', evidence, true) : null,
    needsTarget ? node('div', { class: 'filters' }, field('Replacement memory ID', target), field('Replacement revision', targetRevision)) : null,
    node('div', { class: 'row' }, submit('Preview revision')));
    controls.replaceChildren(section('Revise this memory', form));
  }

  function preview(change, label) {
    const cancel = button('Cancel revision preview', () => { renderActions(); controls.querySelector('button')?.focus(); });
    controls.replaceChildren(section('Confirm revision', facts([['Action', label], ['Placement', mono(change.placement)],
      ['Expected revision', mono(change.expected_revision)], ['Reason', change.reason], ['Verification evidence', change.evidence],
      ['Replacement', change.target_memory_id ? mono(`${change.target_memory_id} · revision ${change.target_revision}`) : shown.replacement ?? 'None']]),
    change.action === 'restore' ? p('The restored version needs review. Any active replacement remains active.', 'notice') : null,
    change.content || change.restore_revision ? comparison(shown.content, change.content ?? historical.content) : null,
    node('div', { class: 'row' }, cancel, button('Confirm revision', () => send(change), 'primary'))));
    cancel.focus();
  }

  async function send(change) {
    controls.replaceChildren(waiting('Checking saved revision…'));
    try {
      const result = pendingOperation(path) ? await checkOperation(path) : await confirmOperation(path, change);
      drafts.delete(key);
      if (!isCurrent()) return;
      refreshOriginal(result.revision.state);
      load(0, null, `Revision ${result.revision.revision} saved and verified.`);
    } catch (error) {
      if (!isCurrent()) return;
      if (error.code === 'revision_conflict') load(0, error);
      else { notices.replaceChildren(problem(error)); renderActions(); }
    }
  }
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
  state.lifecycle ??= 'active';
  state.offset ??= 0;
  const placement = placementSelect('placement', placements, state.placement, 'All placements');
  const kind = input('kind', state.kind, { placeholder: 'Any kind' });
  const memoryState = select('state', lifecycle, state.lifecycle);
  const results = node('div', { class: 'stack', 'aria-label': 'Memory results' });
  const form = node('form', { class: 'filters', onsubmit: event => {
    event.preventDefault();
    const newKind = kind.value.trim();
    if (placement.value !== state.placement || newKind !== state.kind || memoryState.value !== state.lifecycle) state.offset = 0;
    state.placement = placement.value;
    state.kind = newKind;
    state.lifecycle = memoryState.value;
    context.clearMemory();
    load();
  } }, field('Placement', placement), field('Kind', kind), field('Memory state', memoryState), submit('Apply filters'));
  const total = placements.reduce((sum, { count }) => sum + count, 0);
  const inventory = node('details', { class: 'small' }, node('summary', {}, `${total} ${total === 1 ? 'memory' : 'memories'} across ${placements.length} placements`),
    placements.length ? node('ul', { class: 'placement-list' }, placements.map(entry => node('li', {}, mono(entry.placement), ` · ${entry.count}`)))
      : p('No placements are recorded.', 'muted'));
  const list = node('section', { class: 'list-side stack', tabindex: '-1', 'aria-label': 'Memory list' },
    node('div', { class: 'panel surface stack' }, node('div', { class: 'stack' }, heading('Inventory'), form, inventory)), results);
  context.revisionSaved = status => {
    if (status !== state.lifecycle) state.offset = 0;
    memoryState.value = state.lifecycle = status;
    load();
  };
  const detail = memoryDetail(context, list, slots);
  root.append(detail.split);
  detail.select(route);
  load();
  return { select: detail.select, dispose: slots.close };

  function load(focus = false) {
    results.replaceChildren(waiting('Loading memories…'));
    slots.run('list', signal => request('memories', { signal, query: { placement: state.placement, kind: state.kind, state: state.lifecycle, limit: PAGE_SIZE, offset: state.offset } }), page => {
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
