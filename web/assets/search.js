import { request, requests, WorkbenchError } from './api.js';
import { node, p, field, input, select, heading, submit, placementSelect, waiting, empty, problem, records } from './components.js';
import { memoryDetail, memoryRow } from './memories.js';

export function search(context) {
  const { root, state, placements, route } = context;
  const slots = requests();
  const results = node('div', { class: 'stack', 'aria-label': 'Search results' });
  const query = input('query', state.query ?? '', { required: '', maxlength: 4096, autocomplete: 'off', placeholder: 'Enter words or a phrase' });
  const placement = placementSelect('placement', placements, state.placement ?? '', 'Entire library');
  const kind = input('kind', state.kind ?? '', { placeholder: 'Any kind' });
  const match = select('match', [['all', 'All terms'], ['any', 'Any term']], state.match ?? 'all');
  const limit = input('limit', state.limit ?? '20', { type: 'number', min: 1, max: 100, required: '' });
  const budget = input('budget', state.budget ?? '', { type: 'number', min: 0, max: 100000, placeholder: 'No limit' });
  const form = node('form', { class: 'stack', onsubmit: event => {
    event.preventDefault();
    Object.assign(state, { query: query.value, placement: placement.value, kind: kind.value.trim(),
      match: match.value, limit: limit.value, budget: budget.value });
    context.clearMemory();
    run();
  } }, field('Query', query, true),
  node('div', { class: 'filters' }, field('Search scope', placement), field('Kind', kind), field('Match', match)),
  node('details', {}, node('summary', {}, 'Result budget'), node('div', { class: 'filters' },
    field('Maximum results', limit), field('Character budget', budget))),
  node('div', {}, submit('Search library')));

  const list = node('section', { class: 'list-side stack', tabindex: '-1', 'aria-label': 'Search results list' }, results);
  const detail = memoryDetail(context, list, slots);
  root.append(node('div', { class: 'panel surface stack' }, heading('Find memories'), form), detail.split);
  detail.select(route);
  if (state.response) render(state.response);
  else results.append(node('div', { class: 'surface panel' }, empty('Search the library', 'Queries are sent only to this local server and are not stored in the URL.')));
  return { select: detail.select, dispose: slots.close };

  function run() {
    slots.cancel('search');
    delete state.response;
    if (!state.query.trim() || new TextEncoder().encode(state.query).length > 4096) {
      results.replaceChildren(problem(new WorkbenchError('invalid_request')));
      return;
    }
    results.replaceChildren(waiting('Searching the selected scope…'));
    slots.run('search', signal => request('search', { signal, body: {
      query: state.query, kind: state.kind || undefined, match: state.match, limit: Number(state.limit),
      max_chars: state.budget === '' ? undefined : Number(state.budget),
      scope: state.placement ? { kind: 'origins', placements: [state.placement] } : { kind: 'library' },
    } }), response => {
      state.response = response;
      render(response);
    }, error => results.replaceChildren(problem(error, run)));
  }

  function render(value) {
    const reasons = { limit: 'Result limit reached.', first_budget_stop: 'Stopped at the first result that did not fit the character budget.',
      both: 'Both the result limit and the character budget cut this result set.' };
    const summary = node('div', { class: 'surface panel stack' }, heading('Ranked results'),
      p(`Scope: ${value.scope.join(', ')} · kind: ${state.kind || 'any'}`),
      node('p', { role: 'status' }, `${value.matched_count} matched · ${value.returned_count} returned`),
      value.truncated ? p(reasons[value.truncation_reason] ?? 'Truncated · reason unknown.', 'notice warning') : null,
      p(`Pre-filter candidate count and filter exclusions: unknown. Ranking scores: ${value.unavailable_score || 'unknown'}.${value.unavailable_filter ? ` Unavailable filter: ${value.unavailable_filter}.` : ''}`, 'small muted'));
    const resultList = value.results.length ? records(value.results.map(({ memory }, index) => memoryRow(memory,
      detail.open, Array.from(memory.content).slice(0, 200).join(''), index + 1)))
      : node('div', { class: 'surface panel' }, value.matched_count
        ? empty('No complete result returned', 'Increase the character budget to see the highest-ranked match.')
        : empty('No matches', 'Try different words or a broader scope. The service does not report whether individual filters excluded candidates.'));
    results.replaceChildren(summary, resultList);
    detail.updateRows();
  }
}
