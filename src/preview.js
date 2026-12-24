// Cameras store the previews inside RAW files the way the sensor saw them. Which way is up is noted
// elsewhere in the RAW, so without help a portrait shot would lie on its side.

// The orientation a JPEG states about itself (1 to 8), or 0 when it says nothing
function turnOf(jpeg) {
  for (let i = 2; i + 4 < jpeg.length && jpeg[i] === 0xff && jpeg[i + 1] !== 0xda;) {
    const size = jpeg.readUInt16BE(i + 2);
    if (jpeg[i + 1] === 0xe1 && jpeg.toString('latin1', i + 4, i + 10) === 'Exif\0\0') {
      const t = jpeg.subarray(i + 10, i + 2 + size);
      const little = t[0] === 0x49;
      const u16 = (at) => (little ? t.readUInt16LE(at) : t.readUInt16BE(at));
      try {
        const dir = little ? t.readUInt32LE(4) : t.readUInt32BE(4);
        for (let n = 0; n < u16(dir); n++) if (u16(dir + 2 + n * 12) === 0x0112) return u16(dir + 10 + n * 12);
      } catch { /* a cut-off block says nothing */ }
    }
    i += 2 + size;
  }
  return 0;
}

// The same JPEG with a note on which way is up, which the interface follows when it draws the picture
function withTurn(jpeg, turn) {
  if (!Number.isInteger(turn) || turn < 2 || turn > 8) return jpeg;
  const note = Buffer.from(`ffe100224578696600004d4d002a0000000800010112000300000001000${turn}000000000000`, 'hex');
  return Buffer.concat([jpeg.subarray(0, 2), note, jpeg.subarray(2)]);
}

module.exports = { turnOf, withTurn };
