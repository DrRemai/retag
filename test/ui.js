// Drives the real app from start to finish. Run by: npm run test:ui
// RETAG_SHOTS=<folder> also saves a screenshot of each step.
const { app, BrowserWindow, dialog } = require('electron');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'retag-ui-'));
process.env.RETAG_DATA = path.join(root, 'data');
app.setPath('userData', path.join(root, 'profile'));
require('../src/main.js');
const { Engine } = require('../src/engine');

const photosDir = path.join(root, 'exports'); const rawDir = path.join(root, 'raw');
const timer = setTimeout(() => fail(new Error('Timed out')), 90000);
const problems = [];
let win, step = 'start';
const js = (code) => win.webContents.executeJavaScript(`(async () => { ${code} })()`, true);
const click = (sel) => js(`const n = document.querySelector(${JSON.stringify(sel)}); if (!n) throw new Error('No ${sel.replace(/'/g, '')}'); n.click();`);
const text = (sel) => js(`return document.querySelector(${JSON.stringify(sel)}).textContent.trim()`);
const value = (key) => js(`return document.getElementById('f-${key}').value`);
const type = (id, v) => js(`const n = document.getElementById(${JSON.stringify(id)}); n.focus(); n.value = ${JSON.stringify(v)}; n.dispatchEvent(new Event('input', { bubbles: true })); n.blur(); n.dispatchEvent(new Event('blur'));`);
const answer = (...p) => { dialog.showOpenDialog = async () => ({ filePaths: p }); };
const press = (key, sel) => js(`(${sel ? `document.querySelector(${JSON.stringify(sel)})` : 'document.activeElement'}).dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(key)}, bubbles: true, cancelable: true }));`);
const pick = (id, v) => js(`const n = document.getElementById('${id}'); n.value = '${v}'; n.dispatchEvent(new Event('change', { bubbles: true }));`);
const names = (extra = '') => js(`return [...document.querySelectorAll('.photo:not([hidden])${extra}')].map((n) => n.querySelector('.name').textContent)`);
const card = (name) => `.photo[data-path$="${name}"]`;
async function until(code, what = code) {
  for (let i = 0; i < 150; i++) { if (await js(`return Boolean(${code})`)) return; await new Promise((r) => setTimeout(r, 100)); }
  throw new Error(`Waited in vain for: ${what}`);
}
const said = (t) => until(`document.getElementById('statusText').textContent.includes(${JSON.stringify(t)})`, `message "${t}"`);
async function shot(name) {
  if (!process.env.RETAG_SHOTS) return;
  await new Promise((r) => setTimeout(r, 450));
  fs.writeFileSync(path.join(process.env.RETAG_SHOTS, name + '.png'), (await win.webContents.capturePage()).toPNG());
}
function fail(e) { console.error(`FAILED at "${step}":`, e.message ?? e, problems); app.exit(1); }

async function fixtures() {
  fs.mkdirSync(photosDir); fs.mkdirSync(rawDir);
  for (const n of ['DSC01234.jpg', 'DSC01234_16x9.jpg', 'Lake.jpg']) fs.copyFileSync(path.join(__dirname, 'base.jpeg'), path.join(photosDir, n));
  fs.copyFileSync(path.join(__dirname, 'base.png'), path.join(photosDir, 'DSC01234_phone.png'));
  fs.copyFileSync(path.join(__dirname, 'base.tiff'), path.join(rawDir, 'DSC01234.ARW'));
  fs.copyFileSync(path.join(__dirname, 'base.jpeg'), path.join(root, 'phone.jpg'));
  const e = new Engine(path.join(root, 'tmp')); await e.start();
  const put = (f, a) => e.tool.write(f, {}, { writeArgs: ['-overwrite_original', '-n', ...a] });
  await put(path.join(rawDir, 'DSC01234.ARW'), ['-Make=SONY', '-Model=ILCE-7M3', '-LensModel=FE 35mm F1.8', '-FNumber=2.8', '-ExposureTime=0.004', '-ISO=100', '-DateTimeOriginal=2026:08:14 18:42:07']);
  await put(path.join(root, 'phone.jpg'), ['-EXIF:GPSLatitude=46.9', '-EXIF:GPSLatitudeRef=N', '-EXIF:GPSLongitude=17.89', '-EXIF:GPSLongitudeRef=E']);
  await e.stop();
}

app.whenReady().then(async () => {
  await fixtures();
  while (!(win = BrowserWindow.getAllWindows()[0])) await new Promise((r) => setTimeout(r, 100));
  win.webContents.on('console-message', (e) => { if (['error', 'warning'].includes(e.level)) problems.push(e.message); });
  if (win.webContents.isLoading()) await new Promise((r) => win.webContents.once('did-finish-load', r));
  await until(`document.body.dataset.ready`); await shot('1-empty');

  step = 'add photos'; answer(photosDir); await click('#add'); await until(`document.querySelector('#addMenu:popover-open')`, 'the Add menu'); await shot('1b-menu');
  await click('#addFolder'); assert.equal(await js(`return document.getElementById('addMenu').matches(':popover-open')`), false); await said('Added 4');
  await until(`document.querySelectorAll('.frame img').length === 4`, 'four thumbnails'); await shot('2-added');
  assert.equal(await text(card('Lake.jpg') + ' .sub'), 'No metadata');

  step = 'restore from RAW'; answer(rawDir); await click('#restore'); await click('#rawFolder');
  await until(`document.querySelectorAll('.match').length === 4`); await shot('3-restore');
  assert.equal(await text('#restoreGo'), 'Restore 3 photos'); await click('#restoreGo'); await said('Restored 3 photos'); await shot('4-restored');

  step = 'filter'; assert.deepEqual(await names(), ['DSC01234.jpg', 'DSC01234_16x9.jpg', 'DSC01234_phone.png', 'Lake.jpg']);
  await pick('show', 'lens'); assert.deepEqual(await names(), ['Lake.jpg']);
  assert.deepEqual(await names('[aria-selected=true]'), ['Lake.jpg'], 'hidden photos are not selected'); assert.equal(await text('#count'), '1 of 1 selected'); await shot('4b-filter');
  await type('f-lensModel', 'Test lens'); await click('#apply'); await said('It is no longer under “No lens”'); assert.deepEqual(await names(), []);
  assert.equal(await text('#nothingText'), 'Every photo has a lens now'); assert.equal(await js(`return document.getElementById('apply').disabled`), true); await shot('4c-nothing');
  await click('#statusUndo'); await said('Put 1 photo back'); assert.deepEqual(await names(), ['Lake.jpg'], 'undo brings it back under the filter');
  await pick('show', 'place'); await click('#selectNone'); assert.equal(await text('#count'), '4 of 4 photos'); await pick('show', 'all');

  step = 'order'; await pick('sort', 'nameDown'); assert.deepEqual(await names(), ['Lake.jpg', 'DSC01234_phone.png', 'DSC01234_16x9.jpg', 'DSC01234.jpg']);
  await pick('sort', 'newest'); assert.equal((await names()).at(-1), 'Lake.jpg', 'no date comes last'); await pick('sort', 'oldest'); assert.equal((await names()).at(-1), 'Lake.jpg'); await pick('sort', 'name');
  step = 'size'; const height = () => js(`return document.querySelector('.frame').getBoundingClientRect().height`);
  const before = await height();
  await js(`const n = document.getElementById('size'); n.value = 380; n.dispatchEvent(new Event('input')); n.dispatchEvent(new Event('change'));`); assert.ok(await height() > before * 1.9); await shot('4d-large');
  await js(`const n = document.getElementById('size'); n.value = 188; n.dispatchEvent(new Event('input')); n.dispatchEvent(new Event('change'));`);

  step = 'large preview'; const open = () => js(`return document.getElementById('viewer').open`);
  await js(`document.querySelector(${JSON.stringify(card('DSC01234.jpg'))}).focus()`); await press(' '); assert.ok(await open()); assert.equal(await text('#viewName'), 'DSC01234.jpg'); assert.equal(await text('#viewCount'), '1 of 4');
  await until(`document.getElementById('viewImage').src.startsWith('blob:')`, 'the full picture'); await shot('4e-viewer');
  await press('ArrowRight', '#stage'); await press('ArrowRight', '#stage'); assert.equal(await text('#viewName'), 'DSC01234_phone.png'); await until(`document.getElementById('viewImage').src.startsWith('blob:') && document.getElementById('viewImage').naturalWidth > 0`);
  await press(' ', '#stage'); assert.equal(await open(), false); await until(`document.activeElement.dataset.path?.endsWith('DSC01234_phone.png')`, 'focus on the photo last seen');
  assert.deepEqual(await names('[aria-selected=true]'), [], 'looking does not select');

  step = 'preset and typed values'; await click(card('Lake.jpg')); await click('.chip'); await click('#form .group:nth-child(2) .group-head'); await click('#form .group:nth-child(3) .group-head');
  await type('f-lensModel', 'FE 85mm F1.8'); await type('f-focalLength', '85mm'); await type('f-exposureTime', 'fast');
  assert.ok(await js(`return document.getElementById('apply').disabled`)); await shot('5-invalid');
  await type('f-exposureTime', '1/60'); await type('f-date', '2026-08-15T07:10:05');

  step = 'save a preset'; await click('#form .group:nth-child(2) .btn.text'); await shot('6-preset'); await click('#presetSave'); await said('Saved the preset');
  assert.equal(await js(`return document.querySelectorAll('.chip[aria-pressed=true]').length`), 2);

  step = 'copy the place from a phone photo'; answer(path.join(root, 'phone.jpg')); await click('#fillFrom'); await until(`document.getElementById('presetDialog').open`); await click('#presetSave');
  await until(`document.getElementById('f-gps').value`); assert.equal(await value('gps'), '46.90000, 17.89000'); await shot('7-ready');

  step = 'write'; await click('#apply'); await said('Written to 1 photo'); assert.equal(await value('focalLength'), '85');
  step = 'batch'; await click('#selectAll'); await shot('8-mixed'); await type('f-city', 'Tihany'); await type('f-addKeywords', 'balaton, nyár'); await type('f-artist', 'Test Person');
  assert.equal(await text('#apply'), 'Write to 4 photos'); await click('#apply'); await said('Written to 4 photos'); assert.equal(await text(card('Lake.jpg') + ' .sub'), 'Nothing missing'); await shot('9-done');
  step = 'undo'; await click('#statusUndo'); await said('Put 4 photos back'); assert.equal(await value('city'), '');
  step = 'presets survive'; assert.equal(JSON.parse(fs.readFileSync(path.join(root, 'data', 'presets.json'), 'utf8')).length, 2);
  await click('#managePresets'); await shot('10-manage'); await click('#manageDialog .filled');

  step = 'choices are kept'; const kept = JSON.parse(fs.readFileSync(path.join(root, 'data', 'settings.json'), 'utf8')); assert.equal(kept.sort, 'name'); assert.equal(kept.size, 188);
  step = 'light and dark'; await click('#theme'); await shot('11-light'); await click('#theme'); await shot('11-dark');
  if (process.env.RETAG_ONLINE) {
    step = 'map'; await js(`openGroup('place', true)`); await click('#openMap'); await js(`document.getElementById('search').value = 'Tihany'; document.getElementById('searchForm').requestSubmit();`);
    await until(`document.querySelector('#results button')`); await click('#results button'); await new Promise((r) => setTimeout(r, 2500)); await shot('12-map');
    await click('#mapUse'); await until(`!document.getElementById('mapDialog').open`); console.log('place:', await value('gps'), await value('city'), await value('country')); await shot('13-place');
  }
  assert.deepEqual(problems, []);
  console.log('Interface test passed'); clearTimeout(timer);
  app.on('quit', () => { try { fs.rmSync(root, { recursive: true, force: true }); } catch { /* still in use */ } });
  app.quit();
}).catch(fail);
