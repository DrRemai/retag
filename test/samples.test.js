// Checks real RAW files from real cameras. They are too big for the repository, so this only runs when
// RETAG_SAMPLES points to a folder of them. Public-domain ones: https://raw.pixls.us
const test = require('node:test');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { Engine, isRaw } = require('../src/engine');

const dir = process.env.RETAG_SAMPLES;
test('restore from real RAW files', { skip: dir ? false : 'RETAG_SAMPLES is not set' }, async (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'retag-raw-'));
  const engine = new Engine(path.join(root, 'data')); await engine.start();
  const hash = (f) => crypto.createHash('sha256').update(fs.readFileSync(f)).digest('hex');
  try {
    for (const name of fs.readdirSync(dir).filter(isRaw)) {
      await t.test(name, async () => {
        const raw = path.join(dir, name); const before = hash(raw);
        const out = path.join(root, `${path.parse(name).name}_16x9.jpg`); fs.copyFileSync(path.join(__dirname, 'base.jpeg'), out);
        const [m] = await engine.matchRaws([out], dir); assert.equal(m.choice, raw);
        const [r] = await engine.restore([{ path: out, from: raw }], 'missing');
        const { values } = await engine.read(raw);
        assert.equal(r.error, undefined); assert.deepEqual(r.photo.values, values);
        for (const k of ['make', 'model', 'lensModel', 'focalLength', 'fNumber', 'exposureTime', 'iso', 'date']) assert.ok(values[k], `${k} is known`);
        assert.equal(hash(raw), before, 'the RAW is untouched');
      });
    }
  } finally { await engine.stop(); fs.rmSync(root, { recursive: true, force: true }); }
});
