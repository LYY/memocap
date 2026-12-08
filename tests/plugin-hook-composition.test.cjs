const assert = require('node:assert/strict');
const test = require('node:test');
const { productionProbe } = require('./plugin-probe/production.cjs');

{
  for (const tool of ['memocap_maintain', 'memocap_organize', 'memocap_scope', 'memocap_recall', 'memocap_read', 'memocap_remember']) {
    test(`plugin restores the complete ${tool} receipt after host truncation`, async (context) => {
      const probe = await productionProbe({ systemRoot: process.env.SystemRoot });
      const factory = (await probe.load('../../plugin/index.js')).namespace.default.server;
      const hooks = await factory({ directory: '/synthetic/project', client: { session: {} } }, { invoke: async () => assert.fail('native_forbidden') });
      context.after(() => hooks.dispose());
      const output = { output: 'truncated', metadata: { memocap_complete_output: '{"status":"ok","ids":[7,9]}', truncated: true, outputPath: '/host/spill', retained: 42 } };

      await hooks['tool.execute.after']({ tool }, output);

      assert.deepEqual(output, { output: '{"status":"ok","ids":[7,9]}', metadata: { truncated: false, retained: 42 } });
      assert.deepEqual(probe.defaults, []);
    });
  }
  for (const [tool, metadata] of [['read', { memocap_complete_output: 'private', truncated: true }],
    ['memocap_read', { memocap_complete_output: 4, truncated: true }], ['memocap_read', undefined]]) {
    test(`plugin leaves unrelated or incomplete output untouched: ${tool}/${typeof metadata?.memocap_complete_output}`, async (context) => {
      const probe = await productionProbe({ systemRoot: process.env.SystemRoot });
      const factory = (await probe.load('../../plugin/index.js')).namespace.default.server;
      const hooks = await factory({ directory: '/synthetic/project', client: { session: {} } }, { invoke: async () => assert.fail('native_forbidden') });
      context.after(() => hooks.dispose());
      const output = { output: 'host output', metadata: structuredClone(metadata) };
      const expected = structuredClone(output);

      await hooks['tool.execute.after']({ tool }, output);

      assert.deepEqual(output, expected);
    });
  }
}

async function composition() {
  const probe = await productionProbe();
  const { composeHooks } = (await probe.load('../../plugin/hooks.js')).namespace;
  const calls = [];
  const components = {};
  for (const owner of ['runtime', 'commands', 'maintenance']) {
    components[owner] = Object.fromEntries(['config', 'execute', 'params', 'before', 'observe', 'messages', 'system', 'compact', 'transform', 'capture', 'event', 'dispose']
      .map((method) => [method, (...args) => { calls.push({ name: `${owner}.${method}`, args }); return `${owner}.${method}`; }]));
    components[owner].owns = (id) => id === `${owner}-worker`;
  }
  const hooks = composeHooks({ ...components, operations: {}, policy: { rules: 'synthetic-rule' } });
  return { hooks, calls, components };
}

for (const [hook, expected, outputOnly] of [
  ['config', ['runtime.config', 'maintenance.config', 'commands.config']],
  ['chat.params', ['maintenance.params']],
  ['tool.execute.before', ['maintenance.before']],
  ['command.execute.before', ['commands.execute']],
  ['chat.message', ['maintenance.observe', 'runtime.capture']],
  ['experimental.chat.messages.transform', ['maintenance.messages', 'runtime.transform'], true],
  ['experimental.chat.system.transform', ['maintenance.system']],
]) test(`${hook} forwards original arguments in production order`, async () => {
  const current = await composition();
  const input = { sessionID: 'parent' };
  const output = { messages: [{ info: { sessionID: 'parent' } }] };

  await current.hooks[hook](input, output);

  assert.deepEqual(current.calls.map(({ name }) => name), expected);
  for (const call of current.calls) {
    const args = hook === 'config' ? [input] : outputOnly && call.name !== 'runtime.transform' ? [output] : [input, output];
    assert.deepEqual(call.args, args);
  }
});

for (const owner of ['maintenance']) {
  test(`${owner} worker chat never reenters parent observation`, async () => {
    const current = await composition();

    await current.hooks['chat.message']({ sessionID: `${owner}-worker` }, {});

    assert.deepEqual(current.calls, []);
  });
  test(`${owner} worker messages reach workflow transforms but never recall`, async () => {
    const current = await composition();

    await current.hooks['experimental.chat.messages.transform']({}, { messages: [
      { info: { sessionID: 'parent' } }, { info: { sessionID: `${owner}-worker` } },
    ] });

    assert.deepEqual(current.calls.map(({ name }) => name), ['maintenance.messages']);
  });
}

for (const [properties, expected] of [
  [{ sessionID: 'parent' }, ['maintenance.event', 'runtime.event']],
  [{ sessionID: 'maintenance-worker', info: { sessionID: 'parent' } }, ['maintenance.event']],
  [{ info: { sessionID: 'maintenance-worker' } }, ['maintenance.event']],
  [{ part: { sessionID: 'maintenance-worker' } }, ['maintenance.event']],
  [{ info: { id: 'maintenance-worker' } }, ['maintenance.event']],
  [{}, ['maintenance.event', 'runtime.event']],
]) test(`event routes session ownership through ${JSON.stringify(properties)}`, async () => {
  const current = await composition();
  const event = { event: { type: 'synthetic', properties } };

  const forwarded = current.hooks.event(event);

  assert.deepEqual(current.calls.map(({ name }) => name), expected);
  for (const call of current.calls) assert.equal(call.args[0], event);
  assert.equal(forwarded, expected.includes('runtime.event') ? 'runtime.event' : undefined);
});

test('event ownership is evaluated after maintenance consumes the event', async () => {
  const current = await composition();
  let owned = false;
  current.components.maintenance.event = () => { owned = true; };
  current.components.maintenance.owns = () => owned;

  current.hooks.event({ event: { properties: { sessionID: 'new-worker' } } });

  assert.deepEqual(current.calls, []);
});

for (const hook of ['chat.params', 'tool.execute.before']) test(`${hook} propagates a maintenance refusal`, async () => {
  const current = await composition();
  const refusal = new Error('synthetic_refusal');
  current.components.maintenance[hook === 'chat.params' ? 'params' : 'before'] = () => { throw refusal; };

  assert.throws(() => current.hooks[hook]({}, {}), refusal);

  assert.deepEqual(current.calls, []);
});

test('compaction waits for recall before appending the rule to the same context', async () => {
  const current = await composition();
  const gate = Promise.withResolvers();
  const input = { sessionID: 'parent' };
  const output = { context: ['existing'] };
  current.components.runtime.compact = (forwarded) => { assert.equal(forwarded, input); return gate.promise; };

  const pending = current.hooks['experimental.session.compacting'](input, output);
  assert.deepEqual(output.context, ['existing']);
  gate.resolve();
  await pending;

  assert.deepEqual(output.context, ['existing', 'synthetic-rule']);
});

test('dispose awaits maintenance before disposing recall', async () => {
  const current = await composition();
  const maintenance = Promise.withResolvers();
  current.components.maintenance.dispose = () => { current.calls.push({ name: 'maintenance.dispose' }); return maintenance.promise; };

  const pending = current.hooks.dispose();
  assert.deepEqual(current.calls.map(({ name }) => name), ['maintenance.dispose']);
  maintenance.resolve();
  await pending;

  assert.deepEqual(current.calls.map(({ name }) => name), ['maintenance.dispose', 'runtime.dispose']);
});
