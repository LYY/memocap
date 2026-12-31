import { request, requests, WorkbenchError, confirmOperation, pendingOperation, checkOperation } from './api.js';
import { PAGE_SIZE, node, p, heading, button, field, input, select, facts, mono, time,
  section, comparison, badge, empty, waiting, problem, records, record, pager } from './components.js';

const states = [['pending', 'Pending'], ['accepted', 'Accepted'], ['edited', 'Edited'], ['rejected', 'Rejected']];

function renderProposal(view) {
  const { proposal, target, before, after } = view;
  return node('div', { class: 'stack' },
    node('div', { class: 'row spread' }, heading(proposal.topic), badge(view.status)),
    facts([['Candidate', mono(view.id)], ['Placement', mono(view.placement)], ['Created', time(view.created_at)],
      ['Trigger', proposal.trigger], ['Origin', proposal.origin], ['Source event', proposal.source_event],
      ['Policy', view.policy], ['Version', proposal.version], ['Preview version', view.preview_version],
      ['Environment', proposal.environment], ['Applicability', proposal.applicability], ['Verified', time(proposal.verified_at)],
      ['Target', target ? mono(`${target.id} · revision ${target.expected_revision}`) : 'New record'],
      ['Proposed target', proposal.target ? mono(`${proposal.target.id} · revision ${proposal.target.expected_revision}`) : 'None'],
      ['Review reason', view.reason ?? 'None recorded']]),
    view.target_changed ? waiting('The original target changed. Inspect the current version before confirming.') : null,
    section('Proposal', p(proposal.body, 'body-text')),
    comparison(before, after),
    section('Evidence (text only)', ...proposal.evidence.map(item => facts([
      ['Kind', item.kind], ['Reference', mono(item.ref)], ['Result', item.result],
    ]))),
    view.similar.length ? node('details', {}, node('summary', {}, 'Similar records in this placement'),
      view.similar.map(item => section(`Memory ${item.target.id}`, comparison(item.before, item.after)))) : null);
}

export function inbox(context) {
  const { root, state, route } = context;
  const slots = requests();
  state.queue ??= 'pending';
  state.offset ??= 0;
  state.drafts ??= new Map();
  let selected, shown, disposed = false;
  const queue = select('state', states, state.queue);
  queue.addEventListener('change', () => {
    state.queue = queue.value;
    state.offset = 0;
    context.clearMemory();
    load(true);
  });
  const results = node('div', { class: 'stack' });
  const list = node('section', { class: 'list-side stack', tabindex: '-1', 'aria-label': 'Candidate list' },
    node('div', { class: 'panel surface stack' }, heading('Review queue'), field('Review state', queue)), results);
  const panel = node('article', { class: 'detail surface stack panel', 'aria-label': 'Candidate detail' });
  const split = node('div', { class: 'split' }, list, panel);
  root.append(split);
  load();
  choose(route);
  return { select: choose, dispose() { disposed = true; slots.close(); } };

  function rowState() {
    for (const row of results.querySelectorAll('[data-candidate-id]')) {
      if (row.dataset.candidateId === selected?.id) row.setAttribute('aria-current', 'true');
      else row.removeAttribute('aria-current');
    }
  }

  function load(focus = false) {
    results.replaceChildren(waiting('Loading proposals…'));
    slots.run('list', signal => request('candidates', { signal, query: { state: state.queue, offset: state.offset, limit: PAGE_SIZE } }), page => {
      const rows = page.items.map(item => {
        const row = record(item.policy, node('span', { class: 'row small' }, badge(item.status), mono(item.placement), time(item.created_at)),
          () => context.openCandidate(item.id), item.id);
        row.dataset.candidateId = item.id;
        return row;
      });
      results.replaceChildren(rows.length ? records(rows) : node('div', { class: 'surface panel' },
        empty('No proposals here', state.queue === 'pending' ? 'New suggestions wait here for an explicit review.' : 'No reviews have this outcome.')));
      if (rows.length || page.offset) results.append(pager(page, offset => { state.offset = offset; context.clearMemory(); load(true); }));
      rowState();
      if (focus) (results.querySelector('.record') ?? list).focus();
    }, error => results.replaceChildren(problem(error, load)));
  }

  function choose(next, previous) {
    selected = next;
    shown = undefined;
    slots.cancel('detail');
    slots.cancel('preview');
    rowState();
    const open = Boolean(next.id || next.invalid);
    split.classList.toggle('has-detail', open);
    panel.classList.toggle('detail-placeholder', !open);
    if (!open) {
      panel.replaceChildren(empty('No proposal selected', 'Choose a suggestion to inspect its evidence, scope and proposed change.'));
      if (previous?.id || previous?.invalid) {
        ([...results.querySelectorAll('[data-candidate-id]')].find(row => row.dataset.candidateId === previous.id) ?? list).focus();
      }
      return;
    }
    const back = button('← Back to queue', context.closeMemory);
    const body = node('div', { class: 'stack' }, waiting('Loading proposal…'));
    panel.replaceChildren(node('div', { class: 'row' }, back), body);
    if (previous) back.focus();
    if (next.invalid) { body.replaceChildren(problem(new WorkbenchError('invalid_request'))); return; }
    shown = body;
    fetchDetail(next.id, body);
  }

  function fetchDetail(id, body, error, message) {
    slots.run('detail', signal => request(`candidates/${id}`, { signal }),
      view => show(view, body, error, message),
      failure => body.replaceChildren(problem(failure, () => fetchDetail(id, body, error, message))));
  }

  function show(view, body, error, message) {
    const id = view.id;
    const path = `candidates/${id}/review`;
    const draft = state.drafts.get(id) ?? { text: view.proposal.body, reason: '' };
    state.drafts.set(id, draft);
    const notes = node('div', { class: 'stack' }, message ? waiting(message) : null, error ? problem(error) : null);
    const controls = node('div', { class: 'stack' });
    body.replaceChildren(notes, renderProposal(view), controls);
    const send = async change => {
      const keyPending = pendingOperation(path);
      controls.replaceChildren(waiting(keyPending ? 'Checking saved operation…' : 'Confirming review…'));
      try {
        if (keyPending) await checkOperation(path);
        else await confirmOperation(path, change);
        state.drafts.delete(id);
        if (disposed) return;
        if (shown === body) fetchDetail(id, body, null, 'Review saved and verified.');
        load();
      } catch (failure) {
        if (disposed || shown !== body) return;
        if (failure.result?.candidate) show(failure.result.candidate, body, failure);
        else if (failure.code === 'already_reviewed') fetchDetail(id, body, failure);
        else show(view, body, failure);
      }
    };
    if (pendingOperation(path)) {
      if (!error) notes.append(waiting(`Unverified operation ${pendingOperation(path)}.`));
      controls.append(button('Check operation result', () => send()));
      return;
    }
    if (view.status !== 'pending') {
      if (error && draft.text !== view.proposal.body) controls.append(section('Unsaved draft', p(draft.text, 'body-text')));
      if (view.result_operation_id) controls.append(facts([['Recorded operation', mono(view.result_operation_id)]]));
      return;
    }
    const text = node('textarea', { name: 'body', rows: '5' }, draft.text);
    text.addEventListener('input', () => { draft.text = text.value; });
    const reason = input('reason', draft.reason, { maxlength: '512' });
    reason.addEventListener('input', () => { draft.reason = reason.value; });
    const preview = (decision, source) => {
      const review = { decision, ...(decision === 'edit' ? { body: draft.text } : {}) };
      const reviewReason = draft.reason;
      notes.replaceChildren(waiting('Preparing read-only preview…'));
      slots.run('preview', signal => request(`candidates/${id}/preview`, { signal, body: review }), result => {
        notes.replaceChildren();
        const cancel = button('Cancel preview', () => { show(view, body); body.querySelector(`[data-decision="${decision}"]`)?.focus(); });
        const label = { accept: 'Confirm accept', edit: 'Confirm edited acceptance', reject: 'Confirm rejection' }[decision];
        controls.replaceChildren(section('Confirm review', p(decision === 'reject' ? 'Reject this proposal without saving a memory.' : 'Confirm the exact change below.'),
          decision !== 'reject' ? comparison(result.before, result.after) : null,
          reviewReason ? facts([['Review reason', reviewReason]]) : null,
          node('div', { class: 'row' }, cancel, button(label, () => send({ ...review, reason: reviewReason || null,
            preview_version: result.preview_version, preview_token: result.preview_token }), 'primary'))));
        cancel.focus();
      }, failure => {
        if (failure.result?.candidate) show(failure.result.candidate, body, failure);
        else if (failure.code === 'already_reviewed') fetchDetail(id, body, failure);
        else { notes.replaceChildren(problem(failure)); source.focus(); }
        if (failure.result?.candidate) body.querySelector(`[data-decision="${decision}"]`)?.focus();
      });
    };
    const action = (label, decision) => node('button', { type: 'button', 'data-decision': decision,
      onclick: event => preview(decision, event.currentTarget) }, label);
    controls.append(section('Review this proposal', field('Edit complete body', text, true), field('Review reason (optional)', reason),
      node('div', { class: 'row' }, action('Preview acceptance', 'accept'), action('Preview edited acceptance', 'edit'),
        action('Preview rejection', 'reject'), button('Later', () => { slots.cancel('preview'); context.closeMemory(); }))));
  }
}
