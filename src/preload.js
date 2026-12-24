const { contextBridge, ipcRenderer, webUtils } = require('electron');
const calls = ['expand', 'read', 'pickPhotos', 'pickFolder', 'pickOne', 'thumb', 'preview', 'apply', 'matchRaws', 'restore', 'undoInfo', 'undo', 'reveal', 'presets', 'savePresets', 'settings', 'saveSettings', 'theme', 'findPlace', 'placeAt'];
const api = Object.fromEntries(calls.map((c) => [c, (...args) => ipcRenderer.invoke(c, ...args)]));
api.pathOf = (file) => webUtils.getPathForFile(file);
api.onProgress = (fn) => { ipcRenderer.on('progress', (_e, done, total) => fn(done, total)); };
contextBridge.exposeInMainWorld('api', api);
