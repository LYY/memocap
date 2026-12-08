const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const test = require('node:test');
const { startHost } = require('./opencode-v1/host.cjs');
const { isolatedEnvironment } = require('./packaged-runtime.cjs');

for (const grants of [undefined, {
  memocap_recall: { library: 'allow', 'repository:unapproved': 'deny' },
  memocap_read: { library: 'allow', 'repository:unapproved': 'deny' },
}]) {
  test(`host permission fixture ${grants ? 'preserves installed exact library grants' : 'does not fabricate missing library grants'}`,
    async (context) => {
      const root = fs.mkdtempSync(path.join(os.tmpdir(), 'memocap-host-grants-'));
      context.after(() => fs.rmSync(root, { recursive: true, force: true }));
      const config = path.join(root, 'opencode.json');
      const plugin = [['@lyy-gh/memocap', { skillDirectory: path.join(root, 'policy') }]];
      fs.writeFileSync(config, JSON.stringify({ plugin, permission: grants ?? {} }));
      const fixture = { config, host: path.join(root, 'absent-host'),
        env: isolatedEnvironment(root), directories: { outside: root } };

      await assert.rejects(startHost(fixture, { url: 'http://127.0.0.1:1/v1' }, {}), { code: 'ENOENT' });

      const configured = JSON.parse(fs.readFileSync(config, 'utf8'));
      assert.deepEqual(configured.plugin, plugin);
      assert.equal(configured.permission['*'], 'deny');
      for (const tool of ['memocap_recall', 'memocap_read']) {
        assert.deepEqual(configured.permission[tool], grants?.[tool]);
      }
    });
}
