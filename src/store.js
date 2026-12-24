// Presets and settings, kept as readable JSON next to the app.
const fs = require('node:fs');
const path = require('node:path');

const SEED = [{ id: 'sony-a7iii', name: 'Sony A7 III', group: 'camera', fields: { make: 'SONY', model: 'ILCE-7M3' } }];

class Store {
  constructor(dir) { this.dir = dir; fs.mkdirSync(dir, { recursive: true }); }
  #load(name, fallback) {
    const file = path.join(this.dir, name);
    if (!fs.existsSync(file)) return fallback;
    try { return JSON.parse(fs.readFileSync(file, 'utf8')); }
    catch { fs.renameSync(file, `${file}.damaged-${Date.now()}`); return fallback; } // keep it for rescue
  }
  #save(name, value) {
    const file = path.join(this.dir, name);
    fs.writeFileSync(file + '.tmp', JSON.stringify(value, null, 2));
    fs.renameSync(file + '.tmp', file);
  }
  presets() { return this.#load('presets.json', SEED); }
  savePresets(p) { this.#save('presets.json', p); }
  settings() { return this.#load('settings.json', {}); }
  saveSettings(patch) { this.#save('settings.json', { ...this.settings(), ...patch }); }
}
module.exports = { Store };
