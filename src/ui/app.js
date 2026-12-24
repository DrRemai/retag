/* global api, Fields, L, ICONS */
const F = Fields;
const $ = (id) => document.getElementById(id);
const el = (tag, props = {}, ...kids) => { const n = Object.assign(document.createElement(tag), props); n.append(...kids.filter((k) => k != null)); return n; };
const plural = (n, one, many = one + 's') => `${n} ${n === 1 ? one : many}`;
const icon = (name) => {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 -960 960 960'); svg.setAttribute('aria-hidden', 'true');
  const p = document.createElementNS('http://www.w3.org/2000/svg', 'path'); p.setAttribute('d', ICONS[name]);
  svg.append(p); return svg;
};
document.querySelectorAll('[data-icon]').forEach((n) => n.prepend(icon(n.dataset.icon)));
// Changes a button's words without losing its icon
const setText = (n, text) => { const i = n.querySelector('svg'); n.replaceChildren(...(i ? [i] : []), text); };
const iconButton = (name, label) => { const b = el('button', { type: 'button', className: 'iconbtn', title: label }, icon(name)); b.setAttribute('aria-label', label); return b; };
const GROUP_ICON = { camera: 'photo_camera', lens: 'camera', exposure: 'shutter_speed', date: 'calendar_month', place: 'location_on', about: 'notes', credit: 'copyright' };

const photos = new Map();   // path -> { path, name, raw, writable, values, card, ... }
const selected = new Set(); // paths
const edits = {};           // key -> text as typed; '' means remove
let presets = [];
let settings = {};
let anchor = null;
let writing = false;

const CHECKS = [['camera', 'camera'], ['lens', 'lens'], ['date', 'date'], ['place', 'place'], ['credit', 'credit']];
const has = {
  camera: (v) => v.model, lens: (v) => v.lensModel, date: (v) => v.date,
  place: (v) => v.gps || v.city, credit: (v) => v.artist || v.copyright,
};
const label = (g) => F.GROUPS.find((x) => x.id === g).label;

/* ---------- Status ---------- */
let statusTimer;
function say(text, { bad = false, stay = false, undo = false } = {}) {
  clearTimeout(statusTimer);
  $('statusText').textContent = text; $('status').classList.toggle('bad', bad); $('status').hidden = !text; $('statusUndo').hidden = !undo;
  if (text && !stay) statusTimer = setTimeout(() => { $('status').hidden = true; }, bad || undo ? 12000 : 5000);
}
function progress(done, total) {
  $('progress').hidden = !total || done >= total;
  $('progress').firstElementChild.style.width = total ? `${(done / total) * 100}%` : 0;
}
const guard = (fn) => async (...a) => { try { return await fn(...a); } catch (e) { say(String(e.message).replace(/^Error invoking remote method '\w+': (Error: )?/, ''), { bad: true }); progress(0, 0); } };

/* ---------- Photos ---------- */
const thumbs = new IntersectionObserver((entries) => {
  for (const e of entries) if (e.isIntersecting) { thumbs.unobserve(e.target); loadThumb(e.target.dataset.path); }
}, { root: $('grid'), rootMargin: '400px' });

async function loadThumb(p) {
  const width = thumbWidth();
  photos.get(p).thumbWidth = width;
  const src = await api.thumb(p, width, photos.get(p).turn).catch(() => null);
  const frame = photos.get(p)?.card.querySelector('.frame');
  if (frame && photos.get(p).thumbWidth === width) frame.replaceChildren(src ? el('img', { src, alt: '', draggable: false }) : el('span', { textContent: 'No preview' }));
}

const addPaths = guard(async (paths) => {
  if (!paths?.length) return;
  say('Looking for photos', { stay: true });
  const all = await api.expand(paths);
  const fresh = all.filter((p) => !photos.has(p));
  if (!fresh.length) return say(all.length ? 'Those photos are already on the list' : 'No photos found there that this app can read', { bad: !all.length });
  // New exports are selected straight away, ready to tag
  selected.clear(); view.show = 'all';
  for (const p of fresh) {
    const card = el('div', { className: 'photo', tabIndex: 0 });
    card.setAttribute('role', 'option'); card.dataset.path = p;
    card.append(el('div', { className: 'frame' }), el('div', { className: 'tick' }, icon('check')), zoom(p), el('div', { className: 'name', textContent: p.split(/[\\/]/).pop(), title: p }), el('div', { className: 'sub', textContent: 'Reading' }));
    photos.set(p, { path: p, name: p.split(/[\\/]/).pop(), values: {}, loading: true, card });
    $('grid').append(card);
  }
  render();
  let done = 0;
  await Promise.all(fresh.map(async (p) => {
    const info = await api.read(p);
    if (photos.has(p)) {
      update(info);
      if (info.writable && !info.error) selected.add(p);
      thumbs.observe(photos.get(p).card);
    }
    progress(++done, fresh.length);
  }));
  anchor = fresh[0];
  say(`Added ${plural(fresh.length, 'photo')}`);
  render();
});

function update(info, problem = null) {
  const p = photos.get(info.path);
  if (!p) return;
  Object.assign(p, info, { loading: false, problem });
  if (!info.error) delete p.error;
  const missing = CHECKS.filter(([k]) => !has[k](p.values)).map(([, word]) => word);
  const full = !missing.length;
  const text = p.error ? 'Could not be read' : full ? 'Nothing missing' : missing.length === CHECKS.length ? 'No metadata' : `No ${missing.join(', ')}`;
  const sub = p.card.querySelector('.sub');
  sub.classList.toggle('full', full);
  sub.replaceChildren(...(full ? [icon('check_circle')] : []), p.raw ? `RAW, read only. ${full ? '' : text}` : text);
  p.card.setAttribute('aria-label', `${p.name}. ${p.raw ? 'RAW, read only. ' : ''}${text}`);
  p.card.querySelector('.note')?.remove();
  if (p.error || problem) p.card.append(el('div', { className: 'note' }, icon('error'), el('span', { textContent: p.error || problem })));
}

/* ---------- Filter, order and size ---------- */
const view = { show: 'all', sort: 'name', size: 188 };
let shown = []; // paths on screen, in order
const lacks = (p, what) => (what === 'bare' ? CHECKS.every(([k]) => !has[k](p.values)) : !has[what](p.values));
const SHOW = { all: 'All photos', bare: 'No metadata', ...Object.fromEntries(CHECKS.map(([k, word]) => [k, `No ${word}`])) };
const fits = (p, what) => what === 'all' || (!p.raw && !p.loading && !p.error && lacks(p, what));
// A photo with a problem stays in sight, whatever the filter, so its message can be read
const isShown = (p) => fits(p, view.show) || Boolean(p.problem);

const { compare } = new Intl.Collator(undefined, { numeric: true });
const stem = (p) => p.name.replace(/\.[^.]+$/, '');
const byName = (a, b) => compare(stem(a), stem(b)) || compare(a.path, b.path);
// Photos without a date come last either way
const byDate = (way) => (a, b) => {
  const [x, y] = [a.values.date, b.values.date];
  return x === y ? byName(a, b) : !x ? 1 : !y ? -1 : x < y ? -way : way;
};
const SORT = { name: ['Name, A to Z', byName], nameDown: ['Name, Z to A', (a, b) => byName(b, a)], oldest: ['Oldest first', byDate(1)], newest: ['Newest first', byDate(-1)] };

function arrange() {
  const order = [...photos.values()].sort(SORT[view.sort][1]);
  shown = [];
  for (const p of order) {
    const on = isShown(p);
    p.card.hidden = !on;
    // What cannot be seen is never selected, so nothing is written to a hidden photo
    if (on) shown.push(p.path); else selected.delete(p.path);
  }
  if (anchor && !shown.includes(anchor)) anchor = null;
  const cards = $('grid').children;
  if (order.some((p, i) => cards[i] !== p.card)) {
    const focused = document.activeElement;
    $('grid').append(...order.map((p) => p.card));
    if (focused?.closest('.photo')) focused.focus({ preventScroll: true });
  }
  for (const o of $('show').options) {
    const n = [...photos.values()].filter((p) => fits(p, o.value)).length;
    const text = `${SHOW[o.value]} (${n})`;
    if (o.textContent !== text) o.textContent = text;
    o.disabled = !n && o.value !== view.show;
  }
  $('show').value = view.show;
  $('show').parentElement.classList.toggle('on', view.show !== 'all');
  $('grid').hidden = !shown.length;
  $('nothing').hidden = !photos.size || shown.length > 0;
  $('nothingText').textContent = view.show === 'bare' ? 'Every photo has some metadata now' : view.show === 'all' ? '' : `Every photo has a ${CHECKS.find(([k]) => k === view.show)[1]} now`;
}
function showOnly(what) { view.show = what; render(); $('grid').scrollTop = 0; }

// Sharp thumbnails at any size, without loading more than the size needs
const thumbWidth = () => (view.size * 1.2 * devicePixelRatio > 400 ? 900 : 400);
function resize(size) {
  view.size = size;
  $('grid').style.setProperty('--size', `${size}px`);
  const r = $('size'); r.value = size; r.style.setProperty('--fill', `${((size - r.min) / (r.max - r.min)) * 100}%`);
}
$('show').append(...Object.keys(SHOW).map((k) => el('option', { value: k })));
$('sort').append(...Object.entries(SORT).map(([k, [text]]) => el('option', { value: k, textContent: text })));
$('show').onchange = () => showOnly($('show').value);
$('showAll').onclick = () => showOnly('all');
$('sort').onchange = () => { view.sort = $('sort').value; remember({ sort: view.sort }); render(); $('grid').scrollTop = 0; };
$('size').oninput = () => resize(Number($('size').value));
$('size').onchange = () => { remember({ size: view.size }); for (const p of photos.values()) if (p.thumbWidth < thumbWidth()) thumbs.observe(p.card); };

/* ---------- Large preview ---------- */
let viewing = null, viewUrl = null;
function zoom(p) {
  const b = iconButton('zoom_in', 'See it large (Space)');
  // The keyboard has the space bar for this, so the button is only there for the mouse
  b.classList.add('zoom'); b.tabIndex = -1; b.setAttribute('aria-hidden', 'true');
  b.onclick = (e) => { e.stopPropagation(); openViewer(p); };
  b.ondblclick = (e) => e.stopPropagation();
  return b;
}
function openViewer(p) { $('viewer').showModal(); view1(p); }
async function view1(path) {
  const p = photos.get(path); viewing = path;
  const at = shown.indexOf(path);
  $('viewName').textContent = p.name; $('viewName').title = path;
  $('viewInfo').textContent = ['camera', 'lens', 'exposure', 'date'].flatMap((g) => LINES[g]).filter(([k]) => k !== 'make' && p.values[k]).map(([k, fmt = (v) => v]) => fmt(p.values[k])).join(', ') || p.card.querySelector('.sub').textContent;
  $('viewCount').textContent = `${at + 1} of ${shown.length}`;
  $('viewBack').disabled = at <= 0; $('viewNext').disabled = at >= shown.length - 1;
  // The thumbnail fills in until the real picture has loaded
  const img = $('viewImage'); const small = p.card.querySelector('.frame img')?.src;
  img.classList.add('waiting'); img.hidden = !small; $('viewNone').hidden = true;
  if (small) img.src = small; else img.removeAttribute('src');
  const big = await api.preview(path, p.turn).catch(() => null);
  if (viewing !== path) return; // already on to the next one
  let url = null;
  if (big) {
    url = URL.createObjectURL(new Blob([big.bytes], { type: big.type }));
    const test = el('img', { src: url });
    try { await test.decode(); } catch { URL.revokeObjectURL(url); url = null; }
    if (viewing !== path) { if (url) URL.revokeObjectURL(url); return; }
  }
  if (viewUrl) URL.revokeObjectURL(viewUrl);
  viewUrl = url;
  if (url) { img.src = url; img.hidden = false; }
  img.classList.remove('waiting');
  $('viewNone').hidden = Boolean(url || small);
}
function step(by) { const next = shown[shown.indexOf(viewing) + by]; if (next) view1(next); }
$('viewBack').onclick = () => step(-1);
$('viewNext').onclick = () => step(1);
// Keeps the keyboard on the picture, so the space bar still closes it after using the mouse
for (const id of ['viewBack', 'viewNext']) $(id).onmousedown = (e) => e.preventDefault();
$('viewClose').onclick = () => $('viewer').close();
$('viewReveal').onclick = () => api.reveal(viewing);
$('viewer').addEventListener('click', (e) => { if (e.target === $('viewer') || e.target === $('stage')) $('viewer').close(); });
$('viewer').addEventListener('keydown', (e) => {
  if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') { e.preventDefault(); step(e.key === 'ArrowLeft' ? -1 : 1); }
  if (e.key === ' ' && !e.target.closest('button')) { e.preventDefault(); if (!e.repeat) $('viewer').close(); }
});
$('viewer').addEventListener('close', () => {
  photos.get(viewing)?.card.focus(); viewing = null;
  $('viewImage').removeAttribute('src');
  if (viewUrl) URL.revokeObjectURL(viewUrl);
  viewUrl = null;
});

function selectClick(path, ev) {
  const order = shown;
  if (ev.shiftKey && anchor && photos.has(anchor)) {
    const [a, b] = [order.indexOf(anchor), order.indexOf(path)].sort((x, y) => x - y);
    if (!ev.ctrlKey && !ev.metaKey) selected.clear();
    order.slice(a, b + 1).forEach((p) => selected.add(p));
  } else {
    if (ev.ctrlKey || ev.metaKey) selected.has(path) ? selected.delete(path) : selected.add(path);
    else { selected.clear(); selected.add(path); }
    anchor = path;
  }
  render();
}
$('grid').addEventListener('click', (e) => {
  const card = e.target.closest('.photo');
  if (card) selectClick(card.dataset.path, e); else { selected.clear(); render(); }
});
$('grid').addEventListener('dblclick', (e) => { const c = e.target.closest('.photo'); if (c) openViewer(c.dataset.path); });
$('grid').addEventListener('keydown', (e) => {
  const card = e.target.closest('.photo');
  if (!card) return;
  if (e.key === ' ' && !e.ctrlKey && !e.metaKey && !e.shiftKey) { e.preventDefault(); if (!e.repeat) openViewer(card.dataset.path); }
  else if (e.key === ' ' || e.key === 'Enter') { e.preventDefault(); selectClick(card.dataset.path, { ctrlKey: e.key === ' ', shiftKey: e.shiftKey }); }
  const cols = getComputedStyle($('grid')).gridTemplateColumns.split(' ').length;
  const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols, ArrowUp: -cols }[e.key];
  if (step) { e.preventDefault(); photos.get(shown[shown.indexOf(card.dataset.path) + step])?.card.focus(); }
});
document.addEventListener('keydown', (e) => {
  if (document.querySelector('dialog[open]') || e.target.matches('input, textarea, select, option')) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') { e.preventDefault(); selectAll(); }
  if (e.key === ' ' && e.target === document.body && !e.repeat) { const first = shown.find((p) => selected.has(p)); if (first) { e.preventDefault(); openViewer(first); } }
  if (e.key === 'Delete' || (e.metaKey && e.key === 'Backspace')) removeSelected();
});
const selectAll = () => { shown.forEach((p) => selected.add(p)); render(); };
function removeSelected() {
  if (writing) return;
  for (const p of selected) { photos.get(p).card.remove(); photos.delete(p); }
  selected.clear(); render();
  if (!photos.size) $('add').focus();
}

const targets = () => [...photos.values()].filter((p) => selected.has(p.path) && p.writable && !p.error && !p.loading);

/* ---------- Form ---------- */
const boxes = {};
const sections = {};
function buildForm() {
  for (const g of F.GROUPS) {
    const fields = el('div', { className: 'fields' });
    for (const f of F.FIELDS.filter((x) => x.group === g.id)) fields.append(buildField(f));
    const actions = el('div', { className: 'group-actions' });
    if (g.id === 'place') {
      const b = el('button', { type: 'button', className: 'btn tonal', id: 'openMap' }, icon('map'), 'Pick on map');
      b.onclick = openMap; actions.append(b, el('span', { className: 'gap' }));
    }
    const save = el('button', { type: 'button', className: 'btn text', title: `Save the ${g.label.toLowerCase()} values as a preset` }, icon('bookmark_add'), 'Save as preset');
    save.onclick = () => savePreset(g.id);
    actions.append(save);

    const sum = el('small'); const badge = el('span', { className: 'badge', hidden: true });
    const head = el('button', { type: 'button', className: 'group-head' }, icon(GROUP_ICON[g.id]), el('span', {}, el('b', { textContent: g.label }), sum), el('span', {}, badge), icon('keyboard_arrow_down'));
    const body = el('div', { className: 'group-body', id: `g-${g.id}` }, el('div', {}, fields, actions));
    head.setAttribute('aria-controls', body.id);
    const box = el('section', { className: 'group' }, el('h3', {}, head), body);
    sections[g.id] = { box, head, sum, badge };
    head.onclick = () => { openGroup(g.id, !box.classList.contains('open')); remember({ open: Object.keys(sections).filter((k) => sections[k].box.classList.contains('open')) }); };
    openGroup(g.id, false);
    $('form').append(box);
  }
}
function openGroup(id, open) { sections[id].box.classList.toggle('open', open); sections[id].head.setAttribute('aria-expanded', open); }

// One line per section saying what the selected photos hold, with pending changes already counted in
const LINES = {
  camera: [['make'], ['model']], lens: [['lensModel'], ['focalLength', (v) => `${v} mm`]],
  exposure: [['fNumber', (v) => `f/${v}`], ['exposureTime', (v) => `${v} s`], ['iso', (v) => `ISO ${v}`]],
  date: [['date', (v) => { const d = F.parseDate(v); return d ? d.toLocaleString(undefined, { timeZone: 'UTC', dateStyle: 'medium', timeStyle: 'short' }) : v; }], ['shift', (v) => `moved by ${v}`]],
  place: [['sublocation'], ['city'], ['country']], about: [['title'], ['keywords'], ['addKeywords', (v) => `+ ${v}`]], credit: [['artist'], ['copyright']],
};
function renderSummary(id) {
  const s = sections[id];
  const keys = F.FIELDS.filter((f) => f.group === id).map((f) => f.key);
  const changed = keys.filter((k) => Object.hasOwn(edits, k));
  const wrong = changed.filter((k) => F.normalize(k, edits[k]).error);
  const parts = []; let mixed = false;
  for (const [k, fmt = (v) => v] of LINES[id]) {
    const now = Object.hasOwn(edits, k) ? { value: F.normalize(k, edits[k]).value ?? edits[k] } : F.BY_KEY[k].action ? { value: '' } : shared(k);
    if (now.mixed) mixed = true; else if (now.value) parts.push(fmt(now.value));
  }
  let text = parts.join(', ');
  if (!text) {
    const other = keys.find((k) => !F.BY_KEY[k].action && (Object.hasOwn(edits, k) ? edits[k] : shared(k).value));
    text = other ? `${F.BY_KEY[other].label}: ${Object.hasOwn(edits, other) ? edits[other] : shared(other).value}` : '';
  }
  if (mixed && !changed.length) text = text ? `${text}, the rest differs` : 'Different in each photo';
  if (wrong.length) text = `Check ${wrong.map((k) => F.BY_KEY[k].label.toLowerCase()).join(', ')}`;
  s.sum.textContent = text || (changed.length ? 'Will be removed' : mixed ? 'Different in each photo' : 'Not set');
  s.badge.hidden = !changed.length; s.badge.textContent = changed.length; s.badge.title = plural(changed.length, 'change');
  s.box.classList.toggle('changed', changed.length > 0); s.box.classList.toggle('wrong', wrong.length > 0);
}
function buildField(f) {
  const input = el(f.type === 'textarea' ? 'textarea' : 'input', { id: `f-${f.key}`, spellcheck: false });
  if (f.type !== 'textarea') input.type = f.type || 'text';
  if (f.type === 'datetime-local') input.step = 1;
  const btn = iconButton('close', '');
  const msg = el('div', { className: 'msg', id: `m-${f.key}`, hidden: true });
  input.setAttribute('aria-describedby', msg.id);
  const box = el('div', { className: `field${f.wide ? ' wide' : ''}` }, el('div', { className: 'box' }, input, btn), el('label', { htmlFor: input.id, textContent: f.label }), msg);
  boxes[f.key] = { f, input, btn, msg, box };

  input.addEventListener('input', () => {
    if (input.validity.badInput) return; // a date that is only half typed
    const now = shared(f.key);
    if (input.value === '' && (now.mixed || !now.value)) delete edits[f.key];
    else edits[f.key] = input.value;
    renderField(f.key, true); renderRest();
  });
  input.addEventListener('blur', () => {
    if (Object.hasOwn(edits, f.key)) {
      const n = F.normalize(f.key, edits[f.key]);
      if (!n.error) edits[f.key] = n.value;
      const now = shared(f.key);
      if (!now.mixed && now.value === edits[f.key]) delete edits[f.key]; // back to what it was
    }
    renderField(f.key); renderRest();
  });
  btn.onclick = () => {
    if (Object.hasOwn(edits, f.key)) delete edits[f.key]; else edits[f.key] = '';
    render(); input.focus();
  };
  return box;
}

// What the selected photos hold: one shared value, or several
function shared(key) {
  const vals = new Set([...selected].map((p) => photos.get(p)).filter((p) => !p.loading && !p.error).map((p) => p.values[key] ?? ''));
  return vals.size > 1 ? { mixed: true, value: '' } : { mixed: false, value: [...vals][0] ?? '' };
}

function renderField(key, typing = false) {
  const { f, input, btn, msg, box } = boxes[key];
  const now = f.action ? { mixed: false, value: '' } : shared(key);
  const edited = Object.hasOwn(edits, key);
  const removing = edited && edits[key] === '';
  const problem = edited ? F.normalize(key, edits[key]).error : null;
  if (!typing) input.value = edited ? edits[key] : now.value;
  input.placeholder = removing ? 'Will be removed' : now.mixed ? (f.wide ? 'Different in each photo' : 'Varies') : f.hint || '';
  // The label floats up whenever something else needs its place
  box.classList.toggle('float', Boolean(input.value) || removing || (now.mixed && !edited) || f.type === 'datetime-local');
  box.classList.toggle('edited', edited);
  box.classList.toggle('invalid', Boolean(problem) && !typing);
  input.setAttribute('aria-invalid', Boolean(problem) && !typing);
  btn.hidden = !edited && !now.mixed && !now.value;
  btn.replaceChildren(icon(edited ? 'undo' : 'close'));
  btn.title = edited ? 'Undo this change' : 'Remove from the photos';
  btn.setAttribute('aria-label', `${edited ? 'Undo change to' : 'Remove'} ${f.label}`);
  let text = problem && !typing ? problem : '';
  if (!text && f.type === 'datetime-local') text = removing ? 'Will be removed' : now.mixed && !edited ? 'Different in each photo' : '';
  msg.textContent = text; msg.hidden = !text;
}

function render() {
  arrange();
  for (const [p, info] of photos) info.card.setAttribute('aria-selected', selected.has(p));
  $('empty').hidden = photos.size > 0;
  $('selectbar').hidden = photos.size === 0;
  $('count').textContent = selected.size ? `${selected.size} of ${shown.length} selected` : view.show === 'all' ? plural(photos.size, 'photo') : `${shown.length} of ${plural(photos.size, 'photo')}`;
  for (const k of Object.keys(boxes)) renderField(k);
  renderRest();
}
function renderRest() {
  renderPresets();
  for (const id of Object.keys(sections)) renderSummary(id);
  const n = targets().length;
  const changes = Object.keys(edits).length;
  const invalid = Object.keys(edits).filter((k) => F.normalize(k, edits[k]).error);
  const skipped = [...selected].filter((p) => photos.get(p).raw).length;
  let text;
  if (!photos.size) text = 'Add photos to see and change their metadata.';
  else if (invalid.length) text = `Check ${invalid.map((k) => F.BY_KEY[k].label.toLowerCase()).join(', ')}.`;
  else if (!changes) text = 'Pick a preset or fill in a field.';
  else if (!n) text = `${plural(changes, 'change')} ready. Select the photos to write to.`;
  else text = `${plural(changes, 'change')} ready.${skipped ? ` ${plural(skipped, 'RAW file')} will be left alone.` : ''}`;
  $('summary').textContent = text;
  setText($('apply'), n && changes ? `Write to ${plural(n, 'photo')}` : 'Write');
  $('apply').disabled = writing || !n || !changes || invalid.length > 0;
  $('discard').disabled = writing || !changes;
  $('restore').disabled = writing || !targets().length;
  $('fillFrom').disabled = writing;
  $('selectAll').disabled = selected.size === shown.length;
  $('selectNone').disabled = $('remove').disabled = !selected.size;
}

/* ---------- Writing ---------- */
api.onProgress((done, total) => { if (writing) { progress(done, total); say(`Writing ${done} of ${total}`, { stay: true }); } });

async function write(job, verb) {
  writing = true; renderRest(); $('undo').disabled = true;
  try {
    const results = await job();
    for (const r of results) {
      if (r.photo) update(r.photo, r.ok ? null : r.error);
      else { const p = photos.get(r.path); if (p) update({ path: p.path, values: p.values }, r.error); }
    }
    const bad = results.filter((r) => !r.ok).length;
    const good = results.length - bad;
    if (bad) say(`${good ? `${verb} ${plural(good, 'photo')}. ` : ''}${plural(bad, 'photo')} had a problem, shown under the photo.`, { bad: true });
    else {
      const gone = results.filter((r) => photos.has(r.path) && !isShown(photos.get(r.path))).length;
      say(`${verb} ${plural(good, 'photo')}${gone ? `. ${gone === good ? (good === 1 ? 'It is' : 'They are') : `${gone} of them ${gone === 1 ? 'is' : 'are'}`} no longer under “${SHOW[view.show]}”.` : ''}`, { undo: true });
    }
    return bad === 0;
  } finally { writing = false; progress(0, 0); await refreshUndo(); render(); }
}
$('apply').onclick = guard(async () => {
  const clean = Object.fromEntries(Object.entries(edits).map(([k, v]) => [k, F.normalize(k, v).value]));
  const ok = await write(() => api.apply(targets().map((p) => ({ path: p.path, edits: clean }))), 'Written to');
  // Moving the time twice by accident would be easy, so that one never stays behind
  if (ok) clearEdits(); else delete edits.shift;
  render();
});
const clearEdits = () => { for (const k of Object.keys(edits)) delete edits[k]; };
$('discard').onclick = () => { clearEdits(); render(); };

async function refreshUndo() {
  const info = await api.undoInfo();
  $('undo').disabled = !info || writing;
  $('undo').title = info ? `Puts ${plural(info.count, 'photo')} back exactly as before` : '';
}
$('undo').onclick = $('statusUndo').onclick = guard(async () => {
  $('statusUndo').hidden = true;
  writing = true; renderRest(); $('undo').disabled = true;
  try {
    const r = await api.undo();
    if (!r) return;
    r.photos.forEach((p) => update(p));
    for (const s of r.skipped) { const p = photos.get(s.path); if (p) update({ path: p.path, values: p.values }, s.error); }
    say(`Put ${plural(r.photos.length, 'photo')} back as before.${r.skipped.length ? ` ${plural(r.skipped.length, 'photo')} changed or moved since and stayed as is.` : ''}`, { bad: r.skipped.length > 0 });
  } finally { writing = false; progress(0, 0); await refreshUndo(); render(); }
});

/* ---------- Presets ---------- */
const isOn = (p) => Object.entries(p.fields).every(([k, v]) => Object.hasOwn(edits, k) && F.normalize(k, edits[k]).value === v);
function renderPresets() {
  const order = F.GROUPS.map((g) => g.id);
  const sorted = [...presets].sort((a, b) => order.indexOf(a.group) - order.indexOf(b.group) || a.name.localeCompare(b.name));
  $('managePresets').hidden = !presets.length;
  const focused = document.activeElement?.dataset?.preset;
  $('presetList').replaceChildren(...(sorted.length ? sorted.map((p) => {
    const on = isOn(p);
    const b = el('button', { type: 'button', className: 'chip', title: describe(p) }, icon(on ? 'check' : GROUP_ICON[p.group]), el('span', { textContent: p.name }));
    b.dataset.preset = p.id; b.setAttribute('aria-pressed', on);
    b.onclick = () => togglePreset(p);
    return b;
  }) : [el('p', { className: 'help', textContent: 'Open a section below, fill it in and choose “Save as preset”.' })]));
  if (focused) $('presetList').querySelector(`[data-preset="${CSS.escape(focused)}"]`)?.focus();
}
const describe = (p) => Object.entries(p.fields).map(([k, v]) => `${F.BY_KEY[k].label}: ${v || 'remove'}`).join('\n');
function togglePreset(p) {
  const on = isOn(p);
  // Switching from one lens to another must not leave the first one's focal length behind
  for (const other of presets) if (other.group === p.group && isOn(other)) for (const k of Object.keys(other.fields)) delete edits[k];
  if (!on) Object.assign(edits, p.fields);
  render();
}

// One checklist dialog for both "save a preset" and "copy from a photo"
function choose({ title, hint, values, checked, action, preset }) {
  const keys = F.FIELDS.map((f) => f.key).filter((k) => values[k]);
  $('presetTitle').textContent = title; $('pickHint').textContent = hint; setText($('presetSave'), action);
  $('presetMeta').hidden = !preset; $('presetName').required = Boolean(preset);
  if (preset) { $('presetName').value = preset.name; $('presetGroup').value = preset.group; }
  $('pickList').replaceChildren(...keys.map((k) => el('label', {}, el('input', { type: 'checkbox', value: k, checked: checked(k) }), el('b', { textContent: F.BY_KEY[k].label }), el('span', { textContent: k === 'date' ? values[k].replace('T', ' ') : values[k], title: values[k] }))));
  const picked = () => [...$('pickList').querySelectorAll('input:checked')].map((i) => i.value);
  const refresh = () => { $('presetSave').disabled = !picked().length; };
  $('pickList').onchange = refresh; refresh();
  const d = $('presetDialog');
  d.returnValue = 'cancel'; d.showModal();
  if (preset) $('presetName').select();
  return new Promise((done) => {
    d.addEventListener('close', () => done(d.returnValue !== 'ok' ? null : {
      name: $('presetName').value.trim(), group: $('presetGroup').value, fields: Object.fromEntries(picked().map((k) => [k, values[k]])),
    }), { once: true });
  });
}
function currentValues() {
  const out = {};
  for (const f of F.FIELDS) {
    if (f.key === 'shift') continue;
    const n = Object.hasOwn(edits, f.key) ? F.normalize(f.key, edits[f.key]) : { value: f.action ? '' : shared(f.key).value };
    if (n.value && !n.error) out[f.key] = n.value;
  }
  return out;
}
const savePreset = guard(async (group) => {
  const values = currentValues();
  if (!F.FIELDS.some((f) => f.group === group && values[f.key])) return say(`Fill in something under ${label(group)} first, or select a photo that has it`, { bad: true });
  const guess = { camera: values.model, lens: values.lensModel, place: values.sublocation || values.city, credit: values.artist }[group] || '';
  const r = await choose({
    title: 'Save as preset', hint: 'Tick what this preset should fill in.', action: 'Save preset', values,
    checked: (k) => F.BY_KEY[k].group === group, preset: { name: guess, group },
  });
  if (!r || !r.name) return;
  const same = presets.find((p) => p.name.toLowerCase() === r.name.toLowerCase() && p.group === r.group);
  if (same) Object.assign(same, r); else presets.push({ id: crypto.randomUUID(), ...r });
  await api.savePresets(presets);
  say(same ? `Updated the preset “${r.name}”` : `Saved the preset “${r.name}”`); render();
});
$('managePresets').onclick = () => { renderManage(); $('manageDialog').showModal(); };
function renderManage() {
  $('manageList').replaceChildren(...(presets.length ? presets.map((p) => {
    const name = el('input', { type: 'text', value: p.name }); name.setAttribute('aria-label', 'Preset name');
    name.onchange = guard(async () => { if (name.value.trim()) { p.name = name.value.trim(); await api.savePresets(presets); renderPresets(); } else name.value = p.name; });
    const del = el('button', { type: 'button', className: 'btn text', textContent: 'Delete' }); del.setAttribute('aria-label', `Delete ${p.name}`);
    del.onclick = guard(async () => {
      if (del.textContent === 'Delete') { del.textContent = 'Really delete?'; return; }
      presets = presets.filter((x) => x !== p); await api.savePresets(presets); renderManage(); renderPresets();
    });
    del.onblur = () => { del.textContent = 'Delete'; };
    return el('div', { className: 'manage' }, icon(GROUP_ICON[p.group]), el('div', { className: 'field float' }, el('div', { className: 'box' }, name)), el('small', { textContent: Object.values(p.fields).join(', '), title: describe(p) }), del);
  }) : [el('p', { className: 'blank', textContent: 'No presets yet.' })]));
}

$('fillFrom').onclick = guard(async () => {
  const p = await api.pickOne('Copy values from which photo?', false, settings.fillFolder);
  if (!p) return;
  const info = await api.read(p);
  if (info.error) return say(info.error, { bad: true });
  if (!Object.keys(info.values).length) return say(`${info.name} has no metadata to copy`, { bad: true });
  remember({ fillFolder: info.dir });
  // A phone picture is usually wanted for its place, a RAW for everything
  const r = await choose({ title: `Copy from ${info.name}`, hint: 'Tick what to take over. Nothing is written until you choose Write.', action: 'Fill in', values: info.values, checked: (k) => info.raw || F.BY_KEY[k].group === 'place' });
  if (r) { Object.assign(edits, r.fields); render(); }
});
function remember(patch) { Object.assign(settings, patch); api.saveSettings(patch); }

/* ---------- Map ---------- */
let map, pin, spot = null;
function openMap() {
  $('mapDialog').showModal(); $('results').hidden = true; $('search').value = '';
  if (!map) {
    map = L.map('map', { worldCopyJump: true });
    L.tileLayer('https://tile.openstreetmap.org/{z}/{x}/{y}.png', { maxZoom: 19, attribution: '© OpenStreetMap contributors' }).addTo(map);
    map.attributionControl.setPrefix(false);
    map.on('click', (e) => { const p = e.latlng.wrap(); setSpot({ lat: p.lat, lng: p.lng }); });
  }
  map.invalidateSize();
  const g = F.parseGps(edits.gps ?? shared('gps').value);
  setSpot(g);
  const view = g ? [g.lat, g.lng, 14] : settings.mapView || [30, 10, 2];
  map.setView([view[0], view[1]], view[2], { animate: false });
  $('search').focus();
}
function setSpot(s) {
  spot = s; pin?.remove(); pin = null;
  if (s) pin = L.marker([s.lat, s.lng], { icon: L.divIcon({ className: 'pin', iconSize: [20, 20] }), keyboard: false }).addTo(map);
  $('mapUse').disabled = !s;
  $('mapStatus').textContent = s ? F.formatGps(s.lat, s.lng) : 'Click the map to set the spot.';
}
$('searchForm').onsubmit = async (e) => {
  e.preventDefault();
  const q = $('search').value.trim();
  if (!q) return;
  $('mapStatus').textContent = 'Searching';
  try {
    const found = await api.findPlace(q);
    $('mapStatus').textContent = found.length ? 'Choose a result, then click the map to fine-tune.' : `Nothing found for “${q}”.`;
    $('results').hidden = !found.length;
    $('results').replaceChildren(...found.map((r) => {
      const b = el('button', { type: 'button', textContent: r.name });
      b.onclick = () => {
        $('results').hidden = true;
        if (r.box) map.fitBounds([[r.box[0], r.box[2]], [r.box[1], r.box[3]]], { maxZoom: 16, animate: false }); else map.setView([r.lat, r.lng], 14);
        setSpot({ lat: r.lat, lng: r.lng });
      };
      return el('li', {}, b);
    }));
  } catch { $('mapStatus').textContent = 'The search did not answer. Check the internet connection, or click the map instead.'; }
};
$('mapCancel').onclick = () => $('mapDialog').close();
$('mapUse').onclick = async () => {
  const s = spot; const c = map.getCenter().wrap();
  remember({ mapView: [c.lat, c.lng, map.getZoom()] });
  if ($('mapNames').checked) {
    $('mapUse').disabled = true; $('mapStatus').textContent = 'Looking up the place name';
    try {
      const a = await api.placeAt(s.lat, s.lng);
      for (const k of ['city', 'state', 'country']) { if (a[k]) edits[k] = a[k]; else delete edits[k]; }
    } catch { say('Set the coordinates, but could not look up the place name', { bad: true }); }
  }
  edits.gps = F.formatGps(s.lat, s.lng);
  $('mapDialog').close(); render();
};

/* ---------- Restore from RAW ---------- */
let matches = [];
$('restore').onclick = guard(async () => {
  matches = []; $('matches').replaceChildren(); $('rawPath').textContent = ''; $('restoreGo').disabled = true; $('restoreGo').textContent = 'Restore';
  $('restoreDialog').showModal();
  if (settings.rawFolder) await findRaws(settings.rawFolder);
});
$('restoreCancel').onclick = () => $('restoreDialog').close();
$('rawFolder').onclick = guard(async () => { const f = await api.pickFolder('Where are the RAW files?', settings.rawFolder); if (f) { remember({ rawFolder: f }); await findRaws(f); } });
let search = 0;
async function findRaws(folder) {
  const mine = ++search;
  $('rawPath').textContent = `Looking through ${folder}`; $('restoreGo').disabled = true;
  const found = await api.matchRaws(targets().map((p) => p.path), folder);
  if (mine !== search) return; // another folder was chosen meanwhile
  matches = found; $('rawPath').textContent = folder; $('rawPath').title = folder; renderMatches();
}
// RAWs that share a name differ by folder, so only the part below the chosen folder is shown
const below = (p) => { const f = $('rawPath').title; const same = (s) => s.replaceAll('\\', '/'); return same(p).startsWith(same(f)) ? p.slice(f.length).replace(/^[\\/]+/, '') : p; };
function renderMatches() {
  $('matches').replaceChildren(...matches.map((m) => {
    let source;
    if (m.candidates.length > 1) {
      source = el('select', {}, el('button', {}, document.createElement('selectedcontent')), el('option', { value: '', textContent: `${m.candidates.length} RAWs share this name. Choose one` }), ...m.candidates.map((c) => el('option', { value: c, textContent: below(c), title: c, selected: c === m.choice })));
      source.setAttribute('aria-label', `RAW for ${photos.get(m.path).name}`);
      source.onchange = () => { m.choice = source.value || null; count(); };
    } else source = el('span', { textContent: m.choice ? m.choice.split(/[\\/]/).pop() : 'No RAW with a matching name', title: m.choice || '', className: m.choice ? '' : 'none' });
    const pick = el('button', { type: 'button', className: 'btn text', textContent: 'Choose file' }); pick.setAttribute('aria-label', `Choose the RAW for ${photos.get(m.path).name}`);
    pick.onclick = guard(async () => { const f = await api.pickOne(`RAW for ${photos.get(m.path).name}`, true, settings.rawFolder); if (f) { m.choice = f; m.candidates = [f]; renderMatches(); } });
    return el('div', { className: 'match' }, el('span', { textContent: photos.get(m.path).name, title: m.path }), source, pick);
  }));
  count();
}
function count() {
  const n = matches.filter((m) => m.choice).length;
  $('restoreGo').disabled = !n; $('restoreGo').textContent = n ? `Restore ${plural(n, 'photo')}` : 'Restore';
}
$('restoreGo').onclick = guard(async () => {
  const pairs = matches.filter((m) => m.choice).map((m) => ({ path: m.path, from: m.choice }));
  const mode = document.querySelector('[name=mode]:checked').value;
  $('restoreDialog').close();
  await write(() => api.restore(pairs, mode), 'Restored');
});

/* ---------- Light or dark ---------- */
const THEMES = { system: ['routine', 'Light or dark: same as the system'], light: ['light_mode', 'Light'], dark: ['dark_mode', 'Dark'] };
function showTheme() {
  const [i, text] = THEMES[settings.theme || 'system'];
  $('theme').replaceChildren(icon(i)); $('theme').title = text; $('theme').setAttribute('aria-label', text);
}
$('theme').onclick = () => {
  const order = Object.keys(THEMES);
  remember({ theme: order[(order.indexOf(settings.theme || 'system') + 1) % order.length] });
  api.theme(settings.theme); showTheme();
};

/* ---------- Start ---------- */
const addMenu = $('addMenu');
addMenu.addEventListener('toggle', (e) => { $('add').setAttribute('aria-expanded', e.newState === 'open'); if (e.newState === 'open') addMenu.querySelector('button').focus(); });
addMenu.addEventListener('click', () => addMenu.hidePopover());
addMenu.addEventListener('keydown', (e) => {
  if (!['ArrowDown', 'ArrowUp'].includes(e.key)) return;
  e.preventDefault();
  const items = [...addMenu.querySelectorAll('button')];
  items[(items.indexOf(document.activeElement) + (e.key === 'ArrowDown' ? 1 : items.length - 1)) % items.length].focus();
});
$('addPhotos').onclick = guard(async () => addPaths(await api.pickPhotos()));
$('addFolder').onclick = guard(async () => { const f = await api.pickFolder('Add a folder of photos', settings.photoFolder); if (f) { remember({ photoFolder: f }); await addPaths([f]); } });
$('selectAll').onclick = selectAll;
$('selectNone').onclick = () => { selected.clear(); render(); };
$('remove').onclick = removeSelected;
$('form').onsubmit = (e) => e.preventDefault();

let depth = 0;
const sheet = document.querySelector('.sheet');
addEventListener('dragenter', (e) => { e.preventDefault(); if (e.dataTransfer.types.includes('Files') && !depth++) sheet.classList.add('dropping'); });
addEventListener('dragleave', () => { if (depth && !--depth) sheet.classList.remove('dropping'); });
addEventListener('dragover', (e) => e.preventDefault());
addEventListener('drop', (e) => { e.preventDefault(); depth = 0; sheet.classList.remove('dropping'); addPaths([...e.dataTransfer.files].map(api.pathOf).filter(Boolean)); });

(async () => {
  buildForm();
  $('presetGroup').append(...F.GROUPS.map((g) => el('option', { value: g.id, textContent: g.label })));
  [presets, settings] = await Promise.all([api.presets(), api.settings()]);
  for (const id of settings.open || []) if (sections[id]) openGroup(id, true);
  if (Object.hasOwn(SORT, settings.sort)) view.sort = settings.sort;
  $('sort').value = view.sort;
  resize(Math.min(380, Math.max(140, Number(settings.size) || view.size)));
  showTheme();
  await refreshUndo(); render();
  document.body.dataset.ready = 'yes';
})();
