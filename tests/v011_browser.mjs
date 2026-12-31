import assert from 'node:assert/strict';
import { Database } from 'bun:sqlite';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const args = process.argv.slice(2);
assert.deepEqual(args.filter((_, i) => i % 2 === 0), ['--binary', '--evidence']);
const binary = realpathSync(args[1]);
const evidence = resolve(args[3]);
const skill = process.env.MEMOCAP_BROWSER_SKILL_ROOT;
assert(skill, 'Set MEMOCAP_BROWSER_SKILL_ROOT to the installed browser skill root');
mkdirSync(evidence, { mode: 0o700 });
const scratch = realpathSync(mkdtempSync(join(tmpdir(), 'memocap-v011-browser-')));
const isolation = Object.fromEntries(['HOME', 'MEMOCAP_HOME', 'MEMOCAP_DATA_DIR', 'TMPDIR', 'XDG_CONFIG_HOME',
  'XDG_DATA_HOME', 'XDG_CACHE_HOME', 'XDG_STATE_HOME', 'XDG_RUNTIME_DIR'].map(key => [key, scratch]));
const db = join(scratch, 'library.db');
const servers = [], cases = [], pages = [], attackers = [];
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const save = (name, data) => writeFileSync(join(evidence, name), `${JSON.stringify(data, null, 2)}\n`);
const counts = () => snapshot(db);
const sentinel = '<img id="v011-probe" src="/v011-probe" onerror="window.__v011=1">';
const draft = `Edited fixture.\n${sentinel}`;
const ref = 'https://example.invalid/v011-evidence';
let browser, omowright, origin, current;

function launch(path, argv, stdin = 'ignore') {
  assert(realpathSync(dirname(path)).startsWith(`${scratch}/`) || realpathSync(dirname(path)) === scratch);
  if (existsSync(path)) assert.equal(realpathSync(path), path);
  return Bun.spawn([binary, ...argv], { cwd: scratch, env: { PATH: '/usr/bin:/bin', ...isolation, MEMOCAP_DB: path },
    stdin, stdout: 'pipe', stderr: 'pipe' });
}

async function cli(argv, data, path = db) {
  const child = launch(path, [...argv, '--json'], data ? 'pipe' : 'ignore');
  if (data) { child.stdin.write(JSON.stringify(data)); child.stdin.end(); }
  const [output, errors, code] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  assert.equal(code, 0, `${errors}\n${output}`);
  return JSON.parse(output);
}

function snapshot(path) {
  const connection = new Database(path, { readonly: true, safeIntegers: true });
  try {
    const schema = connection.query('SELECT type,name,sql FROM sqlite_master ORDER BY type,name').all();
    return { schema: hash(JSON.stringify(schema)), tables: Object.fromEntries(schema.filter(x => x.type === 'table').map(({ name }) => {
      const rows = connection.query(`SELECT * FROM "${name.replaceAll('"', '""')}"`).all()
        .map(row => JSON.stringify(row, (_, value) => typeof value === 'bigint' ? value.toString() : value)).sort();
      return [name, { count: rows.length, sha256: hash(JSON.stringify(rows)) }];
    })) };
  } finally { connection.close(); }
}

async function server(path = db) {
  const child = launch(path, ['web']);
  const errors = new Response(child.stderr).text();
  const reader = child.stdout.getReader();
  const owned = { child, errors, reader };
  servers.push(owned);
  let output = '';
  const timer = setTimeout(() => child.kill(), 10000);
  try {
    while (!output.includes('\n')) {
      const next = await reader.read();
      if (next.done) throw new Error(`Server exited before publishing origin: ${await errors}`);
      output += new TextDecoder().decode(next.value);
    }
    owned.origin = output.trim();
    assert.match(owned.origin, /^http:\/\/127\.0\.0\.1:\d+$/);
    return owned.origin;
  } finally { clearTimeout(timer); }
}

async function tab(viewport, suffix = '', base = origin) {
  const page = await browser.newTab('about:blank');
  const snoop = omowright.createNetworkSnoop(page, { maxEntries: 1200, maxBodyBytes: 2_000_000 });
  pages.push({ page, snoop });
  await omowright.emulate(page, viewport);
  await page.goto(`${base}/${suffix}`);
  return page;
}

const has = async (page, selector, text) => {
  try {
    await page.waitForFunction(({ selector, text }) => document.querySelector(selector)?.innerText.includes(text), { selector, text }, { timeout: 10000 });
  } catch (error) {
    throw new Error(`Expected ${selector} to contain ${text}; got ${await page.evaluate(s => document.querySelector(s)?.innerText, selector)}`, { cause: error });
  }
};
const ready = page => has(page, '#connection', 'Ready · local only');
const click = (page, selector) => page.locator(selector).click();
const button = (page, label) => page.evaluate(label => {
  const el = [...document.querySelectorAll('button')].find(el => el.textContent === label && !el.disabled && el.getClientRects().length);
  if (!el) throw Error(`Enabled visible button missing: ${label}`);
  el.click();
}, label);
const field = (page, name, value) => page.evaluate(({ name, value }) => {
  const el = document.querySelector(`[name="${name}"]`);
  if (!el) throw Error(`Field missing: ${name}`);
  el.value = value;
  for (const type of ['input', 'change']) el.dispatchEvent(new Event(type, { bubbles: true }));
}, { name, value });
const detail = '[aria-label="Candidate detail"]';
const memoryDetail = '[aria-label="Memory detail"]';
const endpoint = (entry, path, method = 'GET') => new URL(entry.url).pathname === `/api/${path}` && entry.method === method;
const requests = page => pages.find(item => item.page === page).snoop.peek();
const waitNetwork = (page, predicate) => pages.find(item => item.page === page).snoop.waitFor(predicate, { timeoutMs: 10000 });
const postCount = (page, path) => requests(page).filter(entry => endpoint(entry, path, 'POST')).length;
const open = (page, id, label) => page.goto(`${origin}/#inbox/${id}`).then(() => has(page, detail, label));
const viewports = [['desktop', 'desktop-1440', 1440, 900], ['mobile', 'iphone-14', 390, 844]];

function network(start) {
  const allowed = new Set([...servers.map(server => server.origin), ...attackers.map(server => `http://127.0.0.1:${server.port}`)]);
  return pages.flatMap(({ snoop }, i) => snoop.peek().slice(start[i] ?? 0).map(entry => {
    const url = new URL(entry.url);
    assert(allowed.has(url.origin) || (url.protocol === 'data:' && !entry.remoteIPAddress), `Unexpected request ${entry.url}`);
    assert(!entry.remoteIPAddress || ['127.0.0.1', '::1'].includes(entry.remoteIPAddress));
    assert(!url.pathname.includes('v011-probe') && !entry.url.includes('example.invalid'));
    return { page: i, path: url.protocol === 'data:' ? 'data: inline control' : url.pathname + url.search,
      method: entry.method, status: entry.status, failed: entry.failed };
  }));
}

async function check(name, page, action, includeNavigation = false) {
  current = page;
  const before = counts();
  const start = pages.map(({ snoop }) => snoop.peek().length);
  if (includeNavigation) start[pages.findIndex(item => item.page === page)] = 0;
  const observation = await action();
  const dom = await page.evaluate(() => ({ viewport: [innerWidth, innerHeight],
    noOverflow: document.documentElement.scrollWidth <= innerWidth, active: document.activeElement?.textContent?.trim().slice(0, 100),
    title: document.querySelector('h1')?.textContent, visibleText: document.querySelector('#view')?.innerText,
    injected: !!document.querySelector('#v011-probe') || !!window.__v011 }));
  assert(dom.noOverflow && !dom.injected, JSON.stringify(dom));
  await Bun.write(join(evidence, `${name}.png`), await page.screenshot());
  save(`${name}.json`, { before, after: counts(), dom, network: network(start), observation });
  cases.push(name);
  save('cases.json', cases);
  console.log(`PASS ${name}`);
}

async function propose(name, body, target) {
  const result = await cli(['capture', 'propose'], {
    source_event: `browser/${name}`, policy: 'review-v1', placement: 'universal', kind: 'solution',
    topic: `fixture-${name}`, body, environment: 'isolated fixture',
    evidence: [{ kind: 'test', ref, result: 'passed' }], target,
    trigger: 'verified_fix', origin: 'explicit_user_request', applicability: 'test only',
    verified_at: new Date().toISOString(), version: '0.11',
  });
  return result.candidate.id;
}

try {
  const id = await propose('edited', 'Original proposal for a Chromium review.');
  const createMemory = async (topic, body) => String((await cli(['remember', '--universal', '--topic', topic, body])).returned_ids[0]);
  const replacement = await createMemory('fixture-replacement', 'Verified B replaces the historical D records.');
  const revisionCases = await Promise.all(['desktop', 'mobile'].map(name => createMemory(`fixture-history-${name}`, `Historical D (${name}).`)));
  const accepted = await propose('accepted', 'Acceptance fixture without edits.');
  const rejected = await propose('rejected', 'Rejection fixture excluded from the library.');
  const pending = await propose('pending', 'Pending fixture for capture coverage.');
  origin = await server();
  const entry = join(skill, 'scripts/omowright.mjs');
  ({ omowright } = await (await import(pathToFileURL(entry).href)).loadOmowright());
  const browserPath = omowright.detectBrowsers().find(candidate => candidate.installed)?.binary;
  assert(browserPath, 'No installed owned Chromium');
  browser = await omowright.connectPipe({ browserPath, storageRoot: scratch, browserArgs: ['--headless', '--no-first-run',
    '--disable-background-networking', '--disable-sync', '--disable-component-update', '--disable-default-apps',
    '--no-default-browser-check', '--proxy-server=127.0.0.1:1', '--proxy-bypass-list=127.0.0.1;localhost'] });
  save('provenance.json', { binary: hash(readFileSync(binary)), harness: hash(readFileSync(fileURLToPath(import.meta.url))),
    browser: await browser.cdp.send('Browser.getVersion'), entry, bun: Bun.version });

  for (const [index, [name, viewport, width, height]] of viewports.entries()) {
    const page = await tab(viewport, '#inbox');
    await ready(page);
    assert.deepEqual(await page.evaluate(() => [innerWidth, innerHeight]), [width, height]);
    await check(`inbox-preview-cancel-${name}`, page, async () => {
      const before = counts();
      await click(page, `[data-candidate-id="${id}"]`);
      await has(page, detail, 'Evidence (text only)');
      await field(page, 'body', draft);
      await button(page, 'Preview edited acceptance');
      await has(page, detail, sentinel);
      assert.deepEqual(counts(), before);
      const snoop = pages.find(item => item.page === page).snoop;
      assert(snoop.peek().some(entry => endpoint(entry, `candidates/${id}/preview`, 'POST') && entry.status === 200));
      await button(page, 'Cancel preview');
      assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Preview edited acceptance');
      assert.equal(await page.evaluate(() => document.querySelector('textarea').value), draft);
      assert(!snoop.peek().some(entry => endpoint(entry, `candidates/${id}/review`, 'POST')));
      await button(page, 'Later');
      await has(page, '[aria-label="Candidate list"]', 'Review queue');
      const reloaded = waitNetwork(page, entry => endpoint(entry, 'bootstrap'));
      await page.evaluate(() => { location.reload(); });
      await reloaded;
      await ready(page);
      assert.equal(postCount(page, `candidates/${id}/review`), 0);
      assert.deepEqual(counts(), before);
      return { noWrite: true, draftKept: true, reloadNoConfirm: true };
    });
    const memory = revisionCases[index];
    await check(`revision-supersede-restore-${name}`, page, async () => {
      await click(page, '[data-view="memories"]');
      await click(page, `[data-memory-id="${memory}"]`);
      await has(page, memoryDetail, 'Revise this memory');
      await field(page, 'revision_action', 'supersede');
      await field(page, 'revision_reason', 'Fixture verified replacement');
      await field(page, 'target_memory_id', replacement);
      await field(page, 'target_revision', '1');
      const before = counts();
      await button(page, 'Preview revision');
      await has(page, memoryDetail, 'Confirm revision');
      assert.deepEqual(counts(), before);
      await button(page, 'Confirm revision');
      await has(page, memoryDetail, 'Revision 2 saved and verified.');
      const stale = await page.evaluate(async memory => {
        const headers = { 'Content-Type': 'application/json', 'X-Memocap-Request': '1' };
        const { csrf } = await (await fetch('/api/bootstrap', { headers })).json();
        const response = await fetch(`/api/memories/${memory}/revise`, {
          method: 'POST', headers: { ...headers, 'X-Memocap-CSRF': csrf },
          body: JSON.stringify({ placement: 'universal', expected_revision: '1', action: 'restore',
            restore_revision: '1', operation_id: crypto.randomUUID(), reason: 'Stale synthetic restore' }),
        });
        return { status: response.status, code: (await response.json()).code };
      }, memory);
      assert.deepEqual(stale, { status: 409, code: 'revision_conflict' });
      await field(page, 'history_revision', '1');
      await field(page, 'revision_action', 'restore');
      await field(page, 'revision_reason', 'Review the old fixture without reactivating it');
      await button(page, 'Preview revision');
      await has(page, memoryDetail, 'Any active replacement remains active.');
      await button(page, 'Confirm revision');
      await has(page, memoryDetail, 'Revision 3 saved and verified.');
      await has(page, memoryDetail, 'Needs review');
      const connection = new Database(db, { readonly: true, safeIntegers: true });
      try {
        const latest = connection.query('SELECT state,replacement_memory_id FROM memory_revisions WHERE memory_id=? ORDER BY revision DESC LIMIT 1');
        assert.deepEqual(latest.get(BigInt(memory)), { state: 'needs_review', replacement_memory_id: BigInt(replacement) });
        assert.equal(latest.get(BigInt(replacement)).state, 'active');
      } finally { connection.close(); }
      return { memory, replacement, stale, restoreState: 'needs_review' };
    });
  }

  const desktop = await tab('desktop-1440', `#inbox/${id}`);
  const mobile = await tab('iphone-14', `#inbox/${id}`);
  await Promise.all([has(desktop, detail, 'Review this proposal'), has(mobile, detail, 'Review this proposal')]);
  await check('c02-response-lost-edited-desktop', desktop, async () => {
    await field(desktop, 'body', draft);
    await field(mobile, 'body', 'The competing draft must remain intact.');
    await Promise.all([button(desktop, 'Preview edited acceptance'), button(mobile, 'Preview edited acceptance')]);
    await Promise.all([has(desktop, detail, 'Confirm edited acceptance'), has(mobile, detail, 'Confirm edited acceptance')]);
    const path = `candidates/${id}/review`;
    await desktop.evaluate(path => {
      window.fixtureNetwork = [];
      const fetchOriginal = window.fetch;
      window.fetch = async (input, options) => {
        const response = await fetchOriginal(input, options);
        if (input === `/api/${path}` || String(input).startsWith('/api/operations/')) {
          window.fixtureNetwork.push({ path: input, status: response.status, method: options.method });
        }
        if (input === `/api/${path}`) throw new TypeError('Synthetic loss after native server response');
        return response;
      };
    }, path);
    const before = counts();
    await button(desktop, 'Confirm edited acceptance');
    await has(desktop, detail, 'Review saved and verified.');
    const entries = await desktop.evaluate(() => window.fixtureNetwork);
    assert.deepEqual(entries.map(({ method, status }) => [method, status]), [['POST', 200], ['GET', 200]]);
    assert.equal(entries[0].path, `/api/${path}`);
    assert.match(entries[1].path, /^\/api\/operations\//);
    assert.equal(counts().tables.memories.count, before.tables.memories.count + 1);
    assert.equal(counts().tables.mutation_results.count, before.tables.mutation_results.count + 1);
    await has(desktop, detail, sentinel);
    return { confirmPosts: 1, lookupAfterResponseLoss: true, editedText: draft, fetchObservations: entries };
  });
  await check('c02-two-window-conflict-mobile', mobile, async () => {
    const before = counts();
    const denied = waitNetwork(mobile, entry => endpoint(entry, `candidates/${id}/review`, 'POST') && entry.status === 409);
    await button(mobile, 'Confirm edited acceptance');
    await has(mobile, detail, 'Proposal already reviewed');
    await has(mobile, detail, 'The competing draft must remain intact.');
    await denied;
    assert(requests(mobile).some(entry => endpoint(entry, `candidates/${id}/review`, 'POST') && entry.status === 409));
    assert.deepEqual(counts(), before);
    return { conflict: 409, draftKept: true, noDuplicate: true };
  });

  for (const [page, candidate, name, preview, confirm, writes] of [
    [desktop, accepted, 'accept-desktop', 'Preview acceptance', 'Confirm accept', 1],
    [mobile, rejected, 'reject-mobile', 'Preview rejection', 'Confirm rejection', 0],
  ]) {
    await check(`inbox-${name}`, page, async () => {
      await open(page, candidate, 'Review this proposal');
      const before = counts();
      await button(page, preview);
      await has(page, detail, confirm);
      assert.deepEqual(counts(), before);
      await button(page, confirm);
      await has(page, detail, 'Review saved and verified.');
      assert.equal(counts().tables.memories.count, before.tables.memories.count + writes);
      assert.equal(counts().tables.mutation_results.count, before.tables.mutation_results.count + 1);
      return { newMemories: writes, reviewOperation: true };
    });
  }

  for (const [name, viewport] of viewports) {
    const page = await tab(viewport, '#analytics');
    await ready(page);
    await check(`c05-capture-populations-${name}`, page, async () => {
      const area = '[aria-label="Capture statistics"]';
      await has(page, area, 'Retained capture populations');
      assert(requests(page).some(entry => endpoint(entry, 'capture/stats') && entry.status === 200));
      const population = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll('[aria-label="Capture statistics"] tbody tr')].map(row =>
        [row.cells[0].innerText, [row.cells[1].innerText, row.cells[2].innerText]])));
      assert.deepEqual(population, { Accepted: ['1', '3'], Edited: ['1', '3'], Rejected: ['1', '3'], 'Review coverage': ['3', '4'] });
      await has(page, area, 'no complete population of eligible trigger events');
      const before = counts();
      await click(page, `${area} tbody tr:last-child td:nth-of-type(2) button`);
      const drill = '[aria-label="Capture drilldown"]';
      await has(page, drill, pending);
      assert.equal(await page.evaluate(s => document.querySelectorAll(`${s} .record`).length, drill), 4);
      await button(page, 'Close capture drilldown');
      await click(page, `${area} tbody tr:nth-child(2) td:first-of-type button`);
      await has(page, drill, id);
      assert.equal(await page.evaluate(s => document.querySelectorAll(`${s} .record`).length, drill), 1);
      assert.deepEqual(counts(), before);
      return { population, triggerRate: 'unknown', readOnly: true };
    }, true);
  }

  for (const [name, viewport] of viewports) {
    const page = await tab(viewport, `#inbox/${pending}`);
    await check(`write-proof-and-origin-${name}`, page, async () => {
      await has(page, detail, 'Review this proposal');
      const before = counts();
      const path = `candidates/${pending}/review`;
      const body = await page.evaluate(async path => {
        const headers = { 'Content-Type': 'application/json', 'X-Memocap-Request': '1' };
        const bootstrap = await fetch('/api/bootstrap', { headers });
        const { csrf } = await bootstrap.json();
        const preview = await fetch(`/api/${path.replace('review', 'preview')}`, {
          method: 'POST', headers: { ...headers, 'X-Memocap-CSRF': csrf }, body: '{"decision":"accept"}',
        });
        const { preview_version, preview_token } = await preview.json();
        const body = JSON.stringify({ decision: 'accept', operation_id: crypto.randomUUID(), preview_version, preview_token });
        const denied = await fetch(`/api/${path}`, { method: 'POST', headers, body });
        if (denied.status !== 403 || (await denied.json()).code !== 'invalid_csrf') throw Error('Expected missing CSRF to be rejected');
        return body;
      }, path);
      const attacker = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch: () => new Response('Independent loopback origin', { headers: { 'Content-Type': 'text/html' } }) });
      attackers.push(attacker);
      const other = await tab(viewport, '', `http://127.0.0.1:${attacker.port}`);
      const denied = waitNetwork(other, entry => endpoint(entry, path, 'POST') && entry.status === 403);
      const status = await other.evaluate(async ({ url, body }) => (await fetch(url, { mode: 'no-cors', method: 'POST', body })).status,
        { url: `${origin}/api/${path}`, body });
      assert.equal(status, 0);
      await denied;
      assert(requests(other).some(entry => endpoint(entry, path, 'POST') && entry.status === 403));
      assert.deepEqual(counts(), before);
      return { missingCsrf: 403, crossOrigin: 403, noWrite: true };
    });
  }

  for (const [name, viewport] of viewports) {
    const first = join(scratch, `pinned-${name}`), moved = `${first}-moved`;
    const second = join(scratch, `replacement-${name}`);
    mkdirSync(first);
    mkdirSync(second);
    const original = join(first, 'library.db'), replacement = join(second, 'library.db');
    await cli(['remember', '--universal', `Pinned ${name} record`], null, original);
    await cli(['remember', '--universal', `UNEXPECTED replacement ${name} record`], null, replacement);
    const high = '9007199254740993';
    const seed = new Database(original, { safeIntegers: true });
    try {
      seed.exec('PRAGMA foreign_keys=OFF; BEGIN IMMEDIATE;');
      for (const [table, key] of [['memories', 'id'], ['memory_revisions', 'memory_id']]) {
        seed.run(`UPDATE ${table} SET ${key}=? WHERE ${key}=1`, [BigInt(high)]);
        assert.deepEqual(seed.query(`SELECT ${key} FROM ${table}`).values(), [[BigInt(high)]]);
      }
      seed.exec('COMMIT');
    } finally { seed.close(); }
    const pinnedOrigin = await server(original);
    const page = await tab(viewport, `#memories/${high}/universal`, pinnedOrigin);
    await ready(page);
    await check(`high-id-history-${name}`, page, async () => {
      const prior = snapshot(original);
      await has(page, memoryDetail, 'Revise this memory');
      assert(requests(page).some(entry => endpoint(entry, `memories/${high}/history`) && entry.status === 200));
      await has(page, memoryDetail, high);
      await has(page, memoryDetail, `Pinned ${name} record`);
      assert.equal(await page.evaluate(() => location.hash), `#memories/${high}/universal`);
      await field(page, 'revision_reason', 'Fixture exact-ID revision');
      await field(page, 'revision_body', draft);
      await button(page, 'Preview revision');
      await has(page, memoryDetail, sentinel);
      assert.deepEqual(snapshot(original), prior);
      await button(page, 'Cancel revision preview');
      assert.equal(postCount(page, `memories/${high}/revise`), 0);
      return { exactId: high, before: prior, after: snapshot(original) };
    }, true);
    await check(`parent-replacement-refused-${name}`, page, async () => {
      const prior = snapshot(original), otherPrior = snapshot(replacement);
      await button(page, 'Preview revision');
      await has(page, memoryDetail, 'Confirm revision');
      renameSync(first, moved);
      symlinkSync(second, first);
      const denied = waitNetwork(page, entry => endpoint(entry, `memories/${high}/revise`, 'POST') && entry.status === 503);
      await button(page, 'Confirm revision');
      await denied;
      await has(page, memoryDetail, 'Library unavailable');
      assert(!(await page.evaluate(() => document.querySelector('#view').innerText)).includes('UNEXPECTED replacement'));
      assert.deepEqual(snapshot(join(moved, 'library.db')), prior);
      assert.deepEqual(snapshot(replacement), otherPrior);
      return { denied: 503, original: prior, replacement: otherPrior, bothUnchanged: true };
    });
  }
} catch (error) {
  save('failure.json', { error: String(error.stack), completed: cases, network: network([]) });
  if (current) await Bun.write(join(evidence, 'failure.png'), await current.screenshot());
  throw error;
} finally {
  try { if (browser) await browser.close(); }
  finally {
    for (const { child, reader } of servers) { child.kill(); await child.exited; await reader.cancel(); }
    for (const attacker of attackers) attacker.stop(true);
    rmSync(scratch, { recursive: true });
    assert(!existsSync(scratch));
    save('cleanup.json', { scratchAbsent: true, serversExited: servers.length });
  }
}
