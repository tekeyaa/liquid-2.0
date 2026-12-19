const fs = require('node:fs');
const path = require('node:path');
let desktop;
if (process.env.LIQUID_FORCE_WASM !== '1') {
  try {
    const binding = require('./liquid-desktop.node');
    if (binding.revision() !== 1) throw Error('Unsupported Rust ABI');
    desktop = binding;
  } catch (error) {
    if (process.env.LIQUID_REQUIRE_NATIVE === '1') throw error;
    console.warn('Liquid desktop core unavailable:', error.message);
  }
}
let compiled;
function instantiate() {
  try {
    if (!compiled) {
      const data = fs.readFileSync(path.join(__dirname, 'browser.wasm.b64'), 'ascii');
      compiled = new WebAssembly.Module(Buffer.from(data, 'base64'));
    }
    return new WebAssembly.Instance(compiled).exports;
  } catch (error) {
    console.warn('Liquid Rust fallback:', error.message);
    return null;
  }
}
const core = desktop || instantiate();
function sleepSetting(memory, input) {
  const value = Number(input);
  if (core) return core.sleep_setting(+memory, value);
  return (memory ? [1024, 1536, 2048, 3072] : [5, 10, 20, 60]).includes(value) ? value : 0;
}
function suggestions(engine = desktop ? new desktop.SuggestionOrder() : instantiate()) {
  const entries = new Map(), keys = [];
  let epoch = 0;
  engine?.reset_cache();
  function touch(key, entry) {
    if (engine) engine.touch(entry.slot);
    else { entries.delete(key); entries.set(key, entry); }
  }
  return {
    get epoch() { return epoch; },
    get size() { return entries.size; },
    get(key) {
      const entry = entries.get(key);
      if (!entry) return undefined;
      touch(key, entry);
      return entry.value;
    },
    set(key, value, started) {
      if (started !== epoch) return;
      const entry = entries.get(key);
      if (entry) { entry.value = value; touch(key, entry); return; }
      const slot = engine?.touch(-1);
      if (engine) {
        if (keys[slot] !== undefined) entries.delete(keys[slot]);
        keys[slot] = key;
      } else if (entries.size >= 300) entries.delete(entries.keys().next().value);
      entries.set(key, { slot, value });
    },
    clear() {
      epoch++;
      entries.clear();
      keys.length = 0;
      engine?.reset_cache();
    },
  };
}
module.exports = { core, sleepSetting, suggestions };

// Consume one snapshot synchronously. An absent timestamp marks a protected tab.
function memoryPlan(tabs, request, engine = core) {
  if (!Array.isArray(request?.candidates) || !Number.isFinite(request.limit)) return null;
  const times = new Map(request.candidates.map(c => [c.id, c.time]));
  if (!engine) {
    const groups = new Map(), ids = [];
    for (const { wcId, pid, mb } of tabs) {
      if (!pid) continue;
      const group = groups.get(pid) || { ids: [], newest: 0, mb: 0 };
      group.ids.push(wcId);
      const time = times.get(wcId);
      group.newest = Number.isFinite(time) && time >= 0 ? Math.max(group.newest, time) : Infinity;
      group.mb = Math.max(group.mb, mb);
      groups.set(pid, group);
    }
    const all = [...groups.values()];
    const before = all.reduce((n, g) => n + g.mb, 0);
    let remaining = before;
    if (request.limit > 0 && before > request.limit) {
      for (const g of all.sort((a,b) => a.newest - b.newest || a.ids[0] - b.ids[0])) {
        if (remaining <= request.limit * 0.85 || g.newest === Infinity) break;
        if (!g.mb) continue;
        ids.push(...g.ids);
        remaining -= g.mb;
      }
    }
    return { before, ids };
  }
  engine.begin_plan();
  for (const { wcId, pid, mb } of tabs) {
    const time = times.get(wcId);
    engine.add_tab(wcId, pid, mb, Number.isFinite(time) ? time : -1);
  }
  const before = engine.finish_plan(request.limit);
  const ids = [];
  for (let id = engine.next_tab(); id; id = engine.next_tab()) ids.push(id);
  return { before, ids: ids.reverse() };
}
module.exports.memoryPlan = memoryPlan;
