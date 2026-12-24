// Draws the app icon from brand/icon.svg in every size and format the systems want. Run by: npm run assets
const { app, BrowserWindow } = require('electron');
const fs = require('node:fs');
const path = require('node:path');
const brand = path.join(__dirname, '..', 'brand');

app.whenReady().then(async () => {
  const svg = `data:image/svg+xml;base64,${fs.readFileSync(path.join(brand, 'icon.svg')).toString('base64')}`;
  const win = new BrowserWindow({ show: false });
  await win.loadURL('data:text/html,<title>icons</title>');
  const png = {};
  for (const size of [16, 24, 32, 48, 64, 128, 256, 512, 1024]) {
    const url = await win.webContents.executeJavaScript(`new Promise((done, fail) => { const i = new Image(); i.onerror = fail; i.onload = () => { const c = document.createElement('canvas'); c.width = c.height = ${size}; const x = c.getContext('2d'); x.imageSmoothingQuality = 'high'; x.drawImage(i, 0, 0, ${size}, ${size}); done(c.toDataURL('image/png')); }; i.src = ${JSON.stringify(svg)}; })`);
    png[size] = Buffer.from(url.split(',')[1], 'base64');
  }
  fs.writeFileSync(path.join(brand, 'icon.png'), png[1024]);
  fs.writeFileSync(path.join(__dirname, '..', 'src', 'ui', 'icon.png'), png[256]);
  fs.copyFileSync(path.join(brand, 'icon.svg'), path.join(__dirname, '..', 'src', 'ui', 'logo.svg'));

  // Windows .ico: a small directory followed by the PNGs
  const sizes = [16, 24, 32, 48, 64, 128, 256];
  const head = Buffer.alloc(6 + 16 * sizes.length);
  head.writeUInt16LE(1, 2); head.writeUInt16LE(sizes.length, 4);
  let at = head.length;
  sizes.forEach((s, i) => {
    const o = 6 + 16 * i;
    head.writeUInt8(s % 256, o); head.writeUInt8(s % 256, o + 1); head.writeUInt16LE(1, o + 4); head.writeUInt16LE(32, o + 6);
    head.writeUInt32LE(png[s].length, o + 8); head.writeUInt32LE(at, o + 12); at += png[s].length;
  });
  fs.writeFileSync(path.join(brand, 'icon.ico'), Buffer.concat([head, ...sizes.map((s) => png[s])]));

  // Mac .icns: tagged chunks, each a PNG
  const chunks = [['ic07', 128], ['ic08', 256], ['ic09', 512], ['ic10', 1024], ['ic11', 32], ['ic12', 64], ['ic13', 256], ['ic14', 512]].map(([tag, s]) => {
    const h = Buffer.alloc(8); h.write(tag, 0, 'ascii'); h.writeUInt32BE(png[s].length + 8, 4); return Buffer.concat([h, png[s]]);
  });
  const body = Buffer.concat(chunks); const h = Buffer.alloc(8); h.write('icns', 0, 'ascii'); h.writeUInt32BE(body.length + 8, 4);
  fs.writeFileSync(path.join(brand, 'icon.icns'), Buffer.concat([h, body]));
  console.log('Wrote the app icons');
  app.quit();
}).catch((e) => { console.error(e); app.exit(1); });
