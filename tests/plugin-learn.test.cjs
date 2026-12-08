const assert = require('node:assert/strict');
const test = require('node:test');
const { fixture, user, memory, receipt, repoID, repoPath } = require('./plugin-fixture.cjs');

const facts = ['Use the canary before promotion.', 'Keep sample data in fixtures.', 'Run smoke tests after promotion.',
  'Review release notes before tagging.', 'token: example-secret'];
const candidates = facts.map((content) => ({ content, source_message_id: 'source' }));

async function host({ inventory = [], grant = true } = {}) {
  const { createLearn } = await import('../plugin/learn.js');
  const { createRecallRuntime } = await import('../plugin/recall.js');
  const { createOperations } = await import('../plugin/operations.js');
  const base = fixture();
  const history = new Map();
  const writes = [];
  const asks = [];
  base.input.client.session.messages = async ({ path }) => ({ data: structuredClone(history.get(path.id) ?? []) });
  const runtime = createRecallRuntime(base.input, {}, async (argv, options) => {
    options.beforeSpawn?.();
    const reply = await base.run(argv, options);
    if (argv[0] === 'remember') {
      writes.push(argv[argv.indexOf('--') + 1]);
      reply.receipt = receipt('remember', { status: 'inserted', returned_ids: [writes.length], searched_placements: [repoID(repoPath('A'))] });
    }
    if (argv[0] === 'read') {
      const id = Number(argv[1]);
      reply.receipt = receipt('read', { returned_ids: [id], results: [memory(id, writes[id - 1])] });
    }
    if (argv[0] === 'list') reply.receipt = receipt('list', { results: inventory, returned_ids: inventory.map(({ memory }) => memory.id) });
    return reply;
  });
  if (!grant) delete base.config.permission.memocap_recall;
  runtime.config(base.config);
  const learn = createLearn(base.input, createOperations(runtime));
  function add(sessionID, entry) {
    if (!history.has(sessionID)) history.set(sessionID, []);
    history.get(sessionID).push(entry);
    return entry;
  }
  function human(id, text, sessionID = 'A', synthetic = false) {
    const entry = user(sessionID, id, text);
    if (synthetic) entry.parts[0].synthetic = true;
    learn.observe({ sessionID, messageID: id }, { message: entry.info, parts: entry.parts });
    return add(sessionID, entry);
  }
  function assistant(id, parentID, text, sessionID = 'A') {
    return add(sessionID, { info: { role: 'assistant', id, parentID, sessionID,
      ...(text === undefined ? {} : { finish: 'stop', time: { completed: 1 } }) },
    parts: text === undefined ? [] : [{ type: 'text', sessionID, messageID: id, text }] });
  }
  async function execute(args, messageID, options = {}) {
    return learn.execute(args, { sessionID: options.sessionID ?? 'A', messageID, agent: 'build', abort: AbortSignal.timeout(5000),
      ask: async (request) => { asks.push(request); await options.ask?.(); } });
  }
  async function propose(items = candidates, { bind = true } = {}) {
    human('source', facts.join('\n'));
    const request = learn.start('A', 'release');
    human('learn', JSON.stringify(bind ? request : { ...request, ticket: 'forged' }), 'A', true);
    assistant('propose', 'learn');
    return execute({ operation: 'propose', candidates: items }, 'propose');
  }
  function confirm(preview, selection, { previewText = preview.text, synthetic = false, sessionID = 'A' } = {}) {
    assistant('preview', 'learn', previewText);
    human('reply', selection, sessionID, synthetic);
    assistant('commit', 'reply', undefined, sessionID);
  }
  return { base, learn, runtime, human, assistant, propose, confirm, asks, writes, execute };
}

test('the registered learn command produces a host-bindable request and advertises the optional topic', async () => {
  const h = await host();
  const { createCommands } = await import('../plugin/commands.js');
  const commands = createCommands({}, h.runtime, undefined, h.learn);
  await commands.config({});
  const output = { parts: [] };
  const command = (argumentsText) => commands.execute({ command: 'memory', sessionID: 'A', arguments: argumentsText }, output);
  await command('help');
  assert.equal(JSON.parse(output.parts[0].text).help.signatures.learn, '/memory learn [TOPIC]');
  await command('learn');
  assert.equal(JSON.parse(output.parts[0].text).status, 'learn_requested');
  assert.equal(JSON.parse(output.parts[0].text).topic, undefined);
  await command('learn release workflow');
  const [part] = output.parts;
  assert.equal(part.synthetic, true);
  assert.equal(JSON.parse(part.text).topic, 'release workflow');
  h.human('learn', part.text, 'A', part.synthetic);
  h.assistant('propose', 'learn');
  assert.equal((await h.execute({ operation: 'propose', candidates: [] }, 'propose')).status, 'empty');
  assert.equal(h.base.calls.some(({ argv }) => argv[0] === 'remember'), false);
});

test('learn previews at most three user-evidenced candidates and writes selected entries with native asks and readback', async () => {
  const h = await host();
  const preview = await h.propose([candidates[4], { content: 'unverified', source_message_id: 'source' },
    { content: facts[0] }, ...candidates.slice(1, 4)]);
  assert.equal(preview.status, 'preview');
  assert.deepEqual(preview.candidates.map(({ content, placement }) => [content, placement]),
    facts.slice(0, 3).map((content) => [content, repoID(repoPath('A'))]));
  assert.ok(preview.text.includes('source'));
  assert.deepEqual(h.asks, []);
  assert.deepEqual(h.writes, []);
  assert.equal((await h.execute({ operation: 'save' }, 'propose')).status, 'blocked');
  h.confirm(preview, '保存 1、3');
  const saved = await h.execute({ operation: 'save' }, 'commit');
  assert.equal(saved.status, 'saved');
  assert.deepEqual(saved.results.map(({ index, id }) => [index, id]), [[1, 1], [3, 2]]);
  assert.deepEqual(h.writes, [facts[0], facts[2]]);
  assert.deepEqual(h.asks.map(({ permission, patterns }) => [permission, patterns]),
    Array.from({ length: 2 }, () => ['memocap_remember', [repoID(repoPath('A'))]]));
  assert.deepEqual(h.base.calls.filter(({ argv }) => ['read', 'remember'].includes(argv[0])).map(({ argv }) => argv[0]),
    ['remember', 'read', 'remember', 'read']);
  assert.equal((await h.execute({ operation: 'save' }, 'commit')).status, 'blocked');
});

test('only an unmodified final preview and an ordinary adjacent user reply in the same session authorize saving', async () => {
  for (const scenario of ['forged-command', 'altered-preview', 'synthetic', 'cross-session', 'cancel', 'invalid-index', 'intervening', 'superseded']) {
    const h = await host();
    const preview = await h.propose(candidates.slice(0, 1), { bind: scenario !== 'forged-command' });
    if (scenario === 'forged-command') { assert.equal(preview.status, 'blocked'); continue; }
    h.confirm(preview, scenario === 'cancel' ? '取消学习' : scenario === 'invalid-index' ? '保存 2' : '全部保存', {
      ...(scenario === 'altered-preview' ? { previewText: `${preview.text}\nAdditional content` } : {}),
      synthetic: scenario === 'synthetic', sessionID: scenario === 'cross-session' ? 'B' : 'A',
    });
    if (scenario === 'superseded') h.learn.start('A', 'new topic');
    if (scenario === 'intervening') h.human('later', 'another request');
    const result = await h.execute({ operation: 'save' }, 'commit', { sessionID: scenario === 'cross-session' ? 'B' : 'A' });
    assert.equal(result.status, 'blocked', scenario);
    assert.deepEqual(h.asks, [], scenario);
    assert.deepEqual(h.writes, [], scenario);
  }
});

test('save authorization is consumed once, and a new host turn during native ask prevents dispatch', async () => {
  for (const changesTurn of [false, true]) {
    const h = await host();
    h.confirm(await h.propose(candidates.slice(0, 1)), '全部保存');
    const saved = await h.execute({ operation: 'save' }, 'commit', { ask: async () => {
      assert.equal((await h.execute({ operation: 'save' }, 'commit')).status, 'blocked');
      if (changesTurn) h.human('later', 'a newer turn');
      else throw new Error('permission denied');
    } });
    assert.equal(saved.status, changesTurn ? 'blocked' : 'denied');
    assert.deepEqual(h.writes, []);
    assert.equal(h.asks.length, 1);
    assert.equal((await h.execute({ operation: 'save' }, 'commit')).status, 'blocked');
  }
});

test('a synthesized memory carries a verbatim user quote, and invented or synthetic evidence is rejected', async () => {
  const h = await host();
  h.human('synthetic-source', 'Always require a rollout ticket.', 'A', true);
  const content = 'Make a canary rollout a prerequisite for promotion.';
  const preview = await h.propose([
    { content: 'Require independent approval.', evidence_quote: 'Approval is mandatory.', source_message_id: 'source' },
    { content: 'Require a ticket.', evidence_quote: 'Always require a rollout ticket.', source_message_id: 'synthetic-source' },
    { content, evidence_quote: 'canary before promotion', source_message_id: 'source' },
  ]);
  assert.equal(preview.status, 'preview');
  assert.deepEqual(preview.candidates.map(({ content, evidence_quote }) => [content, evidence_quote]), [[content, 'canary before promotion']]);
  assert.match(preview.text, /canary before promotion/);
  h.confirm(preview, '全部保存');
  assert.equal((await h.execute({ operation: 'save' }, 'commit')).status, 'saved');
  assert.deepEqual(h.writes, [content]);
});

test('an ordinary edit creates an immutable replacement preview and requires confirmation of its exact text', async () => {
  for (const replay of [false, true]) {
    const h = await host();
    const initial = await h.propose(candidates.slice(0, 1));
    h.assistant('first-preview', 'learn', initial.text);
    h.human('edit', 'Please also require a signed release manifest.');
    h.assistant('edit-tool', 'edit');
    assert.equal((await h.execute({ operation: 'save' }, 'edit-tool')).status, 'blocked');
    const content = 'Require a signed release manifest.';
    const replacement = await h.execute({ operation: 'propose', candidates: [{ content, evidence_quote: 'require a signed release manifest',
      source_message_id: 'edit' }] }, 'edit-tool');
    assert.equal(replacement.status, 'preview');
    assert.equal(Reflect.set(replacement.candidates[0], 'content', 'unapproved'), false);
    assert.equal(initial.candidates[0].content, facts[0]);
    assert.deepEqual(h.writes, []);
    h.assistant('edited-preview', 'edit', replay ? initial.text : replacement.text);
    h.human('confirm-edit', '保存 1');
    h.assistant('edit-commit', 'confirm-edit');
    assert.equal((await h.execute({ operation: 'save' }, 'edit-commit')).status, replay ? 'blocked' : 'saved');
    assert.deepEqual(h.writes, replay ? [] : [content]);
  }
});

test('preview shows an exact same-placement duplicate only when an existing grant authorizes lookup', async () => {
  const other = memory(8, facts[1]);
  other.memory.placement = repoID(repoPath('B'));
  for (const grant of [true, false]) {
    const h = await host({ inventory: [memory(7, facts[0]), other], grant });
    const preview = await h.propose(candidates.slice(0, 2));
    assert.deepEqual(preview.candidates.map(({ duplicate_id }) => duplicate_id), [grant ? 7 : undefined, undefined]);
    assert.equal(h.base.calls.some(({ argv }) => argv[0] === 'list'), grant);
    assert.deepEqual(h.asks, []);
  }
});
