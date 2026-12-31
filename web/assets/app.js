import { connect, request, requests, WorkbenchError } from './api.js';
import { memoryHash, operationIdPattern, problem, waiting } from './components.js';
import { memories } from './memories.js';
import { search } from './search.js';
import { activity } from './activity.js';
import { analytics } from './analytics.js';
import { inbox } from './inbox.js';

const views = {
  memories: ['Memories', '01 / Library', 'Browse the original records in your local library.', memories],
  search: ['Search', '02 / Discovery', 'Find records by text and see which matches fit the result budget.', search],
  activity: ['Activity', '03 / Operation log', 'Verify a local operation from its recorded result and readback.', activity],
  analytics: ['Analytics', '04 / Observations', 'Explore observed outcomes, latency and gaps in coverage.', analytics],
  inbox: ['Inbox', '05 / Review queue', 'Inspect suggested memories before they enter your local library.', inbox],
};
const state = { memories: {}, search: {}, activity: {}, analytics: {}, inbox: {} };
const root = document.querySelector('#view');
const title = document.querySelector('#view-title');
const connection = document.querySelector('#connection');
const connectionRequests = requests();
const pathToggle = document.querySelector('#database-path-toggle');
const pathOutput = document.querySelector('#database-path');
let route, current, library, loadError, databasePath, pathController;

function readRoute() {
  const [name, id, raw, ...rest] = location.hash.slice(1).split('/');
  if (!Object.hasOwn(views, name)) return { tab: 'memories' };
  if (!id && raw === undefined) return { tab: name };
  if (name === 'inbox' && raw === undefined && operationIdPattern.test(id)) return { tab: name, id };
  if (name === 'memories' || name === 'search') {
    let placement;
    try { placement = decodeURIComponent(raw ?? ''); } catch { return { tab: name, invalid: true }; }
    if (!rest.length && memoryHash(name, id, placement)) return { tab: name, id, placement };
  }
  return { tab: name, invalid: true };
}

function go(hash, options = {}) {
  if (hash === location.hash) return;
  const method = options.replace ? 'replaceState' : 'pushState';
  history[method]({ openedDetail: options.openedDetail === true }, '', hash);
  renderRoute();
}

function openMemory(tab, id, placement) {
  const hash = memoryHash(tab, id, placement);
  if (hash) go(hash, { openedDetail: !route.id || history.state?.openedDetail, replace: Boolean(route.id) });
}

function closeMemory() {
  if (history.state?.openedDetail) history.back();
  else go(`#${route.tab}`, { replace: true });
}

function renderRoute(force = false) {
  const next = readRoute();
  const previous = route;
  route = next;
  if (!force && current && next.tab === previous?.tab) {
    current.select?.(next, previous);
    return;
  }
  current?.dispose();
  current = undefined;
  const [name, label, description, mount] = views[next.tab];
  title.textContent = name;
  document.querySelector('#view-label').textContent = label;
  document.querySelector('#view-description').textContent = description;
  for (const anchor of document.querySelectorAll('[data-view]')) {
    if (anchor.dataset.view === next.tab) anchor.setAttribute('aria-current', 'page');
    else anchor.removeAttribute('aria-current');
  }
  if (previous && previous.tab !== next.tab) title.focus();
  if (loadError) root.replaceChildren(problem(loadError, start, 'Check library again'));
  else if (!library) root.replaceChildren(waiting('Connecting to the local library…'));
  else {
    root.replaceChildren();
    current = mount({ root, state: state[next.tab], placements: library.placements, route: next,
      go, openMemory, closeMemory, openCandidate: id => go(`#inbox/${id}`, {
        openedDetail: !route.id || history.state?.openedDetail, replace: Boolean(route.id),
      }), clearMemory: () => go(`#${next.tab}`, { replace: true }) });
  }
}

function resetDatabasePath() {
  pathController?.abort();
  pathController = undefined;
  databasePath = undefined;
  pathOutput.hidden = true;
  pathOutput.textContent = '';
  pathToggle.textContent = 'Show database path';
  pathToggle.setAttribute('aria-expanded', 'false');
  pathToggle.disabled = false;
}

async function toggleDatabasePath() {
  if (databasePath) {
    const show = pathOutput.hidden;
    pathOutput.hidden = !show;
    pathToggle.textContent = show ? 'Hide database path' : 'Show database path';
    pathToggle.setAttribute('aria-expanded', String(show));
    return;
  }
  pathController?.abort();
  const controller = new AbortController();
  pathController = controller;
  pathToggle.disabled = true;
  pathOutput.hidden = true;
  try {
    const result = await request('database-path', { signal: controller.signal });
    if (pathController !== controller) return;
    databasePath = result.path;
    pathOutput.textContent = `Database / ${databasePath}`;
    pathOutput.hidden = false;
    pathToggle.textContent = 'Hide database path';
    pathToggle.setAttribute('aria-expanded', 'true');
  } catch (error) {
    if (controller.signal.aborted || pathController !== controller) return;
    pathOutput.textContent = 'Database path unavailable';
    pathOutput.hidden = false;
    pathToggle.textContent = 'Retry database path';
    pathToggle.setAttribute('aria-expanded', 'false');
  } finally {
    if (pathController === controller) pathToggle.disabled = false;
  }
}

function start() {
  library = loadError = undefined;
  resetDatabasePath();
  connection.textContent = 'Checking local service…';
  renderRoute(true);
  connectionRequests.run('startup', async signal => {
    const status = await connect(signal);
    document.querySelector('#library').textContent = `Library / ${status.database}`;
    if (status.readiness !== 'ready') throw new WorkbenchError(status.readiness);
    return { placements: await request('placements', { signal }) };
  }, result => {
    library = result;
    connection.textContent = 'Ready · local only';
    renderRoute(true);
  }, error => {
    loadError = error;
    connection.textContent = 'Library not ready';
    renderRoute(true);
  });
}

document.querySelector('.skip').addEventListener('click', event => {
  event.preventDefault();
  document.querySelector('#workspace').focus();
});
for (const anchor of document.querySelectorAll('[data-view]')) {
  anchor.addEventListener('click', event => {
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return;
    event.preventDefault();
    go(`#${anchor.dataset.view}`);
  });
}
pathToggle.addEventListener('click', toggleDatabasePath);
addEventListener('hashchange', () => renderRoute());
start();
