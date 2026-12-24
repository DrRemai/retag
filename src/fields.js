// Field definitions shared by the engine (Node) and the interface (browser).
// Every value is held as the plain text a person would type: "2.8", "1/250", "47.49790, 19.04020".
(function (root, make) {
  if (typeof module === 'object' && module.exports) module.exports = make();
  else root.Fields = make();
})(typeof self !== 'undefined' ? self : this, function () {
  const GROUPS = [
    { id: 'camera', label: 'Camera' },
    { id: 'lens', label: 'Lens' },
    { id: 'exposure', label: 'Exposure' },
    { id: 'date', label: 'Date and time' },
    { id: 'place', label: 'Place' },
    { id: 'about', label: 'Description' },
    { id: 'credit', label: 'Credit' },
  ];

  // hints say "e.g." so an empty field never looks as if the photo already had that value
  const FIELDS = [
    { key: 'make', group: 'camera', label: 'Make' },
    { key: 'model', group: 'camera', label: 'Model' },
    { key: 'lensModel', group: 'lens', label: 'Lens', wide: true },
    { key: 'lensMake', group: 'lens', label: 'Lens make', wide: true },
    { key: 'focalLength', group: 'lens', label: 'Focal length (mm)', hint: 'e.g. 35' },
    { key: 'focal35', group: 'lens', label: '35mm equivalent', hint: 'e.g. 35' },
    { key: 'fNumber', group: 'exposure', label: 'Aperture', hint: 'e.g. f/2.8' },
    { key: 'exposureTime', group: 'exposure', label: 'Shutter (s)', hint: 'e.g. 1/250' },
    { key: 'iso', group: 'exposure', label: 'ISO', hint: 'e.g. 100' },
    { key: 'date', group: 'date', label: 'Taken on', type: 'datetime-local', wide: true },
    { key: 'tz', group: 'date', label: 'UTC offset', hint: 'e.g. +01:00' },
    { key: 'shift', group: 'date', label: 'Move time by', hint: 'e.g. +1:00 or -2d', action: true },
    { key: 'gps', group: 'place', label: 'Coordinates', hint: 'e.g. 47.4979, 19.0402', wide: true },
    { key: 'altitude', group: 'place', label: 'Altitude (m)', hint: 'e.g. 120' },
    { key: 'sublocation', group: 'place', label: 'Spot' },
    { key: 'city', group: 'place', label: 'City' },
    { key: 'state', group: 'place', label: 'Region' },
    { key: 'country', group: 'place', label: 'Country' },
    { key: 'title', group: 'about', label: 'Title', wide: true },
    { key: 'caption', group: 'about', label: 'Caption', type: 'textarea', wide: true },
    { key: 'keywords', group: 'about', label: 'Keywords', hint: 'Separate with commas', wide: true },
    { key: 'addKeywords', group: 'about', label: 'Add keywords, keeping existing ones', hint: 'Separate with commas', wide: true, action: true },
    { key: 'artist', group: 'credit', label: 'Photographer', wide: true },
    { key: 'copyright', group: 'credit', label: 'Copyright', wide: true },
  ];
  const BY_KEY = Object.fromEntries(FIELDS.map((f) => [f.key, f]));

  const num = (s) => {
    const t = String(s).trim().replace(',', '.');
    return /^[+-]?(\d+\.?\d*|\.\d+)$/.test(t) ? Number(t) : NaN;
  };
  const trim = (n, places) => String(Number(Number(n).toFixed(places)));
  const pad = (n, w = 2) => String(n).padStart(w, '0');

  function parseExposure(s) {
    const t = String(s).trim().replace(/\s*(s|sec|")$/i, '');
    const m = /^(\d+(?:[.,]\d+)?)\s*\/\s*(\d+(?:[.,]\d+)?)$/.exec(t);
    return m ? num(m[1]) / num(m[2]) : num(t);
  }
  function formatExposure(sec) {
    if (sec < 1) {
      const n = 1 / sec;
      if (Math.abs(n - Math.round(n)) < 0.02 * n) return '1/' + Math.round(n);
    }
    return trim(sec, 4);
  }

  // Accepts "47.4979, 19.0402", "47,4979 19,0402", "47.4979 N 19.0402 E" and degrees/minutes/seconds.
  function parseGps(s) {
    const text = String(s).trim();
    let lat, lng;
    if (/[°'"′″NSEWnsew]/.test(text)) {
      const amount = `(\\d+(?:[.,]\\d+)?)\\s*°?\\s*(?:(\\d+(?:[.,]\\d+)?)\\s*['′]\\s*)?(?:(\\d+(?:[.,]\\d+)?)\\s*(?:"|″|''|′′)\\s*)?`;
      const leading = /^[NSEW]/i.test(text); // "N 47.5 E 19.0" rather than "47.5 N 19.0 E"
      const re = new RegExp(leading ? `([NSEW])\\s*${amount}` : `${amount}([NSEW])`, 'gi');
      const parts = [...text.matchAll(re)].map((m) => {
        const [deg, min, sec] = leading ? m.slice(2, 5) : m.slice(1, 4);
        const dir = (leading ? m[1] : m[4]).toUpperCase();
        const v = num(deg) + (min ? num(min) / 60 : 0) + (sec ? num(sec) / 3600 : 0);
        return { dir, v: dir === 'S' || dir === 'W' ? -v : v };
      });
      if (parts.length !== 2) return null;
      if (/[NS]/.test(parts[0].dir) === /[NS]/.test(parts[1].dir)) return null;
      if (/[EW]/.test(parts[0].dir)) parts.reverse();
      [lat, lng] = parts.map((p) => p.v);
    } else {
      const m = /^([+-]?\d+(?:\.\d+)?)\s*[,;\s]\s*([+-]?\d+(?:\.\d+)?)$/.exec(text)
        || /^([+-]?\d+(?:,\d+)?)\s*(?:[;\s]|,\s)\s*([+-]?\d+(?:,\d+)?)$/.exec(text);
      if (!m) return null;
      [lat, lng] = [num(m[1]), num(m[2])];
    }
    if (!(Math.abs(lat) <= 90 && Math.abs(lng) <= 180)) return null;
    return { lat, lng };
  }
  const formatGps = (lat, lng) => `${Number(lat).toFixed(5)}, ${Number(lng).toFixed(5)}`;

  function parseDate(s) {
    const m = /^(\d{4})[-:](\d\d)[-:](\d\d)[T ](\d\d):(\d\d)(?::(\d\d))?/.exec(String(s).trim());
    if (!m) return null;
    const p = m.slice(1).map((x) => Number(x || 0));
    const d = new Date(Date.UTC(p[0], p[1] - 1, p[2], p[3], p[4], p[5]));
    if (d.getUTCMonth() !== p[1] - 1 || d.getUTCDate() !== p[2] || p[3] > 23 || p[4] > 59 || p[5] > 59) return null;
    return d; // wall-clock time carried in UTC so the computer's own zone never interferes
  }
  const formatDate = (d) => `${pad(d.getUTCFullYear(), 4)}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}T${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}:${pad(d.getUTCSeconds())}`;

  function parseTz(s) {
    const t = String(s).trim();
    if (/^(z|utc|\+?0)$/i.test(t)) return '+00:00';
    const m = /^(?:utc)?\s*([+-])(\d{1,2})(?::?(\d\d))?$/i.exec(t);
    if (!m || Number(m[2]) > 14 || Number(m[3] || 0) > 59) return null;
    return `${m[1]}${pad(m[2])}:${m[3] || '00'}`;
  }

  // "+1:00", "-0:30:15", "+2d", "-1d 3:00" -> milliseconds
  function parseShift(s) {
    const m = /^([+-])\s*(?:(\d+)\s*d)?\s*(?:(\d+)(?::(\d\d))?(?::(\d\d))?\s*h?)?$/i.exec(String(s).trim());
    if (!m || (m[2] == null && m[3] == null)) return null;
    const [d, h, mi, se] = m.slice(2).map((x) => Number(x || 0));
    return (m[1] === '-' ? -1 : 1) * (((d * 24 + h) * 60 + mi) * 60 + se) * 1000;
  }
  const splitKeywords = (s) => [...new Set(String(s).split(/[,;\n]/).map((k) => k.trim()).filter(Boolean))];

  // Tidies what was typed. Returns { value } or { error }. An empty value means "remove this field".
  function normalize(key, raw) {
    const s = String(raw ?? '').trim();
    if (s === '') return { value: '' };
    const positive = (v, places, msg) => (v > 0 && Number.isFinite(v) ? { value: trim(v, places) } : { error: msg });
    switch (key) {
      case 'fNumber': return positive(num(s.replace(/^f\s*\/?\s*/i, '')), 2, 'Use a number like 2.8');
      case 'focalLength': return positive(num(s.replace(/\s*mm$/i, '')), 2, 'Use a number like 35');
      case 'focal35': return positive(Math.round(num(s.replace(/\s*mm$/i, ''))), 0, 'Use a number like 35');
      case 'iso': return positive(Math.round(num(s.replace(/^iso\s*/i, ''))), 0, 'Use a number like 400');
      case 'exposureTime': {
        const v = parseExposure(s);
        return v > 0 && Number.isFinite(v) ? { value: formatExposure(v) } : { error: 'Use 1/250 or 0.5' };
      }
      case 'altitude': { const v = num(s.replace(/\s*m$/i, '')); return Number.isFinite(v) ? { value: trim(v, 1) } : { error: 'Use metres, like 120' }; }
      case 'gps': { const g = parseGps(s); return g ? { value: formatGps(g.lat, g.lng) } : { error: 'Use latitude, longitude, like 47.4979, 19.0402' }; }
      case 'date': { const d = parseDate(s); return d ? { value: formatDate(d) } : { error: 'Enter the full date and time' }; }
      case 'tz': { const z = parseTz(s); return z ? { value: z } : { error: 'Use +01:00' }; }
      case 'shift': return parseShift(s) == null ? { error: 'Start with + or -, like +1:00 or -2d' } : { value: s };
      case 'keywords': case 'addKeywords': return { value: splitKeywords(s).join(', ') };
      default: return { value: s };
    }
  }

  return { GROUPS, FIELDS, BY_KEY, normalize, parseGps, formatGps, parseExposure, formatExposure, parseDate, formatDate, parseTz, parseShift, splitKeywords, trim };
});
