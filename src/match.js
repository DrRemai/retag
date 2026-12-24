// Finds the RAW an export came from by name: "DSC01234_16x9 (2).jpg" belongs to "DSC01234.ARW".
const path = require('node:path');

const stem = (p) => path.parse(p).name.toLowerCase();

function buildIndex(rawPaths) {
  const index = new Map();
  for (const p of rawPaths) {
    const s = stem(p);
    if (!index.has(s)) index.set(s, []);
    index.get(s).push(p);
  }
  return index;
}

function containsName(name, rawStem) {
  for (let i = name.indexOf(rawStem); i !== -1; i = name.indexOf(rawStem, i + 1)) {
    const before = name[i - 1] ?? '';
    const after = name[i + rawStem.length] ?? '';
    // DSC01234 must not match inside DSC012345 or XDSC01234
    if (!/[\p{L}\d]/u.test(before) && !/[\p{L}\d]/u.test(after)) return true;
  }
  return false;
}

function candidatesFor(exportPath, index) {
  const name = stem(exportPath);
  if (index.has(name)) return index.get(name);
  let best = '';
  for (const s of index.keys()) {
    if (s.length >= 4 && s.length > best.length && containsName(name, s)) best = s;
  }
  return best ? index.get(best) : [];
}

module.exports = { buildIndex, candidatesFor };
