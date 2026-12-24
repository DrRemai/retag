const { app, BrowserWindow, dialog, ipcMain, Menu, nativeImage, nativeTheme, net, session, shell } = require('electron');
const fs = require('node:fs');
const path = require('node:path');
const { Engine, RAW, WRITABLE, isRaw } = require('./engine');
const { turnOf, withTurn } = require('./preview');
const { Store } = require('./store');

app.setName('Retag');
const rawTypes = [...RAW].map((e) => e.slice(1));
const allTypes = [...WRITABLE].map((e) => e.slice(1)).concat(rawTypes);
// File choosers on Linux tell ".ARW" and ".arw" apart
const bothCases = (types) => (process.platform === 'linux' ? types.flatMap((t) => [t, t.toUpperCase()]) : types);

// Run from its folder, the app keeps presets, settings and undo copies beside itself.
// Once installed, that folder is replaced on every update, so they go to the user's app data.
function pickDataDir() {
  if (app.isPackaged) return path.join(app.getPath('userData'), 'data');
  const beside = path.join(app.getAppPath(), 'data');
  try { fs.mkdirSync(beside, { recursive: true }); fs.accessSync(beside, fs.constants.W_OK); return beside; }
  catch { return path.join(app.getPath('userData'), 'data'); }
}
const dataDir = process.env.RETAG_DATA || pickDataDir();
const engine = new Engine(dataDir);
const store = new Store(dataDir);
const AGENT = `Retag/${app.getVersion()} (personal desktop photo metadata tool)`;
let win;

if (!process.env.RETAG_DATA && !app.requestSingleInstanceLock()) app.quit();
app.on('second-instance', () => { if (win) { if (win.isMinimized()) win.restore(); win.focus(); } });

function createWindow() {
  win = new BrowserWindow({
    width: 1400, height: 900, minWidth: 960, minHeight: 620, title: 'Retag', show: false,
    backgroundColor: nativeTheme.shouldUseDarkColors ? '#1f1f1f' : '#eeeeee', icon: path.join(__dirname, 'ui', 'icon.png'),
    webPreferences: { preload: path.join(__dirname, 'preload.js'), contextIsolation: true, sandbox: true, nodeIntegration: false },
  });
  win.once('ready-to-show', () => win.show());
  win.webContents.setWindowOpenHandler(({ url }) => { if (url.startsWith('https://www.openstreetmap.org/')) shell.openExternal(url); return { action: 'deny' }; });
  win.webContents.on('will-navigate', (e) => e.preventDefault());
  win.on('close', (e) => {
    if (!engine.busy) return;
    e.preventDefault();
    dialog.showMessageBox(win, { message: 'Still writing to your photos', detail: 'Close the window once it has finished.', buttons: ['OK'] });
  });
  win.loadFile(path.join(__dirname, 'ui', 'index.html'));
}

const handle = (name, fn) => ipcMain.handle(name, (_e, ...args) => fn(...args));

handle('expand', (paths) => engine.expand(paths));
handle('read', (p) => engine.read(p));
handle('pickPhotos', async () => {
  const r = await dialog.showOpenDialog(win, { title: 'Add photos', properties: ['openFile', 'multiSelections'], filters: [{ name: 'Photos', extensions: bothCases(allTypes) }] });
  return r.filePaths;
});
handle('pickFolder', async (title, start) => {
  const r = await dialog.showOpenDialog(win, { title, defaultPath: start, properties: ['openDirectory'] });
  return r.filePaths[0] ?? null;
});
handle('pickOne', async (title, rawOnly, start) => {
  const extensions = bothCases(rawOnly ? rawTypes : allTypes);
  const r = await dialog.showOpenDialog(win, { title, defaultPath: start, properties: ['openFile'], filters: [{ name: rawOnly ? 'RAW photos' : 'Photos', extensions }] });
  return r.filePaths[0] ?? null;
});

handle('thumb', async (p, size, turn) => {
  const width = Math.min(900, Math.max(400, Number(size) || 400));
  const encode = (img, t) => (img.isEmpty() ? null : `data:image/jpeg;base64,${withTurn(img.toJPEG(82), t).toString('base64')}`);
  // The preview stored inside the file; needs no RAW codec on the computer
  const stored = async () => {
    for (const tag of ['PreviewImage', 'JpgFromRaw', 'OtherImage', 'ThumbnailImage']) {
      try {
        const jpeg = await engine.tool.extractBinaryTagToBuffer(tag, p);
        const img = nativeImage.createFromBuffer(jpeg);
        if (!img.isEmpty()) return encode(img.resize({ width: Math.min(width, img.getSize().width) }), turnOf(jpeg) || turn);
      } catch { /* try the next one */ }
    }
    return null;
  };
  if (isRaw(p)) { const out = await stored(); if (out) return out; }
  if (nativeImage.createThumbnailFromPath) try { const out = encode(await nativeImage.createThumbnailFromPath(p, { width, height: width })); if (out) return out; } catch { /* no Windows thumbnail */ }
  const img = nativeImage.createFromPath(p);
  if (!img.isEmpty()) return encode(img.resize({ width }));
  // Formats only the browser engine can draw, where the system offers no thumbnail (Linux)
  const type = { '.webp': 'image/webp', '.avif': 'image/avif' }[path.extname(p).toLowerCase()];
  if (type && fs.statSync(p).size < 30e6) return `data:${type};base64,${fs.readFileSync(p).toString('base64')}`;
  return isRaw(p) ? null : stored();
});

// The whole picture, for looking at it large. Handed over as it is on disk where the interface can draw it,
// so colours and rotation stay right; otherwise the best preview there is.
const DRAWABLE = { '.jpg': 'image/jpeg', '.jpeg': 'image/jpeg', '.png': 'image/png', '.webp': 'image/webp', '.avif': 'image/avif' };
handle('preview', async (p, turn) => {
  const type = DRAWABLE[path.extname(p).toLowerCase()];
  if (type) return { type, bytes: await fs.promises.readFile(p) };
  if (!isRaw(p) && nativeImage.createThumbnailFromPath) try {
    const img = await nativeImage.createThumbnailFromPath(p, { width: 1600, height: 1600 });
    if (!img.isEmpty()) return { type: 'image/jpeg', bytes: img.toJPEG(90) };
  } catch { /* the system cannot draw this format */ }
  for (const tag of ['JpgFromRaw', 'PreviewImage', 'OtherImage', 'ThumbnailImage']) {
    try {
      const jpeg = await engine.tool.extractBinaryTagToBuffer(tag, p);
      if (!nativeImage.createFromBuffer(jpeg).isEmpty()) return { type: 'image/jpeg', bytes: turnOf(jpeg) ? jpeg : withTurn(jpeg, turn) };
    } catch { /* try the next one */ }
  }
  return null;
});

const progress = (done, total) => win?.webContents.send('progress', done, total);
handle('apply', (jobs) => engine.apply(jobs, progress));
handle('matchRaws', (photos, folder) => engine.matchRaws(photos, folder));
handle('restore', (pairs, mode) => engine.restore(pairs, mode, progress));
handle('undoInfo', () => engine.undoInfo());
handle('undo', () => engine.undo());
handle('reveal', (p) => shell.showItemInFolder(p));

handle('presets', () => store.presets());
handle('savePresets', (p) => store.savePresets(p));
handle('settings', () => store.settings());
handle('saveSettings', (s) => store.saveSettings(s));
handle('theme', (t) => { nativeTheme.themeSource = ['light', 'dark'].includes(t) ? t : 'system'; });

// Place search. Only the words or coordinates looked up are sent, never anything about the photos.
let lastLookup = 0;
async function nominatim(route, params) {
  const wait = lastLookup + 1100 - Date.now(); // their limit is one request per second
  lastLookup = Date.now() + Math.max(0, wait);
  if (wait > 0) await new Promise((r) => setTimeout(r, wait));
  const url = `https://nominatim.openstreetmap.org/${route}?${new URLSearchParams({ format: 'jsonv2', addressdetails: '1', ...params })}`;
  const r = await net.fetch(url, { headers: { 'User-Agent': AGENT, 'Accept-Language': app.getLocale() }, signal: AbortSignal.timeout(12000) });
  if (!r.ok) throw new Error(`OpenStreetMap answered with ${r.status}`);
  return r.json();
}
const address = (a = {}) => ({ city: a.city || a.town || a.village || a.municipality || '', state: a.state || '', country: a.country || '' });
handle('findPlace', async (q) => (await nominatim('search', { q, limit: '6' })).map((r) => ({ name: r.display_name, lat: Number(r.lat), lng: Number(r.lon), box: r.boundingbox?.map(Number), ...address(r.address) })));
handle('placeAt', async (lat, lng) => address((await nominatim('reverse', { lat: String(lat), lon: String(lng), zoom: '14' })).address));

app.whenReady().then(async () => {
  // On a Mac, copy and paste only work when the menu offers them
  Menu.setApplicationMenu(process.platform === 'darwin' ? Menu.buildFromTemplate([{ role: 'appMenu' }, { role: 'editMenu' }, { role: 'windowMenu' }]) : null);
  const { theme } = store.settings();
  if (['light', 'dark'].includes(theme)) nativeTheme.themeSource = theme;
  // OpenStreetMap asks apps that load its map images to say who they are
  session.defaultSession.webRequest.onBeforeSendHeaders({ urls: ['https://tile.openstreetmap.org/*'] }, (d, done) => done({ requestHeaders: { ...d.requestHeaders, 'User-Agent': AGENT } }));
  session.defaultSession.setPermissionRequestHandler((_w, _p, done) => done(false));
  try { await engine.start(); }
  catch (e) {
    dialog.showErrorBox('Retag cannot start', `ExifTool, which reads and writes the metadata, did not start.${process.platform === 'win32' ? '' : ' It needs Perl to be installed.'}\n\n${e.message}`);
    return app.exit(1);
  }
  createWindow();
});
app.on('window-all-closed', () => app.quit());
let stopped = false;
app.on('before-quit', (e) => {
  if (stopped || !engine.tool) return;
  e.preventDefault(); stopped = true;
  engine.stop().catch(() => {}).finally(() => app.quit());
});
