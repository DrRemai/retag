// Reads and writes photo metadata through ExifTool.
const fs = require('node:fs');
const fsp = fs.promises;
const os = require('node:os');
const path = require('node:path');
const { ExifTool } = require('exiftool-vendored');
const F = require('./fields');
const { buildIndex, candidatesFor } = require('./match');

const WRITABLE = new Set(['.jpg', '.jpeg', '.png', '.tif', '.tiff', '.webp', '.heic', '.heif', '.avif', '.jxl', '.psd']);
const RAW = new Set([
  '.arw', '.sr2', '.srf', // Sony
  '.cr3', '.cr2', '.crw', // Canon
  '.nef', '.nrw', // Nikon
  '.raf', // Fujifilm
  '.orf', '.ori', // Olympus, OM System
  '.rw2', // Panasonic
  '.rwl', // Leica
  '.pef', // Pentax
  '.dng', // Adobe, Leica, Ricoh, phones, drones
  '.srw', // Samsung
  '.x3f', // Sigma
  '.3fr', '.fff', // Hasselblad
  '.iiq', // Phase One
  '.gpr', // GoPro
  '.erf', '.mef', '.mos', '.mrw', '.kdc', '.dcr', // Epson, Mamiya, Leaf, Minolta, Kodak
]);
const ext = (p) => path.extname(p).toLowerCase();
const isWritable = (p) => WRITABLE.has(ext(p));
const isRaw = (p) => RAW.has(ext(p));

const KEEP_BATCHES = 3;
const WORKERS = 4;

// ExifTool cannot start from a folder whose path goes past Windows' 260 characters,
// so in that case a working copy is kept in the temp folder.
async function resolveExifTool() {
  if (process.platform !== 'win32') return undefined; // the library finds its own copy, which runs on the system's Perl
  const pkg = path.dirname(require.resolve('exiftool-vendored.exe/package.json'));
  const bin = path.join(pkg, 'bin');
  if (bin.length < 130) return path.join(bin, 'exiftool.exe');
  const { version } = require('exiftool-vendored.exe/package.json');
  const target = path.join(os.tmpdir(), `retag-exiftool-${version}`);
  const done = path.join(target, '.complete');
  if (!fs.existsSync(done) || !fs.existsSync(path.join(target, 'exiftool.exe'))) {
    await fsp.cp(bin, target, { recursive: true, force: true });
    await fsp.writeFile(done, '');
  }
  return path.join(target, 'exiftool.exe');
}

async function pool(items, size, fn) {
  const out = new Array(items.length);
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(size, items.length) }, async () => {
    while (next < items.length) { const i = next++; out[i] = await fn(items[i], i); }
  }));
  return out;
}

// Cameras pad empty names with spaces or zero bytes
const list = (v) => (v == null ? [] : Array.isArray(v) ? v : [v]).map((x) => String(x).replace(/\0/g, '').trim()).filter(Boolean);

// ExifTool output -> the plain text values the interface shows
function toValues(t) {
  const first = (...keys) => {
    for (const k of keys) {
      const v = t[k];
      if (v != null && String(v).trim() !== '' && !/^-+$/.test(String(v).trim())) {
        const one = Array.isArray(v) ? v[0] : v;
        return typeof one === 'string' ? one.trim() : one;
      }
    }
    return undefined;
  };
  const positive = (v) => (Number(v) > 0 ? Number(v) : undefined);
  const v = {};
  const set = (key, value) => { if (value !== undefined && value !== '') v[key] = String(value); };

  set('make', first('IFD0:Make', 'XMP-tiff:Make'));
  set('model', first('IFD0:Model', 'XMP-tiff:Model'));
  set('lensMake', first('ExifIFD:LensMake', 'XMP-exifEX:LensMake'));
  set('lensModel', first('ExifIFD:LensModel', 'XMP-exifEX:LensModel', 'XMP-aux:Lens'));
  const focal = positive(first('ExifIFD:FocalLength', 'XMP-exif:FocalLength'));
  if (focal) set('focalLength', F.trim(focal, 2));
  const f35 = positive(first('ExifIFD:FocalLengthIn35mmFormat', 'XMP-exif:FocalLengthIn35mmFormat'));
  if (f35) set('focal35', F.trim(f35, 0));
  const fn = positive(first('ExifIFD:FNumber', 'XMP-exif:FNumber'));
  if (fn) set('fNumber', F.trim(fn, 2));
  const et = positive(first('ExifIFD:ExposureTime', 'XMP-exif:ExposureTime'));
  if (et) set('exposureTime', F.formatExposure(et));
  const iso = positive(first('ExifIFD:ISO', 'IFD0:ISO', 'XMP-exif:ISO'));
  if (iso) set('iso', F.trim(iso, 0));

  const when = first('MWG:DateTimeOriginal', 'ExifIFD:DateTimeOriginal', 'XMP-photoshop:DateCreated', 'XMP-exif:DateTimeOriginal');
  const d = when && F.parseDate(when);
  if (d && d.getUTCFullYear() > 0) {
    set('date', F.formatDate(d));
    const z = first('ExifIFD:OffsetTimeOriginal') ?? /([+-]\d\d:\d\d|Z)$/.exec(String(when))?.[1];
    set('tz', (z && F.parseTz(z)) || undefined);
  }

  const lat = first('Composite:GPSLatitude', 'XMP-exif:GPSLatitude');
  const lng = first('Composite:GPSLongitude', 'XMP-exif:GPSLongitude');
  if (lat != null && lng != null && Number.isFinite(Number(lat)) && !(Number(lat) === 0 && Number(lng) === 0)) {
    set('gps', F.formatGps(lat, lng));
  }
  const alt = first('Composite:GPSAltitude', 'GPS:GPSAltitude');
  if (alt != null && Number.isFinite(Number(alt))) set('altitude', F.trim(alt, 1));
  set('sublocation', first('MWG:Location', 'XMP-iptcCore:Location'));
  set('city', first('MWG:City', 'XMP-photoshop:City'));
  set('state', first('MWG:State', 'XMP-photoshop:State'));
  set('country', first('MWG:Country', 'XMP-photoshop:Country'));

  set('title', first('XMP-dc:Title', 'IPTC:ObjectName', 'IFD0:XPTitle'));
  set('caption', first('MWG:Description', 'XMP-dc:Description', 'IFD0:ImageDescription'));
  set('keywords', list(t['MWG:Keywords'] ?? t['XMP-dc:Subject']).join(', '));
  set('artist', list(t['MWG:Creator'] ?? t['XMP-dc:Creator'] ?? t['IFD0:Artist']).join('; '));
  set('copyright', first('MWG:Copyright', 'IFD0:Copyright', 'XMP-dc:Rights'));
  return v;
}

// Edits (+ what the file holds now) -> ExifTool tags. null removes a tag.
// EXIF and XMP are always written together, so programs that read only one of them agree.
function toTags(edits, now, raw) {
  const t = {};
  const both = (keys, value) => { for (const k of keys) t[k] = value === '' ? null : value; };
  const has = (k) => Object.hasOwn(edits, k);
  const numeric = (k) => (edits[k] === '' ? '' : Number(edits[k]));

  if (has('make')) both(['EXIF:Make', 'XMP-tiff:Make'], edits.make);
  if (has('model')) both(['EXIF:Model', 'XMP-tiff:Model'], edits.model);
  if (has('lensMake')) both(['EXIF:LensMake', 'XMP-exifEX:LensMake'], edits.lensMake);
  if (has('lensModel')) both(['EXIF:LensModel', 'XMP-exifEX:LensModel', 'XMP-aux:Lens'], edits.lensModel);
  if (has('focalLength')) both(['EXIF:FocalLength', 'XMP-exif:FocalLength'], numeric('focalLength'));
  if (has('focal35')) both(['EXIF:FocalLengthIn35mmFormat', 'XMP-exif:FocalLengthIn35mmFormat'], numeric('focal35'));
  if (has('fNumber')) both(['EXIF:FNumber', 'EXIF:ApertureValue', 'XMP-exif:FNumber', 'XMP-exif:ApertureValue'], numeric('fNumber'));
  if (has('exposureTime')) {
    both(['EXIF:ExposureTime', 'EXIF:ShutterSpeedValue', 'XMP-exif:ExposureTime', 'XMP-exif:ShutterSpeedValue'],
      edits.exposureTime === '' ? '' : F.parseExposure(edits.exposureTime));
  }
  if (has('iso')) both(['EXIF:ISO', 'XMP-exif:ISO'], numeric('iso'));

  if (has('date') || has('tz') || has('shift')) {
    let date = has('date') ? edits.date : now.date || '';
    const tz = has('tz') ? edits.tz : now.tz || '';
    if (edits.shift) {
      if (!date) throw new Error('There is no date in this photo to move');
      date = F.formatDate(new Date(F.parseDate(date).getTime() + F.parseShift(edits.shift)));
    }
    if (!date && tz) throw new Error('A UTC offset needs a date to go with it');
    const stamp = date ? date.replace(/-/g, ':').replace('T', ' ') : '';
    both(['EXIF:DateTimeOriginal', 'EXIF:CreateDate'], stamp);
    both(['EXIF:OffsetTimeOriginal', 'EXIF:OffsetTimeDigitized'], date ? tz : '');
    both(['EXIF:SubSecTimeOriginal', 'EXIF:SubSecTimeDigitized', 'XMP-exif:DateTimeOriginal', 'XMP-exif:DateTimeDigitized'], '');
    both(['XMP-photoshop:DateCreated', 'XMP-xmp:CreateDate'], stamp && stamp + tz);
    if (raw['IPTC:DateCreated'] != null) {
      both(['IPTC:DateCreated'], stamp && stamp.slice(0, 10));
      both(['IPTC:TimeCreated'], stamp && stamp.slice(11) + (tz || '+00:00'));
    }
  }

  if (has('gps')) {
    if (edits.gps === '') {
      both(['GPS:all', 'XMP-exif:GPSLatitude', 'XMP-exif:GPSLongitude', 'XMP-exif:GPSAltitude', 'XMP-exif:GPSAltitudeRef'], '');
    } else {
      const { lat, lng } = F.parseGps(edits.gps);
      t['EXIF:GPSLatitude'] = Math.abs(lat); t['EXIF:GPSLatitudeRef'] = lat < 0 ? 'S' : 'N';
      t['EXIF:GPSLongitude'] = Math.abs(lng); t['EXIF:GPSLongitudeRef'] = lng < 0 ? 'W' : 'E';
      t['XMP-exif:GPSLatitude'] = lat; t['XMP-exif:GPSLongitude'] = lng;
    }
  }
  if (has('altitude') && !(edits.gps === '' && edits.altitude === '')) {
    const a = numeric('altitude');
    both(['EXIF:GPSAltitude', 'XMP-exif:GPSAltitude'], a === '' ? '' : Math.abs(a));
    both(['EXIF:GPSAltitudeRef', 'XMP-exif:GPSAltitudeRef'], a === '' ? '' : a < 0 ? 1 : 0);
  }
  if (has('sublocation')) both(['MWG:Location'], edits.sublocation);
  if (has('city')) both(['MWG:City'], edits.city);
  if (has('state')) both(['MWG:State'], edits.state);
  if (has('country')) both(['MWG:Country'], edits.country);

  if (has('title')) {
    both(['XMP-dc:Title'], edits.title);
    if (raw['IPTC:ObjectName'] != null) both(['IPTC:ObjectName'], edits.title);
    if (raw['IFD0:XPTitle'] != null) both(['EXIF:XPTitle'], edits.title);
  }
  if (has('caption')) both(['MWG:Description'], edits.caption);
  if (has('keywords') || edits.addKeywords) {
    const words = F.splitKeywords([has('keywords') ? edits.keywords : now.keywords || '', edits.addKeywords || ''].join(','));
    t['MWG:Keywords'] = words.length ? words : null;
    if (raw['IFD0:XPKeywords'] != null) t['EXIF:XPKeywords'] = words.length ? words.join(';') : null;
  }
  if (has('artist')) {
    const names = edits.artist.split(';').map((s) => s.trim()).filter(Boolean);
    t['MWG:Creator'] = names.length ? names : null;
  }
  if (has('copyright')) both(['MWG:Copyright'], edits.copyright);

  // Text goes to ExifTool with HTML entities decoded on the way in: once for plain tags, twice for
  // MWG tags. A literal "&amp;" in a caption has to be protected once per round.
  for (const k of Object.keys(t)) {
    const protect = (v) => {
      if (typeof v !== 'string') return v;
      const once = v.replace(/&/g, '&#38;');
      return k.startsWith('MWG:') ? once.replace(/&/g, '&#38;') : once;
    };
    t[k] = Array.isArray(t[k]) ? t[k].map(protect) : protect(t[k]);
  }
  return t;
}

// What the file should say once the edits are written
function expected(edits, now) {
  const want = { ...edits };
  delete want.shift; delete want.addKeywords;
  if (edits.shift) {
    const base = Object.hasOwn(edits, 'date') ? edits.date : now.date;
    want.date = F.formatDate(new Date(F.parseDate(base).getTime() + F.parseShift(edits.shift)));
  }
  if (edits.addKeywords) {
    want.keywords = F.splitKeywords([edits.keywords ?? now.keywords ?? '', edits.addKeywords].join(',')).join(', ');
  }
  if (want.date === '') delete want.tz;
  return want;
}
const same = (key, a = '', b = '') => {
  if (key === 'caption') return a.replace(/\r\n/g, '\n').trim() === b.replace(/\r\n/g, '\n').trim();
  if (key === 'gps' && a && b) {
    const [p, q] = [F.parseGps(a), F.parseGps(b)];
    return Math.abs(p.lat - q.lat) < 3e-5 && Math.abs(p.lng - q.lng) < 3e-5;
  }
  if (key === 'exposureTime' && a && b) return Math.abs(F.parseExposure(a) / F.parseExposure(b) - 1) < 0.02;
  return a === b;
};

// Shooting details worth restoring from a RAW that have no box of their own in the interface
const RAW_EXTRAS = ['ExposureProgram', 'MeteringMode', 'Flash', 'WhiteBalance', 'ExposureCompensation', 'LightSource', 'SceneCaptureType', 'LensInfo'];

class Engine {
  constructor(dataDir) { this.backupDir = path.join(dataDir, 'undo'); this.tool = null; this.busy = false; }

  async start() {
    const exe = await resolveExifTool();
    this.tool = new ExifTool({ ...(exe && { exiftoolPath: exe }), useMWG: true, maxProcs: WORKERS, taskTimeoutMillis: 120000 });
    // The MWG rules make ExifTool skip EXIF in unusual places, which is where Panasonic RAWs keep it
    this.rawTool = new ExifTool({ ...(exe && { exiftoolPath: exe }), useMWG: false, maxProcs: 2, taskTimeoutMillis: 120000 });
    return this.tool.version();
  }
  async stop() { await Promise.all([this.tool?.end(), this.rawTool?.end()]); }

  async readTags(file) {
    const raw = isRaw(file);
    const t = await (raw ? this.rawTool : this.tool).readRaw(file, {
      readArgs: ['-n', '-a', '-G1', '-struct', '-EXIF:all', '-XMP:all', '-IPTC:all', ...(raw ? [] : ['-MWG:all']), '-Composite:GPSLatitude', '-Composite:GPSLongitude', '-Composite:GPSAltitude'],
    });
    if (t.errors?.length && !Object.keys(t).some((k) => k.includes(':'))) throw new Error(t.errors[0]);
    // Pentax, Panasonic and older cameras name the lens only in their private notes
    if (raw && !t['ExifIFD:LensModel']) {
      const { LensID } = await this.rawTool.readRaw(file, { readArgs: ['-LensID'] });
      if (LensID && !/unknown|^none|^n\/a|\bor\b|^\d+( \d+)*$/i.test(LensID)) t['ExifIFD:LensModel'] = LensID;
    }
    return t;
  }
  async read(file) {
    const base = { path: file, name: path.basename(file), dir: path.dirname(file), raw: isRaw(file), writable: isWritable(file) };
    try {
      const t = await this.readTags(file);
      return { ...base, ...(base.raw && { turn: Number(t['IFD0:Orientation']) || 1 }), values: toValues(t) };
    }
    catch (e) { return { ...base, values: {}, error: clean(e) }; }
  }

  async expand(paths, accept = (p) => isWritable(p) || isRaw(p)) {
    const out = new Set();
    const walk = async (p) => {
      let entries;
      try { entries = await fsp.readdir(p, { withFileTypes: true }); } catch { return; }
      for (const e of entries) {
        const full = path.join(p, e.name);
        if (e.isDirectory()) { if (!e.name.startsWith('$') && !e.name.startsWith('.')) await walk(full); }
        else if (accept(full)) out.add(full);
      }
    };
    for (const p of paths) {
      try { (await fsp.stat(p)).isDirectory() ? await walk(p) : accept(p) && out.add(p); } catch { /* gone */ }
    }
    return [...out];
  }

  async matchRaws(photos, folder) {
    const index = buildIndex(await this.expand([folder], isRaw));
    return pool(photos, WORKERS, async (file) => {
      const candidates = candidatesFor(file, index);
      let choice = candidates.length === 1 ? candidates[0] : null;
      if (candidates.length > 1) {
        // Camera counters roll over, so names repeat. The capture date tells them apart if the export kept it.
        const { date } = (await this.read(file)).values;
        if (date) {
          const hits = (await Promise.all(candidates.map((c) => this.read(c)))).filter((r) => r.values.date === date);
          if (hits.length === 1) choice = hits[0].path;
        }
      }
      return { path: file, candidates, choice };
    });
  }

  // pairs: [{ path, from }]. mode "missing" fills gaps only; "replace" takes every value the RAW has.
  async restore(pairs, mode, onProgress) {
    const jobs = await pool(pairs, WORKERS, async ({ path: file, from }) => {
      const [target, source] = [await this.read(file), await this.read(from)];
      if (source.error) return { path: file, failed: `Could not read ${source.name}: ${source.error}` };
      const edits = {};
      for (const [k, v] of Object.entries(source.values)) if (mode === 'replace' || !target.values[k]) edits[k] = v;
      // an offset only makes sense next to the date it came with
      if (edits.tz && !edits.date && target.values.date !== source.values.date) delete edits.tz;
      return { path: file, edits, extrasFrom: mode === 'replace' || !target.values.exposureTime ? from : null };
    });
    return this.apply(jobs, onProgress);
  }

  // jobs: [{ path, edits }]
  async apply(jobs, onProgress = () => {}) {
    if (this.busy) throw new Error('Still writing the previous changes');
    this.busy = true;
    try {
      const id = String(Date.now());
      const dir = path.join(this.backupDir, id);
      await fsp.mkdir(dir, { recursive: true });
      const need = (await Promise.all(jobs.map((j) => fsp.stat(j.path).then((s) => s.size, () => 0)))).reduce((a, b) => a + b, 0);
      const disk = await fsp.statfs(dir);
      if (disk.bavail * disk.bsize < need * 1.1 + 50e6) {
        await fsp.rm(dir, { recursive: true, force: true });
        throw new Error('Not enough disk space to keep undo copies, so nothing was written');
      }
      let done = 0;
      const items = [];
      const results = await pool(jobs, WORKERS, async (job, i) => {
        const r = await this.#writeOne(job, path.join(dir, `${i}${ext(job.path)}`), items);
        onProgress(++done, jobs.length);
        return r;
      });
      if (items.length) {
        await fsp.writeFile(path.join(dir, 'batch.json'), JSON.stringify({ id, items }, null, 1));
        await this.#prune();
      } else await fsp.rm(dir, { recursive: true, force: true });
      return results;
    } finally { this.busy = false; }
  }

  async #writeOne(job, backup, items) {
    const { path: file } = job;
    let backedUp = false;
    try {
      if (job.failed) throw new Error(job.failed);
      if (!isWritable(file)) throw new Error('This file type is read-only here');
      const raw = await this.readTags(file);
      const now = toValues(raw);
      const tags = toTags(job.edits, now, raw);
      if (!Object.keys(tags).length && !job.extrasFrom) return { path: file, ok: true, unchanged: true, photo: await this.read(file) };
      const before = await fsp.stat(file);
      await fsp.copyFile(file, backup);
      backedUp = true;
      const writeArgs = ['-n', '-overwrite_original'];
      if (job.extrasFrom) writeArgs.push('-tagsFromFile', job.extrasFrom, ...RAW_EXTRAS.map((x) => `-EXIF:${x}<EXIF:${x}`));
      const res = await this.tool.write(file, tags, { writeArgs });
      const after = await fsp.stat(file);
      items.push({ path: file, backup, size: after.size, mtimeMs: after.mtimeMs, oldAtimeMs: before.atimeMs, oldMtimeMs: before.mtimeMs });

      const photo = await this.read(file);
      const want = expected(job.edits, now);
      const off = Object.keys(want).filter((k) => !same(k, want[k], photo.values[k]));
      if (off.length) {
        const names = off.map((k) => F.BY_KEY[k].label).join(', ');
        return { path: file, ok: false, photo, error: `Written, but these did not stick: ${names}${res.warnings?.length ? ` (${res.warnings[0]})` : ''}` };
      }
      return { path: file, ok: true, photo };
    } catch (e) {
      if (backedUp && !items.some((x) => x.backup === backup)) await fsp.rm(backup, { force: true });
      return { path: file, ok: false, error: clean(e) };
    }
  }

  async #batches() {
    const names = await fsp.readdir(this.backupDir).catch(() => []);
    return names.filter((n) => /^\d+$/.test(n)).sort((a, b) => b - a);
  }
  async #prune() {
    for (const id of (await this.#batches()).slice(KEEP_BATCHES)) await fsp.rm(path.join(this.backupDir, id), { recursive: true, force: true });
  }
  async undoInfo() {
    for (const id of await this.#batches()) {
      try { return { id, count: JSON.parse(await fsp.readFile(path.join(this.backupDir, id, 'batch.json'), 'utf8')).items.length }; } catch { /* unfinished batch */ }
    }
    return null;
  }
  async undo() {
    const info = await this.undoInfo();
    if (!info || this.busy) return null;
    this.busy = true;
    try {
      const dir = path.join(this.backupDir, info.id);
      const { items } = JSON.parse(await fsp.readFile(path.join(dir, 'batch.json'), 'utf8'));
      const restored = [], skipped = [];
      for (const it of items) {
        try {
          const now = await fsp.stat(it.path);
          // Never overwrite a file that something else has changed since
          if (now.size !== it.size || Math.abs(now.mtimeMs - it.mtimeMs) > 2) { skipped.push({ path: it.path, error: 'Changed since, so it was left as it is' }); continue; }
          await fsp.copyFile(it.backup, it.path);
          await fsp.utimes(it.path, it.oldAtimeMs / 1000, it.oldMtimeMs / 1000);
          restored.push(it.path);
        } catch (e) { skipped.push({ path: it.path, error: e.code === 'ENOENT' ? 'Moved or deleted since' : clean(e) }); }
      }
      await fsp.rm(dir, { recursive: true, force: true });
      return { photos: await pool(restored, WORKERS, (p) => this.read(p)), skipped };
    } finally { this.busy = false; }
  }
}

function clean(e) {
  return String(e?.message ?? e).replace(/^Error:\s*/i, '').replace(/\s+-\s+((\/\/\?\/)?[A-Za-z]:[\\/]|\/).*$/s, '').trim();
}

module.exports = { Engine, RAW, WRITABLE, isRaw, isWritable, toTags, toValues };
