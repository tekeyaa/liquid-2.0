const compare = require('./browser-core').core?.newer;
function parts(version) {
  const m = /^(\d{1,9})\.(\d{1,9})\.(\d{1,9})(-beta(?:\.(\d{1,9}))?)?(?:\+[^\r\n]+)?$/.exec(version);
  if (!m) return null;
  return [+m[1], +m[2], +m[3], !m[4] ? 2 : m[5] ? 1 : 0, Number(m[5] || 0)];
}
module.exports = function rustNewer(a, b) {
  const x = parts(a), y = parts(b);
  if (!x || !y) return undefined;
  return compare ? Boolean(compare(...x, ...y)) : undefined;
};
