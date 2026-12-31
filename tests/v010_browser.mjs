// SIZE_OK: standalone acceptance harness; one executable owns all fixtures,
// browser sessions, assertions, provenance and teardown (no application deps).
import assert from 'node:assert/strict';
import { Database } from 'bun:sqlite';
import { createHash } from 'node:crypto';
import { chmodSync, copyFileSync, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { createConnection } from 'node:net';

const args = process.argv.slice(2);
const option = name => args[args.indexOf(name) + 1];
assert(args.includes('--binary') && args.includes('--evidence'), 'Usage: bun tests/v010_browser.mjs --binary PATH --evidence NEW_DIRECTORY');
const binary = resolve(option('--binary'));
const evidence = resolve(option('--evidence'));
const skill = process.env.MEMOCAP_BROWSER_SKILL_ROOT;
assert(skill, 'Set MEMOCAP_BROWSER_SKILL_ROOT to the installed browser skill root');
const repo = resolve(dirname(fileURLToPath(import.meta.url)), '..');
assert(!existsSync(evidence), 'Evidence directory must be new');
mkdirSync(evidence, { recursive: true, mode: 0o700 });
const dir = realpathSync(mkdtempSync(join(tmpdir(), 'memocap-v010-browser-')));
const db = join(dir, 'library.db');
const backup = join(dir, 'backup.db');
const env = { PATH: '/usr/bin:/bin', ...Object.fromEntries(['HOME', 'MEMOCAP_HOME', 'MEMOCAP_DATA_DIR', 'TMPDIR',
  'XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_CACHE_HOME', 'XDG_STATE_HOME', 'XDG_RUNTIME_DIR'].map(key => [key, dir])) };
const HIGH = '9007199254740993';
const query = 'v010syntheticquery';
const credential = 'SYNTHETIC_CREDENTIAL_DO_NOT_DISCLOSE';
const payload = '<img id="xss-probe" src="/xss-probe" onerror="window.__xss=1"><script>window.__xss=1</script>';
const original = `${query} ${payload}\n${'完整中文原文，跨工作树核对结算回执。'.repeat(180)}\n原文末尾。`;
const rep = 'a'.repeat(64);
const placement = `repository:${rep}`;
const now = Math.floor(Date.now() / 1000) * 1000;
const stamp = delta => new Date(now + delta).toISOString();
const midnight = Math.floor(now / 86400000) * 86400000 - 86400000;
const eventStamp = delta => new Date(midnight + delta).toISOString();
const from = eventStamp(-120000), to = eventStamp(0);
const cases = [], servers = [], snoops = [], attackers = [], secrets = new Set([credential, query, 'zzabsentfixture']);
let browser, page, origin, baseline, fixture, expiryCase;
const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const fileHash = p => hash(readFileSync(p));
const save = (name, data) => writeFileSync(join(evidence, name), typeof data === 'string' ? data : JSON.stringify(data, null, 2) + '\n');
const redact = text => { for (const secret of secrets) text = text.replaceAll(secret, '[redacted]'); return text; };
const git = (...argv) => {
  const p = Bun.spawnSync(['git', ...argv], { cwd: repo, env, stdout: 'pipe', stderr: 'pipe' });
  assert.equal(p.exitCode, 0, p.stderr.toString());
  return p.stdout.toString().trim();
};
async function cli(...argv) {
  const p = memocap(db, argv);
  const [out, err, code] = await Promise.all([new Response(p.stdout).text(), new Response(p.stderr).text(), p.exited]);
  assert.equal(code, 0, redact(err + out));
  return out;
}
function memocap(path, argv) {
  const parent = realpathSync(dirname(path));
  assert(parent === dir || parent.startsWith(`${dir}/`));
  const file = lstatSync(path, { throwIfNoEntry: false });
  assert(!file || file.isFile(), 'Fixture database must not be a symlink');
  return Bun.spawn([binary, ...argv], { cwd: dir, env: { ...env, MEMOCAP_DB: path }, stdout: 'pipe', stderr: 'pipe', stdin: 'ignore' });
}
function sql(fn, path = db, readonly = false) {
  const conn = new Database(path, { readonly, safeIntegers: true });
  try { return fn(conn); } finally { conn.close(); }
}
function snapshot(path = db) {
  return sql(c => {
    assert.deepEqual(c.query('SELECT major,minor FROM schema_metadata').get(), { major: 2n, minor: 4n });
    const schema = c.query('SELECT type,name,tbl_name,sql FROM sqlite_master ORDER BY type,name').all();
    const tables = Object.fromEntries(schema.filter(r => r.type === 'table').map(({ name }) => {
      const rows = c.query(`SELECT * FROM "${name.replaceAll('"', '""')}"`).all();
      return [name, rows.map(row => JSON.stringify(row, (_, v) => typeof v === 'bigint' ? v.toString() : v)).sort()];
    }));
    return { schema, tables, backup: fileHash(backup) };
  }, path, true);
}
function storeSnapshot(name, value) {
  // Hash each complete table image instead of exporting raw legacy metadata.
  save(`${name}.json`, { schema: hash(JSON.stringify(value.schema)), backup: value.backup,
    tables: Object.fromEntries(Object.entries(value.tables).map(([key, rows]) => [key, { count: rows.length, sha256: hash(JSON.stringify(rows)) }])) });
}
function unchanged(before, name) {
  const after = snapshot();
  storeSnapshot(name, after);
  assert.deepEqual(after, before, `${name}: database or backup changed`);
}
async function caseOf(name, fn) {
  console.log(`CASE ${name}`);
  const detail = await fn();
  cases.push({ name, status: 'PASS', detail: detail ?? null });
  save('cases.json', cases);
  console.log(`PASS ${name}`);
}

async function createFixture() {
  await cli('remember', '--universal', '--force', '--json', '--topic', 'long-original', original);
  for (let n = 0; n < 13; n++) await cli('remember', '--universal', '--force', '--json', '--topic', `universal-${n}`, `fixture inventory ${n}`);
  await cli('remember', '--repository-id', placement, '--force', '--json', '--topic', 'scoped', `${query} scoped fixture`);
  await cli('recall', '--universal', '--json', query);
  await cli('recall', '--universal', '--json', query);
  await cli('recall', '--universal', '--json', 'zznomatchsynthetic');
  return sql(c => {
    const writes = c.query("SELECT * FROM activity_events WHERE phase='write' ORDER BY sequence").all();
    const reads = c.query("SELECT * FROM activity_events WHERE phase='recall' ORDER BY sequence").all();
    assert.equal(reads.length, 3);
    const high = c.query("SELECT id FROM memories WHERE topic_key='long-original'").get().id;
    c.run('UPDATE memories SET id=? WHERE id=?', [BigInt(HIGH), high]);
    assert.equal(c.run('UPDATE memory_revisions SET memory_id=? WHERE memory_id=?', [BigInt(HIGH), high]).changes, 1);
    // Keep the original newest for the first page; the other records exercise pagination.
    c.run('UPDATE memories SET updated_at=? WHERE id=?', [stamp(60000), BigInt(HIGH)]);
    assert.equal(c.query('SELECT id FROM memories ORDER BY updated_at DESC, id DESC LIMIT 1').get().id, BigInt(HIGH));
    c.run('DELETE FROM activity_events');
    const insert = c.query('INSERT OR IGNORE INTO activity_events(operation_id,phase,category,started_at_ms,recorded_at,event_json) VALUES(?,?,?,?,?,?)');
    function add(row, delta, elapsed, edit = () => {}) {
      const event = JSON.parse(row.event_json);
      event.started_at = eventStamp(delta);
      event.elapsed_ms = elapsed;
      event.context.actor = `token=${credential}`;
      edit(event);
      const values = [event.operation_id, event.detail.phase, row.category, midnight + delta, eventStamp(delta), JSON.stringify(event)];
      assert.equal(insert.run(...values).changes, 1);
      return { event, values };
    }
    const first = add(reads[0], -120000, 10, e => {
      e.detail.metadata.query_terms = [`token=${credential}`, query];
      e.detail.metadata.matched_ids = e.detail.metadata.returned_ids = [Number(high)];
      e.receipt = { truncated: true, result_limit: 10, max_chars: 500, error_code: null };
    });
    const second = add(reads[1], -90000, 20, e => { e.receipt = null; });
    const empty = add(reads[2], 0, 30, e => { e.receipt = { truncated: false, result_limit: 10, max_chars: 500, error_code: null }; });
    const failed = add(reads[0], 30000, 40, e => {
      e.operation_id = writes[1].operation_id;
      e.detail.metadata.status = 'failed';
      e.detail.metadata.matched_ids = e.detail.metadata.returned_ids = [];
    });
    const write = add(writes[0], -150000, 50, e => { e.operation_id = first.event.operation_id; });
    // Exercise UNIQUE(operation_id,phase) exactly as persisted by the native activity store.
    assert.equal(insert.run(...first.values).changes, 0);
    c.run('INSERT INTO operation_ledger VALUES(?,?,?,?,?,?)', ['synthetic-op', rep, 'synthetic-fp', 'change', '{}', stamp(-180000)]);
    return { first: first.event.operation_id, second: second.event.operation_id, empty: empty.event.operation_id,
      failed: failed.event.operation_id, write: write.event.operation_id, duplicateIgnored: true };
  });
}

async function startServer(path = db) {
  const child = memocap(path, ['web']);
  const err = new Response(child.stderr).text();
  const reader = child.stdout.getReader();
  const server = { child, err, path, output: '' };
  servers.push(server);
  const timer = setTimeout(() => child.kill(), 10000);
  try {
    const decoder = new TextDecoder();
    while (!server.output.includes('\n')) {
      const next = await reader.read();
      assert(!next.done, 'server exited before publishing origin');
      server.output += decoder.decode(next.value, { stream: true });
    }
    server.origin = server.output.trim();
    assert.match(server.origin, /^http:\/\/127\.0\.0\.1:\d+$/);
    server.rest = (async () => { for (;;) { const next = await reader.read(); if (next.done) break; server.output += decoder.decode(next.value, { stream: true }); } })();
    return server.origin;
  } finally { clearTimeout(timer); }
}

let omowright;
async function newPage(url) {
  const p = await browser.newTab('about:blank');
  const snoop = omowright.createNetworkSnoop(p, { maxEntries: 2000, maxBodyBytes: 2_000_000 });
  snoops.push(snoop);
  pageSnoops.set(p, snoop);
  // ExtraInfo carries the browser-generated Sec-Fetch-Site/Host headers.
  const session = await p.resolveSessionId();
  await browser.cdp.send('Network.enable', {}, session);
  await p.goto(url);
  return p;
}
const pageSnoops = new Map();
const wait = (fn, arg, timeout = 10000) => page.waitForFunction(fn, arg, { timeout });
const text = selector => page.evaluate(s => document.querySelector(s)?.innerText ?? '', selector);
const has = async (selector, value) => {
  try { await wait(({ selector, value }) => document.querySelector(selector)?.innerText.includes(value), { selector, value }); }
  catch (error) { throw new Error(`Expected ${selector} to include ${value}; actual: ${redact((await text(selector)).slice(-1200))}`, { cause: error }); }
};
const ready = () => has('#connection', 'Ready · local only');
const button = (label, scope = '') => page.evaluate(({ label, scope }) => {
  const root = scope ? document.querySelector(scope) : document;
  const b = [...root.querySelectorAll('button')].find(e => e.textContent === label && !e.disabled);
  if (!b) throw Error(`Enabled button not found: ${label}`);
  b.click();
}, { label, scope });
const click = async selector => { await wait(s => !!document.querySelector(s), selector); await page.locator(selector).click(); };
const field = (name, value, scope = '') => page.evaluate(({ name, value, scope }) => {
  const el = (scope ? document.querySelector(scope) : document).querySelector(`[name="${name}"]`);
  if (!el) throw Error(`Field not found: ${name}`);
  el.value = value;
  if (el.value !== value && !(el.type === 'datetime-local' && Date.parse(`${el.value}Z`) === Date.parse(`${value}Z`))) throw Error(`Field rejected ${name}: ${el.value}`);
  el.dispatchEvent(new Event('change', { bubbles: true }));
}, { name, value, scope });
const tab = async name => { await click(`[data-view="${name}"]`); await has('#view-title', name[0].toUpperCase() + name.slice(1)); };
const rows = selector => page.evaluate(s => [...document.querySelectorAll(s)].map(e => ({ ...e.dataset })), selector);
const shot = async name => Bun.write(join(evidence, `${name}.png`), await page.screenshot());
const action = async (predicate, fn) => {
  const pending = (pageSnoops.get(page) ?? snoops.at(-1)).waitFor(predicate, { timeoutMs: 15000 });
  await fn();
  return await pending;
};
const endpoint = (path, status = 200) => e => new URL(e.url).pathname === `/api/${path}` && e.status === status;
function parse(entry) { assert(entry.body, 'missing network response body'); return JSON.parse(entry.body); }
const resultStatus = (m, r) => has('[aria-label="Search results"]', `${m} matched · ${r} returned`);
const tableRows = caption => page.evaluate(caption => Object.fromEntries([...([...document.querySelectorAll('table')].find(t => t.caption?.textContent === caption).querySelectorAll('tbody tr'))].map(r => [r.cells[0].innerText, [...r.cells].slice(1).map(c => c.innerText)])), caption);
const dates = async (start, end, scope = '') => { await field('from', start.slice(0, 19), scope); await field('to', end.slice(0, 19), scope); };
const history = async () => browser.cdp.send('Page.getNavigationHistory', {}, await page.resolveSessionId());

async function holdSearchBody() {
  // Keep the real network response; pause only after parsing its body.
  await page.evaluate(() => {
    const originalJSON = Response.prototype.json;
    window.__held = window.__released = false;
    Response.prototype.json = async function (...args) {
      const value = await originalJSON.apply(this, args);
      if (this.url.endsWith('/api/search') && !window.__held) {
        Response.prototype.json = originalJSON;
        window.__held = true;
        await new Promise(resolve => { window.__release = resolve; });
        window.__released = true;
      }
      return value;
    };
  });
}
const releaseSearchBody = async () => {
  await page.evaluate(() => window.__release());
  await wait(() => window.__released);
};

async function browseCases() {
  await caseOf('W01 no-login desktop start and reload', async () => {
    await ready(); await has('[aria-label="Memory results"]', '1–12');
    await has('summary', '15 memories across 2 placements');
    await omowright.emulate(page, 'desktop-1440');
    assert.deepEqual(await page.evaluate(() => [innerWidth, innerHeight]), [1440, 900]);
    await shot('desktop-inventory');
    await page.goto(`${origin}/`); await ready(); await has('[aria-label="Memory results"]', '1–12');
    assert.equal(await page.evaluate(() => document.cookie), '');
  });
  await caseOf('W01 explicit database path disclosure', async () => {
    const pinnedPath = join(realpathSync(dir), 'library.db');
    assert.equal(await page.evaluate(() => document.querySelector('#database-path').hidden), true);
    assert.equal(await page.evaluate(p => document.body.innerText.includes(p), pinnedPath), false);
    const denied = await page.evaluate(async () => {
      const r = await fetch('/api/database-path');
      return { status: r.status, body: await r.json() };
    });
    assert.equal(denied.status, 403); assert.equal(denied.body.code, 'missing_request_proof');
    assert.equal(JSON.stringify(denied.body).includes(pinnedPath), false);
    const pathResponse = await action(endpoint('database-path'), () => button('Show database path'));
    assert.equal(parse(pathResponse).path, pinnedPath);
    await has('#database-path', `Database / ${pinnedPath}`);
    assert.equal(await page.evaluate(() => document.querySelector('#database-path-toggle').getAttribute('aria-expanded')), 'true');
    await shot('desktop-database-path');
    await button('Hide database path');
    await wait(() => document.querySelector('#database-path').hidden);
    assert.equal(await page.evaluate(() => document.querySelector('#database-path-toggle').getAttribute('aria-expanded')), 'false');
    await page.goto(`${origin}/`); await ready();
    assert.equal(await page.evaluate(() => document.querySelector('#database-path').hidden), true);
    assert.equal(await page.evaluate(p => document.body.innerText.includes(p), pinnedPath), false);
  });
  await caseOf('W01 exact high integer link, full long CJK, XSS and clipboard', async () => {
    const row = `[data-memory-id="${HIGH}"][data-placement="universal"]`;
    await click(row);
    await has('article[aria-label="Memory detail"]', 'Full original');
    assert.equal(await page.evaluate(() => location.hash), `#memories/${HIGH}/universal`);
    assert.equal(await text('article[aria-label="Memory detail"] .body-text'), original);
    assert.equal(await page.evaluate(() => !!document.querySelector('#xss-probe') || !!window.__xss), false);
    await browser.cdp.send('Browser.grantPermissions', { origin, permissions: ['clipboardReadWrite', 'clipboardSanitizedWrite'] });
    await button('Copy reference'); await has('[aria-label="Memory detail"]', 'Copied ID and placement only.');
    assert.deepEqual(JSON.parse(await page.evaluate(() => navigator.clipboard.readText())), { id: HIGH, placement: 'universal' });
    await shot('desktop-detail');
    await button('← Back to results');
    await wait(id => document.activeElement?.dataset.memoryId === id, HIGH);
    await page.evaluate(() => history.forward()); await has('[aria-label="Memory detail"]', 'Full original');
    await page.goto(`${origin}/#memories/${HIGH}/universal`); await ready(); await has('[aria-label="Memory detail"]', 'Full original');
    assert.equal(await text('[aria-label="Memory detail"] .body-text'), original);
    const notFound = await action(endpoint(`memories/${HIGH}`, 404), () => page.goto(`${origin}/#memories/${HIGH}/${encodeURIComponent(placement)}`));
    assert.equal(parse(notFound).code, 'not_found'); await has('[aria-label="Memory detail"]', 'Memory not found');
    await page.goto(`${origin}/#memories/01/universal`); await has('[aria-label="Memory detail"]', 'Invalid memory reference');
    await page.goto(`${origin}/#memories`); await has('[aria-label="Memory results"]', '1–12');
    return { high: HIGH, completeCharacters: Array.from(original).length, clipboard: { id: HIGH, placement: 'universal' }, wrongPlacementStatus: notFound.status };
  });
  await caseOf('W01 scoped inventory kind and pagination', async () => {
    await field('placement', 'universal'); await button('Apply filters'); await wait(() => document.querySelectorAll('[data-memory-id]').length === 12 && [...document.querySelectorAll('[data-memory-id]')].every(e => e.dataset.placement === 'universal'));
    const first = await rows('[data-memory-id]'); assert.equal(first.length, 12); assert(first.every(r => r.placement === 'universal'));
    await button('Next'); await has('[aria-label="Memory results"]', '13–14');
    const second = await rows('[data-memory-id]'); assert.equal(second.length, 2); assert(second.every(r => !first.some(f => f.memoryId === r.memoryId)));
    await button('Previous'); await has('[aria-label="Memory results"]', '1–12'); assert.deepEqual(await rows('[data-memory-id]'), first);
    await field('placement', placement); await button('Apply filters'); await has('[aria-label="Memory results"]', '1–1');
    assert.equal((await rows('[data-memory-id]'))[0].placement, placement);
    await field('kind', 'absent-kind'); await button('Apply filters'); await has('[aria-label="Memory results"]', 'No memories here');
    return { first, second };
  });
  await caseOf('W01 search exact counts, budget zero, empty and stale response', async () => {
    await tab('search'); await field('query', query);
    const found = await action(endpoint('search'), () => button('Search library'));
    await resultStatus(2, 2); assert.equal(parse(found).matched_count, 2); assert.equal(found.method, 'POST'); assert.equal(JSON.parse(found.postData).query, query);
    await field('placement', 'universal'); await field('budget', '0'); await button('Search library');
    await resultStatus(1, 0); await has('[aria-label="Search results"]', 'No complete result returned');
    await field('query', 'zzabsentfixture'); await field('budget', ''); await button('Search library'); await resultStatus(0, 0); await has('[aria-label="Search results"]', 'No matches');
    await holdSearchBody();
    await field('placement', ''); await field('query', query);
    await action(endpoint('search'), () => button('Search library')); await wait(() => window.__held);
    await tab('memories'); await tab('search');
    await field('placement', placement); await button('Search library'); await resultStatus(1, 1);
    await releaseSearchBody();
    assert.equal((await rows('[data-memory-id]')).length, 1); assert.equal((await rows('[data-memory-id]'))[0].placement, placement);
    await resultStatus(1, 1);
    assert(!(JSON.stringify(await history())).includes(query));
    await shot('desktop-search');
    return { matched: 2, returned: 2, budgetMatched: 1, budgetReturned: 0, staleIgnored: true };
  });
  await caseOf('H4 locally invalid search rejects an older parsed response', async () => {
    const results = '[aria-label="Search results"]';
    for (const invalid of ['   ', '界'.repeat(1500)]) {
      await holdSearchBody();
      await field('placement', 'universal'); await field('query', query);
      const older = await action(endpoint('search'), () => button('Search library'));
      assert.equal(parse(older).returned_count, 1);
      await wait(() => window.__held);
      await field('placement', placement); await field('query', invalid);
      const snoop = pageSnoops.get(page);
      const searchPosts = () => snoop.peek().filter(endpoint('search')).length;
      const priorPosts = searchPosts();
      await button('Search library'); await has(results, 'Request not accepted');
      await releaseSearchBody();
      assert.match(await text(results), /Request not accepted/);
      assert.equal((await rows(`${results} [data-memory-id]`)).length, 0);
      assert.equal(await page.evaluate(() => location.hash), '#search');
      assert.equal(searchPosts(), priorPosts);
    }
    await shot('desktop-search-invalid-held');
    return { priorResponse: 200, localError: 'invalid_request', invalidUtf8Bytes: 4500, staleRows: 0 };
  });
}

async function activityCases() {
  const results = '[aria-label="Activity results"]', detail = '[aria-label="Operation detail"]';
  await caseOf('W02 visible activity, exact phase and redacted legacy metadata', async () => {
    await tab('activity'); await has(results, '5 in this view');
    const selector = `[data-operation-id="${fixture.first}"]`;
    await field('operation_id', fixture.first); await button('Apply filters'); await has(results, '2 in this view');
    const request = await action(endpoint(`activity/${fixture.first}`), () => click(`${selector}[data-phase="recall"]`));
    await has(detail, 'Matched IDs'); await has(detail, 'Truncated');
    assert.equal(new URL(request.url).searchParams.get('phase'), 'recall');
    const events = parse(request); assert.equal(events.length, 1); assert.equal(events[0].detail.phase, 'recall');
    assert.deepEqual(events[0].detail.metadata.query_terms, []);
    for (const value of [credential, query]) { assert(!request.body.includes(value)); assert(!(await text(detail)).includes(value)); }
    await shot('desktop-activity');
    await button('← Back to operations'); await wait(s => document.activeElement?.matches(s), `${selector}[data-phase="recall"]`);
    await click(`${selector}[data-phase="write"]`); await has(detail, 'Readback and earlier versions: unknown');
    await field('phase', 'recall'); await button('Apply filters'); await has(results, '1 in this view');
    await field('status', 'failed'); await button('Apply filters'); await has(results, 'No activity found');
    for (const [k, v] of [['operation_id', ''], ['phase', ''], ['status', '']]) await field(k, v);
    await button('Apply filters'); await has(results, '5 in this view');
    return { operationId: fixture.first, phases: ['recall', 'write'], redacted: true };
  });
  await caseOf('T01 cross-day metric populations, latency and exact drilldown', async () => {
    await tab('analytics'); await has('main', 'Metric populations');
    await dates(eventStamp(-180000), eventStamp(60000));
    const response = await action(endpoint('analytics'), () => button('Apply window'));
    await has('main', 'Metric populations');
    const data = parse(response); const metrics = data.metrics;
    const expected = { 'Recall success': ['3 / 4', '—', '4 / 4 · 100%', '0'], 'Empty recalls': ['1 / 3', '33.3%', '3 / 3 · 100%', '0'], 'Truncated recalls': ['1 / 2', '50%', '2 / 3 · 66.7%', '1'], 'Failed recalls': ['1 / 4', '—', '4 / 4 · 100%', '0'] };
    const actual = await tableRows('Metric populations');
    for (const [k, v] of Object.entries(expected)) assert.deepEqual(actual[k], v, k);
    assert.deepEqual(await tableRows('Latency (milliseconds)'), { 'Recall latency': ['3', '20', '30'], 'Write latency': ['1', '50', '50'] });
    assert.equal(data.per_category.read.count, 4); assert.equal(data.per_category.write.count, 1);
    assert.equal(metrics.recall_empty.value, 1/3); assert.equal(metrics.recall_truncated.unknown_count, 1);
    await shot('desktop-analytics');
    const drill = '[aria-label="Metric drilldown"]';
    const drillEndpoint = role => e => endpoint('activity')(e) && new URL(e.url).searchParams.get('role') === role;
    const drillRows = async (role, expectedIds, fn) => {
      const entry = await action(drillEndpoint(role), fn);
      const d = parse(entry); assert.deepEqual(d.items.map(x => x.operation_id).sort(), [...expectedIds].sort());
      await wait(({ drill, n }) => document.querySelector(drill).querySelectorAll('[data-operation-id]').length === n, { drill, n: expectedIds.length });
      assert.deepEqual((await rows(`${drill} [data-operation-id]`)).map(x => x.operationId).sort(), [...expectedIds].sort());
      assert.equal(new URL(entry.url).searchParams.get('revision'), data.snapshot.revision);
    };
    await drillRows('numerator', [fixture.empty], () => button('Empty recalls', 'figure'));
    await drillRows('denominator', [fixture.first, fixture.second, fixture.empty], () => field('role', 'denominator'));
    await button('Close drilldown');
    await drillRows('numerator', [fixture.first], () => button('Truncated recalls', 'figure'));
    await drillRows('unknown', [fixture.second], () => field('role', 'unknown'));
    await click(`${drill} [data-operation-id="${fixture.second}"]`); await has(detail, 'Receipt and warnings: unknown.');
    await shot('desktop-drilldown');
    return { metrics: actual, latency: await tableRows('Latency (milliseconds)'), snapshot: data.snapshot, duplicateIgnored: fixture.duplicateIgnored };
  });
  await caseOf('T01 revision mismatch refresh and no-data unknown denominators', async () => {
    const before = snapshot();
    sql(c => { const row = c.query('SELECT event_json FROM activity_events WHERE operation_id=? AND phase=?').get(fixture.second, 'recall'); const e = JSON.parse(row.event_json); e.elapsed_ms = 21; c.run('UPDATE activity_events SET event_json=? WHERE operation_id=? AND phase=?', [JSON.stringify(e), fixture.second, 'recall']); });
    const changed = await action(endpoint('activity', 409), () => field('role', 'denominator'));
    assert.equal(parse(changed).code, 'snapshot_changed'); await has('main', 'Counts refreshed.');
    assert.equal(await page.evaluate(() => document.querySelector('[aria-label="Metric drilldown"]').hidden), true);
    assert.deepEqual((await tableRows('Latency (milliseconds)'))['Recall latency'], ['3', '21', '30']);
    // Restore the synthetic writer row, then prove all tables match the original snapshot.
    sql(c => { const old = before.tables.activity_events.map(JSON.parse).find(x => x.operation_id === fixture.second); c.run('UPDATE activity_events SET event_json=? WHERE operation_id=? AND phase=?', [old.event_json, fixture.second, 'recall']); });
    unchanged(before, 'after-revision-test');
    await dates(eventStamp(-86400000-3600000), eventStamp(-86400000)); await button('Apply window');
    await has('main', 'No activity in this window');
    assert.deepEqual((await tableRows('Metric populations'))['Empty recalls'], ['0 / 0', '—', '0 / 0 · —', '0']);
    assert.deepEqual((await tableRows('Latency (milliseconds)'))['Recall latency'], ['0', '—', '—']);
    await shot('desktop-no-data');
    await button('Last 7 days'); await has('main', 'Metric populations');
  });
}

async function categoryCoverage() {
  await caseOf('H6 phase row totals and observed category coverage', async () => {
    await tab('analytics'); await has('main', 'Metric populations');
    await dates(eventStamp(-180000), eventStamp(60000));
    const data = parse(await action(endpoint('analytics'), () => button('Apply window')));
    await has('main', 'Metric populations');
    assert.equal(new Set([fixture.first, fixture.second, fixture.empty, fixture.failed, fixture.write]).size, 4);
    assert.deepEqual(await page.evaluate(() => [...document.querySelectorAll('.stat')].map(e => e.innerText.replace(/\s+/g, ' '))),
      ['5 Visible phase rows', '4 Read-category events', '1 Write-category events']);
    const read = { count: 4, min_ms: midnight - 120000, max_ms: midnight + 30000 };
    const write = { count: 1, min_ms: midnight - 150000, max_ms: midnight - 150000 };
    assert.deepEqual(data.per_category, { read, write });
    const utc = ms => new Date(ms).toISOString().replace('T', ' ').replace('Z', ' UTC');
    const observed = await tableRows('Observed coverage by category');
    assert.deepEqual(observed, { Reads: ['4', utc(read.min_ms), utc(read.max_ms)],
      Writes: ['1', utc(write.min_ms), utc(write.max_ms)] });
    const coverageShot = async name => {
      await page.evaluate(() => [...document.querySelectorAll('caption')]
        .find(e => e.textContent === 'Observed coverage by category').scrollIntoView({ block: 'center' }));
      await shot(name);
    };
    await coverageShot('desktop-analytics-coverage');
    await dates(eventStamp(-86400000-3600000), eventStamp(-86400000)); await button('Apply window');
    await has('main', 'No activity in this window');
    const empty = await tableRows('Observed coverage by category');
    assert.deepEqual(empty, { Reads: ['0', 'Unknown', 'Unknown'], Writes: ['0', 'Unknown', 'Unknown'] });
    await coverageShot('desktop-analytics-coverage-unknown');
    await button('Last 7 days'); await has('main', 'Metric populations');
    return { phaseRows: 5, distinctOperationIds: 4, observed, empty };
  });
}

async function injectionReference() {
  await caseOf('M3 typed injection reference opens exact current memory', async () => {
    const clone = join(dir, 'injection-reference.db');
    sql(c => c.run('VACUUM INTO ?', [clone]));
    sql(c => {
      const r = c.query('SELECT event_json, started_at_ms, recorded_at FROM activity_events WHERE operation_id=? AND phase=?').get(fixture.first, 'recall');
      const event = JSON.parse(r.event_json);
      const args = { id: HIGH, placement: 'universal', content_hash: hash(original) };
      event.receipt = null;
      event.detail = { phase: 'injection_prepared', metadata: { status: 'ok', injected_ids: [HIGH], cache_hit: false,
        references: [{ ...args, completeness: 'full', read: { tool: 'memocap_read', arguments: args } }],
        discovery: { kind: 'library' }, truncated: false } };
      // The database stores typed i64 numbers; never round-trip them through JS Number.
      const encoded = JSON.stringify(event).replaceAll(JSON.stringify(HIGH), HIGH);
      c.run('INSERT INTO activity_events(operation_id,phase,category,started_at_ms,recorded_at,event_json) VALUES(?,?,?,?,?,?)',
        [event.operation_id, event.detail.phase, 'read', r.started_at_ms, r.recorded_at, encoded]);
    }, clone);
    const before = snapshot(clone);
    page = await newPage(await startServer(clone)); await ready(); await tab('activity');
    const detail = '[aria-label="Operation detail"]';
    const entry = await action(endpoint(`activity/${fixture.first}`),
      () => click(`[data-operation-id="${fixture.first}"][data-phase="injection_prepared"]`));
    await has(detail, 'Injection prepared');
    const [event] = parse(entry);
    assert.equal(event.detail.metadata.references[0].id, HIGH);
    const link = `${detail} a[href="#memories/${HIGH}/universal"]`;
    assert.equal(await text(link), `Open current memory ${HIGH} · universal`);
    await shot('desktop-injection-reference');
    await click(link);
    await has('#view-title', 'Memories');
    await has('main', '原文末尾。');
    assert.deepEqual(snapshot(clone), before);
    return { id: HIGH, placement: 'universal', phase: 'injection_prepared' };
  });
}

async function previewRange() {
  await button('Preview cleanup…');
  await dates(from, to, 'dialog');
  const entry = await action(endpoint('activity/cleanup/preview'), () => button('Preview range', 'dialog'));
  await has('dialog', 'Projected physical rows remaining');
  const p = parse(entry);
  assert.equal(p.count, 2); assert.equal(p.visible_count, 2); assert.equal(p.remaining, 3);
  assert.equal(Date.parse(p.from), Date.parse(from)); assert.equal(Date.parse(p.to), Date.parse(to));
  assert.equal(p.aggregate_before.per_category.read.count, 4); assert.equal(p.aggregate_after.per_category.read.count, 2);
  assert.deepEqual(await tableRows('Projected visible statistics'), { Reads: ['4', '2'], Writes: ['1', '1'], Write: ['1', '1'], Recall: ['4', '2'] });
  return { ...p, page_id: JSON.parse(entry.postData).page_id };
}
const confirmBody = p => ({ page_id: p.page_id, preview_id: p.preview_id, from: p.from, to: p.to, confirmation: true });
async function authenticPost(path, body, proof = true) {
  return page.evaluate(async ({ path, body, proof }) => {
    const bootstrap = await fetch('/api/bootstrap', { headers: { 'X-Memocap-Request': '1' } }).then(r => r.json());
    const headers = { 'Content-Type': 'application/json', 'X-Memocap-Request': '1' };
    if (proof) headers['X-Memocap-CSRF'] = bootstrap.csrf;
    const r = await fetch(`/api/${path}`, { method: 'POST', headers, body: JSON.stringify(body) });
    return { status: r.status, body: await r.json() };
  }, { path, body, proof });
}

async function cleanupCases() {
  await tab('activity'); await has('[aria-label="Activity results"]', '5 in this view');
  await caseOf('W02 preview cancellation and missing POST CSRF proof', async () => {
    const p = await previewRange(); await shot('desktop-cleanup-preview'); unchanged(baseline, 'after-preview');
    const denied = await authenticPost('activity/cleanup/confirm', confirmBody(p), false);
    assert.equal(denied.status, 403); assert.equal(denied.body.code, 'invalid_csrf');
    unchanged(baseline, 'after-missing-csrf');
    const cancel = await action(endpoint('activity/cleanup/cancel'), () => button('Cancel preview', 'dialog'));
    assert.equal(parse(cancel).cancelled, true); await has('main', 'Preview canceled. No activity was deleted.');
    unchanged(baseline, 'after-cancel');
    return { count: p.count, remaining: p.remaining, csrfDenied: denied.status };
  });
  await caseOf('W02 stale preview after independent activity change', async () => {
    await previewRange();
    const old = baseline.tables.activity_events.map(JSON.parse).find(x => x.operation_id === fixture.second);
    const edited = JSON.parse(old.event_json); edited.elapsed_ms++;
    sql(c => c.run('UPDATE activity_events SET event_json=? WHERE sequence=?', [JSON.stringify(edited), BigInt(old.sequence)]));
    const changed = snapshot();
    const denied = await action(endpoint('activity/cleanup/confirm', 409), () => button('Confirm deletion', 'dialog'));
    assert.equal(parse(denied).code, 'stale'); await has('dialog', 'Preview no longer valid');
    unchanged(changed, 'after-stale-confirm'); await shot('desktop-cleanup-stale');
    await button('Cancel', 'dialog');
    sql(c => c.run('UPDATE activity_events SET event_json=? WHERE sequence=?', [old.event_json, BigInt(old.sequence)]));
    unchanged(baseline, 'after-stale-restore');
    return { status: denied.status };
  });
  await caseOf('W02 confirm exact inclusive/exclusive range and independent readback', async () => {
    const p = await previewRange();
    const result = parse(await action(endpoint('activity/cleanup/confirm'), () => button('Confirm deletion', 'dialog')));
    assert.equal(result.deleted, 2); assert.equal(result.readback_count, 3); assert.equal(result.readback_unknown, false);
    await has('main', 'Deleted 2 activity rows. Readback: 3 physical rows remain.');
    await has('[aria-label="Activity results"]', '3 in this view');
    const expected = { ...baseline, tables: { ...baseline.tables, activity_events: baseline.tables.activity_events.filter(x => { const row = JSON.parse(x); return !(Number(row.started_at_ms) >= Date.parse(from) && Number(row.started_at_ms) < Date.parse(to)); }) } };
    const after = snapshot(); storeSnapshot('after-confirm', after); assert.deepEqual(after, expected);
    await shot('desktop-cleanup-confirmed');
    await tab('analytics'); await has('main', 'Metric populations');
    assert.deepEqual((await tableRows('Metric populations'))['Empty recalls'], ['1 / 1', '100%', '1 / 1 · 100%', '0']);
    await shot('desktop-analytics-after-cleanup');
    return { from: p.from, to: p.to, deleted: result.deleted, remaining: result.readback_count, coreLedgerBackupUnchanged: true };
  });
}

async function twoTabCleanup() {
  await caseOf('H5 independent cleanup previews in two Chromium tabs', async () => {
    const clone = join(dir, 'two-tabs.db');
    sql(c => c.run('VACUUM INTO ?', [clone]));
    const cloneOrigin = await startServer(clone);
    const before = snapshot(clone);
    page = await newPage(cloneOrigin);
    const first = page;
    await ready(); await tab('activity');
    const a = await previewRange();
    page = await newPage(cloneOrigin);
    await ready(); await tab('activity');
    const b = await previewRange();
    assert.notEqual(a.preview_id, b.preview_id);
    const wrongPage = await authenticPost('activity/cleanup/confirm', { ...confirmBody(a), page_id: b.page_id });
    assert.equal(wrongPage.status, 409); assert.equal(wrongPage.body.code, 'stale');
    const wrongCancel = await authenticPost('activity/cleanup/cancel', { page_id: b.page_id, preview_id: a.preview_id });
    assert.equal(wrongCancel.status, 409); assert.equal(wrongCancel.body.code, 'stale');
    const canceled = await action(endpoint('activity/cleanup/cancel'), () => button('Cancel preview', 'dialog'));
    await has('main', 'Preview canceled. No activity was deleted.');
    const stale = await authenticPost('activity/cleanup/confirm', confirmBody(b));
    assert.equal(stale.status, 409); assert.equal(stale.body.code, 'stale');
    assert.deepEqual(snapshot(clone), before);
    page = first;
    const confirmed = await action(endpoint('activity/cleanup/confirm'), () => button('Confirm deletion', 'dialog'));
    assert.equal(parse(confirmed).deleted, 2);
    await has('main', 'Deleted 2 activity rows. Readback: 3 physical rows remain.');
    for (const id of [a.page_id, b.page_id]) assert.match(id, /^[0-9a-f-]{36}$/);
    assert.notEqual(a.page_id, b.page_id);
    assert.equal(JSON.parse(canceled.postData).page_id, b.page_id);
    assert.equal(JSON.parse(confirmed.postData).page_id, a.page_id);
    const after = snapshot(clone);
    const retained = before.tables.activity_events.filter(x => {
      const start = Number(JSON.parse(x).started_at_ms);
      return start < Date.parse(from) || start >= Date.parse(to);
    });
    assert.deepEqual(after, { ...before, tables: { ...before.tables, activity_events: retained } });
    await shot('desktop-cleanup-two-tabs-confirmed');
    return { distinctPages: true, wrongPage: wrongPage.status, wrongCancel: wrongCancel.status, stale: stale.status, deleted: 2 };
  });
}

// Start the real five-minute server TTL before other independent checks run.
async function startExpiry() {
  const clone = join(dir, 'expiry.db');
  // SQLite's own consistent copy includes committed WAL content; the copy is
  // independently readable even before starting its server.
  sql(c => c.run('VACUUM INTO ?', [clone]));
  sql(c => c.exec('PRAGMA journal_mode=DELETE'), clone);
  const before = snapshot(clone);
  page = await newPage(await startServer(clone)); await omowright.emulate(page, 'desktop-1440'); await ready(); await tab('activity');
  await has('[aria-label="Activity results"]', '5 in this view');
  const preview = await previewRange();
  const p = page;
  const expired = p.waitForFunction(() => document.querySelector('dialog')?.innerText.includes('Preview no longer valid'), undefined, { timeout: 330000 });
  expired.catch(() => {}); // awaited by finishExpiry even if the timer fails early
  expiryCase = { p, clone, before, preview, expired };
}
async function finishExpiry() {
  await caseOf('W02 real 5-minute expiry and expired confirmation refusal', async () => {
    const { p, clone, before, preview, expired } = expiryCase;
    page = p; await expired;
    assert(Date.now() >= Date.parse(preview.expires_at));
    assert.equal(await page.evaluate(() => [...document.querySelectorAll('dialog button')].some(b => b.textContent === 'Confirm deletion')), false);
    const denied = await authenticPost('activity/cleanup/confirm', confirmBody(preview));
    assert.equal(denied.status, 409); assert.equal(denied.body.code, 'stale');
    const after = snapshot(clone); storeSnapshot('expired-before', before); storeSnapshot('expired-after', after); assert.deepEqual(after, before);
    await shot('desktop-cleanup-expired');
    return { expiresAt: preview.expires_at, observedAt: new Date().toISOString(), status: denied.status };
  });
}

async function rawHost() {
  const port = Number(new URL(origin).port);
  return new Promise((resolve, reject) => {
    const socket = createConnection({ host: '127.0.0.1', port });
    let response = '';
    socket.setTimeout(5000, () => socket.destroy(Error('Host probe timed out')));
    socket.on('error', reject);
    socket.on('data', bytes => { response += bytes.toString(); });
    socket.on('end', () => resolve(response));
    socket.on('connect', () => socket.write(`GET /api/bootstrap HTTP/1.1\r\nHost: malicious.invalid:${port}\r\nSec-Fetch-Site: same-origin\r\nX-Memocap-Request: 1\r\nConnection: close\r\n\r\n`));
  });
}

async function securityCases() {
  // A fresh valid preview makes denial meaningful: it would delete real fixture rows with valid proof.
  const trusted = page;
  await tab('activity'); await has('[aria-label="Activity results"]', '5 in this view');
  const preview = await previewRange();
  for (const host of ['127.0.0.1', 'localhost']) {
    await caseOf(`W01/W02 hostile ${host} independent loopback origin`, async () => {
      const attacker = Bun.serve({ hostname: host, port: 0, fetch() { return new Response('<!doctype html><title>Isolated hostile origin</title><main>Attack probe</main>', { headers: { 'Content-Type': 'text/html' } }); } });
      attackers.push(attacker);
      const attackerOrigin = `http://${host}:${attacker.port}`;
      assert.notEqual(new URL(origin).port, String(attacker.port));
      page = await newPage(attackerOrigin);
      const result = await page.evaluate(async ({ origin, body }) => {
        const attempt = async (url, options) => {
          try { const r = await fetch(url, options); return { readable: true, status: r.status, body: await r.text() }; }
          catch (e) { return { readable: false, name: e.name }; }
        };
        const read = await attempt(`${origin}/api/memories`);
        const boot = await attempt(`${origin}/api/bootstrap`, { headers: { 'X-Memocap-Request': '1' } });
        const post = await attempt(`${origin}/api/activity/cleanup/confirm`, { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Memocap-Request': '1' }, body: JSON.stringify(body) });
        const simplePost = await attempt(`${origin}/api/activity/cleanup/confirm`, { method: 'POST', body: JSON.stringify(body), headers: { 'Content-Type': 'text/plain' } });
        const frame = document.createElement('iframe'); frame.name = 'attack-target';
        const load = new Promise(resolve => { frame.onload = resolve; }); frame.src = `${origin}/`; document.body.append(frame); await load;
        let frameReadable = false; try { frameReadable = !!frame.contentWindow.document.querySelector('#view'); } catch {}
        const form = document.createElement('form'); form.method = 'POST'; form.action = `${origin}/api/activity/cleanup/confirm`; form.target = frame.name;
        for (const [key, value] of Object.entries(body)) { const input = document.createElement('input'); input.name = key; input.value = value; form.append(input); }
        document.body.append(form); const submitted = new Promise(resolve => { frame.onload = resolve; }); form.submit(); await submitted;
        let formReadable = false; try { formReadable = !!frame.contentWindow.document.body; } catch {}
        return { read, boot, post, simplePost, frameReadable, formReadable, attacker: location.origin };
      }, { origin, body: confirmBody(preview) });
      for (const k of ['read', 'boot', 'post', 'simplePost']) assert.equal(result[k].readable, false, k);
      assert.equal(result.frameReadable, false); assert.equal(result.formReadable, false);
      assert.equal(result.attacker, attackerOrigin);
      unchanged(baseline, `after-attack-${host}`);
      await shot(`attack-${host}`);
      return result;
    });
  }
  await caseOf('W01 forged Host and same-origin API without proof', async () => {
    const response = await rawHost(); assert.match(response, /^HTTP\/1.1 403/); assert(response.includes('invalid_host'));
    page = trusted;
    const denied = await page.evaluate(async () => { const r = await fetch('/api/memories'); return { status: r.status, body: await r.json() }; });
    assert.equal(denied.status, 403); assert.equal(denied.body.code, 'missing_request_proof');
    await button('Cancel preview', 'dialog'); await has('main', 'Preview canceled. No activity was deleted.');
    unchanged(baseline, 'after-host-and-proof');
    return { host: 403, proof: denied.status };
  });
}

async function mobileCases() {
  await caseOf('W01 390×844 mobile reload, all tabs and exact record', async () => {
    page = await newPage(origin); await omowright.emulate(page, 'iphone-14');
    assert.deepEqual(await page.evaluate(() => [innerWidth, innerHeight]), [390, 844]);
    await ready(); await has('[aria-label="Memory results"]', '1–12');
    await shot('mobile-inventory');
    await page.goto(`${origin}/`); await ready(); await has('[aria-label="Memory results"]', '1–12');
    await click(`[data-memory-id="${HIGH}"]`); await has('[aria-label="Memory detail"]', 'Full original');
    assert.equal(await text('[aria-label="Memory detail"] .body-text'), original);
    await shot('mobile-detail'); await button('← Back to results');
    await tab('search'); await field('query', query); await button('Search library'); await resultStatus(2, 2); await shot('mobile-search');
    await tab('activity'); await has('[aria-label="Activity results"]', '5 in this view'); await shot('mobile-activity');
    await tab('analytics'); await has('main', 'Metric populations'); await shot('mobile-analytics');
    await tab('inbox'); await has('main', 'No proposals here'); await shot('mobile-inbox');
    assert.equal(await page.evaluate(() => document.querySelectorAll('[data-view]').length), 5);
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    unchanged(baseline, 'after-mobile');
    return { viewport: [390, 844], tabs: 5 };
  });
}

async function errorCases() {
  const missing = join(dir, 'missing.db'), upgrade = join(dir, 'upgrade.db'), corrupt = join(dir, 'corrupt.db'), unreadable = join(dir, 'unreadable.db');
  copyFileSync(join(repo, 'tests/fixtures/v011/empty.sqlite'), upgrade);
  assert.deepEqual(sql(c => c.query('SELECT major,minor FROM schema_metadata').get(), upgrade, true), { major: 2n, minor: 3n });
  writeFileSync(corrupt, 'not a sqlite database'); copyFileSync(db, unreadable);
  for (const [path, code, title, status] of [[missing, 'not_initialized', 'Library not initialized', 200], [upgrade, 'upgrade_needed', 'Library upgrade required', 200], [corrupt, 'corrupt', 'Library could not be read safely', 503], [unreadable, 'unavailable', 'Library unavailable or access denied', 503]]) {
    await caseOf(`W01 real database error ${code}`, async () => {
      const before = existsSync(path) ? fileHash(path) : null;
      if (path === unreadable) chmodSync(path, 0);
      try {
        page = await newPage(await startServer(path));
        await has('main', title); await has('#connection', 'Library not ready');
        const response = pageSnoops.get(page).peek().find(endpoint('status', status)); assert(response, `Missing status ${status}`);
        const body = parse(response); assert.equal(body.readiness ?? body.code, code);
        assert(!response.body.includes(dir)); await shot(`error-${code}`);
      } finally { if (path === unreadable) chmodSync(path, 0o600); }
      assert.equal(existsSync(path) ? fileHash(path) : null, before);
      return { code, status, unchanged: true };
    });
  }
  page = await newPage(origin); await ready(); await tab('search');
  await caseOf('W01 real search network-error distinct from empty results', async () => {
    const routes = omowright.createRoutes(page);
    await routes.route('**/api/search', route => route.abort());
    try { await field('query', query); await button('Search library'); await has('[aria-label="Search results"]', 'Local service unreachable'); await shot('desktop-search-error'); }
    finally { await routes.dispose(); }
    await button('Try again'); await resultStatus(2, 2);
  });
}

async function auditNetwork() {
    const entries = snoops.flatMap(snoop => snoop.peek());
    for (const entry of entries) if (new URL(entry.url).pathname === '/api/bootstrap' && entry.status === 200 && entry.body) {
      const token = parse(entry).csrf; assert.equal(typeof token, 'string'); assert(token.length > 0); secrets.add(token);
    }
    assert(secrets.size > 3, 'No CSRF tokens captured');
    const allowed = new Set([...servers.map(s => s.origin), ...attackers.map(a => `http://${a.hostname}:${a.port}`)]);
    const summary = entries.map(e => {
      const url = new URL(e.url);
      for (const secret of secrets) assert(!e.url.includes(secret), 'Secret in browser URL');
      // Chromium's native datetime-local control loads an inline calendar SVG.
      // A data image with no remote address is not a network destination.
      const inlineImage = /^data:image\/svg\+xml;base64,[A-Za-z0-9+/=]+$/.test(e.url) && e.method === 'GET' && e.status === 200 && !e.remoteIPAddress;
      assert(inlineImage || allowed.has(url.origin), `Unexpected network URL ${redact(e.url)}`);
      if (e.remoteIPAddress) assert(['127.0.0.1', '::1', '[::1]'].includes(e.remoteIPAddress), 'Non-loopback response');
      return { url: inlineImage ? 'data:image/svg+xml;base64,[inline]' : e.url, method: e.method, status: e.status, failed: e.failed, remoteIPAddress: e.remoteIPAddress, bodyBytes: e.encodedDataLength, inlineImage };
    });
    for (const p of pageSnoops.keys()) {
      const h = await browser.cdp.send('Page.getNavigationHistory', {}, await p.resolveSessionId());
      for (const secret of secrets) assert(!JSON.stringify(h).includes(secret), 'Secret in navigation history');
    }
    const searches = entries.filter(e => new URL(e.url).pathname === '/api/search' && e.status === 200); assert(searches.length > 0);
    assert(searches.every(e => e.method === 'POST' && !new URL(e.url).search)); assert(searches.some(e => e.postData?.includes(query)));
    save('network-summary.json', summary);
    return { requests: entries.length, inlineImages: summary.filter(e => e.inlineImage).length, searchPosts: searches.length, histories: pageSnoops.size, origins: [...allowed], csrfTokensChecked: secrets.size - 3 };
}

async function privacyCases() {
  await caseOf('W01/W02 network, navigation history and server logs privacy', async () => {
    const summary = await auditNetwork();
    for (const server of servers) { server.child.kill(); await server.child.exited; await server.rest; const log = await server.err; for (const secret of secrets) assert(!log.includes(secret) && !server.output.includes(secret), 'Secret in native server logs'); }
    save('privacy.json', { ...summary, logsChecked: servers.length });
    return summary;
  });
}

try {
  fixture = await createFixture();
  copyFileSync(db, backup);
  baseline = snapshot();
  storeSnapshot('baseline', baseline);
  origin = await startServer();
  const entry = join(skill, 'scripts/omowright.mjs');
  ({ omowright } = await (await import(pathToFileURL(entry).href)).loadOmowright());
  const browserPath = omowright.detectBrowsers().find(b => b.installed)?.binary;
  assert(browserPath, 'No installed owned Chromium');
  browser = await omowright.connectPipe({ browserPath, storageRoot: dir,
    browserArgs: ['--headless', '--no-first-run', '--disable-background-networking', '--disable-sync', '--disable-component-update', '--disable-default-apps', '--no-default-browser-check', '--proxy-server=127.0.0.1:1', '--proxy-bypass-list=127.0.0.1;localhost'] });
  save('provenance.json', { candidate: git('rev-parse', 'HEAD'), binarySha256: fileHash(binary), harnessSha256: fileHash(fileURLToPath(import.meta.url)), browserPath, entry, browser: await browser.cdp.send('Browser.getVersion'), bun: Bun.version, platform: process.platform, arch: process.arch });
  await startExpiry();
  page = await newPage(origin);
  await browseCases();
  unchanged(baseline, 'after-browse');
  await activityCases();
  await categoryCoverage();
  unchanged(baseline, 'after-analytics');
  await securityCases();
  await mobileCases();
  await errorCases();
  unchanged(baseline, 'after-errors');
  await twoTabCleanup();
  await injectionReference();
  page = await newPage(origin); await ready();
  await cleanupCases();
  await auditNetwork();
  await finishExpiry();
  await privacyCases();
} catch (error) {
  save('failure.txt', redact(error.stack));
  if (page) await shot('failure');
  throw error;
} finally {
  if (browser) await browser.close();
  for (const server of servers) { server.child.kill(); await server.child.exited; await server.rest; }
  for (const attacker of attackers) attacker.stop(true);
  rmSync(dir, { recursive: true, force: true });
}
