const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { Engine } = require('../src/engine');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'ptag-'));
const engine = new Engine(path.join(root, 'data'));
const put = (name, from = 'base.jpeg') => {
  const p = path.join(root, name);
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.copyFileSync(path.join(__dirname, from), p);
  return p;
};
const raw = (p, args) => engine.tool.write(p, {}, { writeArgs: ['-overwrite_original', ...args] });
const one = async (path_, edits) => (await engine.apply([{ path: path_, edits }]))[0];

const FULL = {
  make: 'SONY', model: 'ILCE-7M3', lensModel: 'FE 35mm F1.8', lensMake: 'Sony', focalLength: '35', focal35: '35', fNumber: '2.8',
  exposureTime: '1/250', iso: '400', date: '2024-05-01T10:20:30', tz: '+02:00', gps: '-33.85680, -70.50000', altitude: '-12.5',
  sublocation: 'Vár', city: 'Győr', state: 'Győr-Moson-Sopron', country: 'Magyarország', title: 'Őszi táj', caption: 'Első sor\nMásodik & <sor> &amp;',
  keywords: 'ősz, táj', artist: 'Teszt Elek', copyright: '© 2024 Teszt Elek',
};

test.before(() => engine.start());
test.after(async () => { await engine.stop(); fs.rmSync(root, { recursive: true, force: true }); });

// A plain Photoshop file: header, three empty sections, then uncompressed pixels
function psd() {
  const head = Buffer.alloc(26); head.write('8BPS'); head.writeUInt16BE(1, 4); head.writeUInt16BE(3, 12); head.writeUInt32BE(8, 14); head.writeUInt32BE(8, 18); head.writeUInt16BE(8, 22); head.writeUInt16BE(3, 24);
  return Buffer.concat([head, Buffer.alloc(12), Buffer.alloc(2), Buffer.alloc(3 * 64, 120)]);
}

for (const f of ['base.jpeg', 'base.png', 'base.tiff', 'base.webp', 'base.psd']) {
  test(`every field survives a round trip in ${f}`, async () => {
    const p = put(`Őszi képek/táj ${f}`, f === 'base.psd' ? 'base.png' : f);
    if (f === 'base.psd') fs.writeFileSync(p, psd());
    const hash = async () => (await engine.tool.readRaw(p, { readArgs: ['-ImageDataHash', '-api', 'ImageHashType=SHA256'] })).ImageDataHash;
    const before = await hash();
    const r = await one(p, FULL);
    assert.equal(r.error, undefined);
    assert.deepEqual(r.photo.values, FULL);
    if (!/webp|psd/.test(f)) assert.ok(before); // ExifTool cannot fingerprint the picture in every format
    assert.equal(await hash(), before, 'picture data is untouched');
    if (f === 'base.psd') { // ExifTool refuses to empty a PSD completely, so only some fields are removed here
      const some = await one(p, { gps: '', altitude: '', artist: '' }); assert.equal(some.error, undefined); assert.equal(some.photo.values.gps, undefined); return;
    }
    const gone = await one(p, Object.fromEntries(Object.keys(FULL).map((k) => [k, ''])));
    assert.equal(gone.error, undefined); assert.deepEqual(gone.photo.values, {}, 'every field can be removed');
  });
}

test('partial edits leave the rest alone; keywords can be added', async () => {
  const p = put('partial.jpg'); await one(p, FULL);
  const r = await one(p, { city: 'Budapest', addKeywords: 'tó, ősz', shift: '-1d 1:00' });
  assert.equal(r.error, undefined);
  assert.deepEqual(r.photo.values, { ...FULL, city: 'Budapest', keywords: 'ősz, táj, tó', date: '2024-04-30T09:20:30' });
});

test('ampersands and entities are kept literally in every text field', async () => {
  const p = put('amp.jpg'); const text = 'A & B &amp; C &#65; <i>';
  const keys = ['make', 'model', 'lensModel', 'sublocation', 'city', 'state', 'country', 'title', 'caption', 'copyright'];
  const edits = { ...Object.fromEntries(keys.map((k) => [k, text])), artist: 'Tom & Co', keywords: 'R&D, x' };
  const r = await one(p, edits); assert.equal(r.error, undefined); assert.deepEqual(r.photo.values, edits);
});

test('old IPTC and XMP values do not linger next to new ones', async () => {
  const p = put('stale.jpg');
  await raw(p, ['-IPTC:CodedCharacterSet=UTF8', '-IPTC:City=Old', '-IPTC:Keywords=old', '-IPTC:DateCreated=2001:01:01', '-IPTC:TimeCreated=01:01:01+00:00', '-IPTC:ObjectName=Old', '-IPTC:Caption-Abstract=Old', '-XMP-exif:GPSLatitude=1', '-XMP-exif:GPSLongitude=1', '-XMP-tiff:Model=Old', '-XMP-aux:Lens=Old']);
  const r = await one(p, FULL);
  assert.equal(r.error, undefined);
  const t = await engine.tool.readRaw(p, { readArgs: ['-a', '-G1', '-n', '-EXIF:all', '-XMP:all', '-IPTC:all'] });
  assert.equal(t['IPTC:City'], 'Győr'); assert.equal(t['IPTC:ObjectName'], 'Őszi táj'); assert.equal(t['IPTC:DateCreated'], '2024:05:01');
  assert.ok(!JSON.stringify(t).includes('"Old"'));
});

test('undo puts back the exact file, but not over later changes', async () => {
  const [a, b] = [put('u1.jpg'), put('u2.jpg')];
  const orig = fs.readFileSync(a);
  await engine.apply([{ path: a, edits: { city: 'X' } }, { path: b, edits: { city: 'X' } }]);
  assert.notDeepEqual(fs.readFileSync(a), orig);
  fs.appendFileSync(b, 'x'); const changed = fs.readFileSync(b);
  const u = await engine.undo();
  assert.deepEqual(fs.readFileSync(a), orig); assert.deepEqual(fs.readFileSync(b), changed);
  assert.equal(u.photos.length, 1); assert.equal(u.skipped.length, 1);
});

test('restore from RAW fills gaps, keeps what is there, never touches the RAW', async () => {
  const src = put('raw/DSC01234.ARW', 'base.tiff');
  await raw(src, ['-Make=SONY', '-Model=ILCE-7M3', '-LensModel=FE 35mm F1.8', '-FNumber=1.8', '-ExposureTime=1/3', '-ISO=100', '-DateTimeOriginal=2024:05:01 10:20:30', '-ExposureProgram=Manual', '-Orientation#=6']);
  const rawBytes = fs.readFileSync(src);
  const out = put('exports/DSC01234_16x9.jpg'); await one(out, { iso: '999', city: 'Eger' });
  const [m] = await engine.matchRaws([out], path.join(root, 'raw'));
  assert.equal(m.choice, src);
  const [r] = await engine.restore([{ path: out, from: src }], 'missing');
  assert.equal(r.error, undefined);
  assert.deepEqual(r.photo.values, { make: 'SONY', model: 'ILCE-7M3', lensModel: 'FE 35mm F1.8', fNumber: '1.8', exposureTime: '1/3', iso: '999', date: '2024-05-01T10:20:30', city: 'Eger' });
  const t = await engine.tool.readRaw(out, { readArgs: ['-n', '-ExposureProgram', '-Orientation'] });
  assert.equal(t.ExposureProgram, 1); assert.equal(t.Orientation, undefined, 'an already turned export must not be turned again');
  const [r2] = await engine.restore([{ path: out, from: src }], 'replace');
  assert.equal(r2.photo.values.iso, '100'); assert.equal(r2.photo.values.city, 'Eger');
  assert.deepEqual(fs.readFileSync(src), rawBytes);
  assert.equal((await one(src, { city: 'X' })).ok, false); assert.deepEqual(fs.readFileSync(src), rawBytes);
});

test('repeated RAW names are settled by date, or left to the person', async () => {
  const [a, b] = [put('rep/a/DSC05555.ARW', 'base.tiff'), put('rep/b/DSC05555.ARW', 'base.tiff')];
  await raw(a, ['-DateTimeOriginal=2020:01:01 00:00:00']); await raw(b, ['-DateTimeOriginal=2023:01:01 00:00:00']);
  const [x, y] = [put('out/DSC05555.jpg'), put('out/DSC05555-2.jpg')];
  await one(x, { date: '2023-01-01T00:00:00' });
  const m = await engine.matchRaws([x, y], path.join(root, 'rep'));
  assert.equal(m[0].choice, b); assert.equal(m[1].choice, null); assert.equal(m[1].candidates.length, 2);
});

test('problems are reported per photo and leave the file alone', async () => {
  const broken = path.join(root, 'broken.jpg'); fs.writeFileSync(broken, 'not a photo');
  const noDate = put('nodate.jpg'); const good = put('good.jpg');
  const r = await engine.apply([{ path: broken, edits: { city: 'X' } }, { path: noDate, edits: { shift: '+1:00' } }, { path: path.join(root, 'missing.jpg'), edits: { city: 'X' } }, { path: good, edits: { city: 'X' } }]);
  assert.deepEqual(r.map((x) => x.ok), [false, false, false, true]);
  console.log(r.map((x) => x.error));
  assert.equal(fs.readFileSync(broken, 'utf8'), 'not a photo');
});

test('very long paths work', async () => {
  const p = put(`${'d'.repeat(120)}/${'e'.repeat(120)}/Őszi.jpg`);
  const r = await one(p, { city: 'Győr' }); assert.equal(r.error, undefined); assert.equal(r.photo.values.city, 'Győr');
});

test('a big batch', async () => {
  const files = Array.from({ length: 60 }, (_, i) => put(`batch/${i}.jpg`));
  const t0 = Date.now(); const r = await engine.apply(files.map((path) => ({ path, edits: FULL })));
  console.log(`60 photos in ${Date.now() - t0} ms`); assert.ok(r.every((x) => x.ok));
});
