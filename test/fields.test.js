const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const F = require('../src/fields');
const { buildIndex, candidatesFor } = require('../src/match');

const ok = (k, input, out) => assert.equal(F.normalize(k, input).value, out, `${k}: ${input}`);
const bad = (k, input) => assert.ok(F.normalize(k, input).error, `${k}: ${input} should be refused`);

test('typed values are tidied', () => {
  ok('fNumber', 'f/2.8', '2.8'); ok('fNumber', '2,8', '2.8'); ok('fNumber', 'F1.4', '1.4'); bad('fNumber', 'wide'); bad('fNumber', '0');
  ok('focalLength', '35 mm', '35'); ok('iso', 'ISO 400', '400'); bad('iso', '-5');
  ok('exposureTime', '1/250', '1/250'); ok('exposureTime', '0.5', '1/2'); ok('exposureTime', '30s', '30'); ok('exposureTime', '0,4', '0.4'); bad('exposureTime', '1/0');
  ok('tz', '+1', '+01:00'); ok('tz', 'UTC+5:30', '+05:30'); ok('tz', 'z', '+00:00'); bad('tz', 'CET');
  ok('date', '2024-05-01T10:20', '2024-05-01T10:20:00'); bad('date', '2024-02-31T10:00:00');
  ok('keywords', 'a, b;a,, c', 'a, b, c'); ok('title', '  ', '');
});

test('coordinates in the usual notations', () => {
  const want = '47.49790, 19.04020';
  for (const s of ['47.4979, 19.0402', '47.4979 19.0402', '47,4979 19,0402', '47,4979; 19,0402', '47.4979 N 19.0402 E', 'N 47.4979 E 19.0402', '19.0402 E, 47.4979 N']) ok('gps', s, want);
  ok('gps', `47°29'52.4"N 19°02'24.7"E`, '47.49789, 19.04019');
  ok('gps', '-33.8568, -70.5', '-33.85680, -70.50000');
  ok('gps', '33.5 S, 70.5 W', '-33.50000, -70.50000');
  for (const s of ['Budapest', '95, 10', '10, 200', '47.4979', '10 N 20 N', '']) if (s) bad('gps', s);
});

test('time shifts', () => {
  assert.equal(F.parseShift('+1:00'), 3600e3); assert.equal(F.parseShift('-2d'), -172800e3);
  assert.equal(F.parseShift('-1d 3:30'), -(27.5 * 3600e3)); assert.equal(F.parseShift('+2'), 7200e3);
  for (const s of ['1:00', '+', 'abc', '']) assert.equal(F.parseShift(s), null);
});

test('exports are matched to their RAW by name', () => {
  const at = (...p) => path.join(...p); // so the test also holds on Mac and Linux
  const i = buildIndex([at('r', 'DSC01234.ARW'), at('r', 'DSC0123.ARW'), at('a', 'DSC09999.ARW'), at('b', 'DSC09999.ARW'), at('r', '001.ARW')]);
  const m = (n) => candidatesFor(at('out', n), i);
  assert.deepEqual(m('DSC01234.jpg'), [at('r', 'DSC01234.ARW')]);
  for (const n of ['dsc01234_16x9.png', 'DSC01234 (2).jpg', 'DSC01234-Edit-2.jpg', 'phone wallpaper DSC01234.jpg']) assert.equal(m(n)[0], at('r', 'DSC01234.ARW'), n);
  assert.deepEqual(m('DSC012345.jpg'), []); assert.deepEqual(m('mountain 001.jpg'), []);
  assert.equal(m('DSC09999-4k.jpg').length, 2);
});
