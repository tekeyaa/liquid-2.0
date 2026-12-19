const { core } = require('./browser-core');

function createTools(engine = core) {
  function iconSize(raw, fallback) {
    const text = String(raw || '');
    if (text.length > 4096) return fallback;
    if (engine?.iconDimensions) return engine.iconDimensions(text, fallback);
    if (engine) {
      const bytes = Buffer.from(text);
      if (bytes.length > 4096) return fallback;
      const ptr = engine.sizes_buffer();
      new Uint8Array(engine.memory.buffer, ptr, bytes.length).set(bytes);
      return engine.icon_size(bytes.length, fallback);
    }
    let largest = 0;
    for (const token of text.split(/[\t\n\f\r ]+/)) {
      const m = /^(\+?\d+)[xX](\+?\d+)$/.exec(token);
      if (!m || +m[1] > 0xffffffff || +m[2] > 0xffffffff) continue;
      const side = Math.min(+m[1], +m[2]);
      if (side <= 65535) largest = Math.max(largest, side);
    }
    return largest || fallback;
  }
  function icons(list) {
    const rank = engine?.icon_rank || (size => Math.abs(Math.min(size, 512) - 192));
    const unique = new Map();
    for (const item of list) {
      if (!/^https?:/.test(item.url)) continue;
      const previous = unique.get(item.url);
      if (!previous || rank(item.size) < rank(previous.size)) unique.set(item.url, item);
    }
    return [...unique.values()].sort((a,b) => rank(a.size) - rank(b.size));
  }
  function iconFresh(at, found, now = Date.now()) {
    const age = now - at;
    return engine ? Boolean(engine.icon_fresh(age, +!!found)) : age >= 0 && age < (found ? 14 : 1) * 864e5;
  }
  function capture(size) {
    const extent = engine?.capture_extent || ((v, vertical) => Number.isFinite(v) && v > 0 ? Math.min(Math.ceil(v), vertical ? 30000 : 4000) : 0);
    const width = extent(size.width, 0), height = extent(size.height, 1);
    if (!width || !height) throw new RangeError('Invalid page size');
    const clips = [];
    for (let y = 0; y < height;) {
      const h = engine ? engine.tile_height(height, y) : Math.min(height - y, 4000);
      clips.push({ x: 0, y, width, height: h, scale: 1 });
      y += h;
    }
    return { width, height, clips, cut: size.height > height };
  }
  return {
    iconSize, icons, iconFresh, capture,
    speed: engine?.download_speed || ((bytes, ms) => Number.isFinite(bytes) && bytes > 0 && ms > 0 && Number.isFinite(ms) ? bytes * 1000 / ms : 0),
    percent: engine?.download_percent || ((got, total) => total > 0 && Number.isFinite(total) && Number.isFinite(got) ? Math.min(100, Math.max(0, Math.round(got / total * 100))) : -1),
    opacity: engine?.mini_opacity || (value => Number.isFinite(value) ? Math.min(1, Math.max(0.3, value)) : 1),
  };
}
module.exports = { ...createTools(), createTools };
