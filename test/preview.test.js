const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { Engine } = require('../src/engine');
const { turnOf, withTurn } = require('../src/preview');

const plain = fs.readFileSync(path.join(__dirname, 'base.jpeg'));

test('a preview learns which way is up', () => {
  assert.equal(turnOf(plain), 0);
  for (const t of [2, 3, 6, 8]) assert.equal(turnOf(withTurn(plain, t)), t);
  for (const t of [undefined, 0, 1, 9, '6', NaN]) assert.equal(withTurn(plain, t), plain, 'nothing to add');
  assert.equal(turnOf(withTurn(plain, 6).subarray(0, 24)), 0, 'a cut-off file is no problem');
  assert.equal(turnOf(Buffer.alloc(0)), 0);
});

test('ExifTool agrees, and a RAW reports its rotation', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'retag-turn-'));
  const engine = new Engine(path.join(root, 'data')); await engine.start();
  try {
    const jpg = path.join(root, 'a.jpg'); fs.writeFileSync(jpg, withTurn(plain, 8));
    const t = await engine.tool.readRaw(jpg, { readArgs: ['-n', '-G1', '-Orientation'] });
    assert.equal(t['IFD0:Orientation'], 8); assert.equal(t.Warning, undefined);
    const raw = path.join(root, 'a.ARW'); fs.copyFileSync(path.join(__dirname, 'base.tiff'), raw);
    assert.equal((await engine.read(raw)).turn, 1);
    await engine.tool.write(raw, {}, { writeArgs: ['-overwrite_original', '-n', '-IFD0:Orientation=6'] });
    assert.equal((await engine.read(raw)).turn, 6);
  } finally { await engine.stop(); fs.rmSync(root, { recursive: true, force: true }); }
});
