// node --test tests/reliability.test.cjs — без Electron, установщика и внешней сети.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs'), path = require('node:path'), crypto = require('node:crypto');
const source = fs.readFileSync(path.join(__dirname, '../main.js'), 'utf8').replaceAll('\r\n', '\n');
function load(names, mocks = {}, prefix = '') {
  const functions = names.map(name => {
    const match = source.match(new RegExp('^(?:async )?function ' + name + '\\([^\\n]*?\\{[\\s\\S]*?^}', 'm'));
    assert.ok(match, name);
    return match[0];
  });
  return Function('rustNewer', ...Object.keys(mocks), [prefix, ...functions, 'return {' + names.join(',') + '}'].join('\n'))(require('../main/version'), ...Object.values(mocks));
}
test('Порядок выпусков', () => {
  const { newer } = load(['newer']);
  const versions = ['1.38.0-beta.2', '1.38.0-beta.10', '1.38.0', '1.38.1-beta'];
  for (const [i, a] of versions.entries()) for (const [j, b] of versions.entries()) assert.equal(newer(a, b), i > j);
});
test('Одновременные проверки запускают одну установку', async () => {
  let starts = 0;
  const { checkUpdates } = load(['checkUpdates', 'runUpdateCheck', 'newer'], {
    app: { getVersion: () => '1.0.0', isPackaged: true }, process: { platform: 'win32' },
    loadSettings: () => ({}), saveSettings() {}, upd: {}, installerBusy: () => null,
    RELEASES: '', fetchJson: async () => ({ tag_name: 'v1.1.0', assets: [{ name: 'Liquid-Setup.exe' }] }),
    failedRecently: () => false, releaseNotes() {}, backgroundUpdate: async () => { starts++; },
  }, 'let checkingUpdate = null;');
  await Promise.all([checkUpdates(), checkUpdates(true)]);
  assert.equal(starts, 1);
  await checkUpdates();
  assert.equal(starts, 2);
});
test('Повреждённый кэш заменяется только после сверки SHA-256', async () => {
  let cached = Buffer.from('bad'), body = 'err', downloads = 0;
  const hash = crypto.createHash('sha256').update('abc').digest('hex');
  const { downloadVerified } = load(['downloadVerified'], {
    crypto, path, Buffer, app: { getPath: () => '.' }, upd: {}, sendUpd() {},
    fs: { mkdirSync() {}, readdirSync: () => [], promises: {
      readFile: async () => cached, writeFile: async (_, data) => { cached = data; },
    } },
    net: { fetch: async url => url === 'sum' ? new Response(hash) : (downloads++, new Response(body)) },
  });
  const download = () => downloadVerified('1', { size: 3, browser_download_url: 'exe' }, { browser_download_url: 'sum' });
  await assert.rejects(download, /сумма/);
  assert.equal(String(cached), 'bad');
  body = 'abc';
  await download();
  await download();
  assert.equal(String(cached), 'abc');
  assert.equal(downloads, 2);
});
test('Подписка сохраняет новые настройки и учитывает удаление', async () => {
  const vpn = require('../main/vpnlist');
  const url = 'https://example.org/sub', id = vpn.keyId(url);
  const state = { vpnServers: [], vpnSubs: [{ id }], theme: 'old' };
  const { vpnAdd } = load(['vpnAdd', 'fetchSub'], {
    ...vpn, enc: k => k, parseKey: async () => ({ name: 'test' }), endpoint: () => ({}),
    fetchText() {}, proxyRules: 'test', directFetch: async () => new Response('<html>offline</html>'),
    viaVpnFetch: async () => { state.theme = 'new'; return new Response('socks://example.org:8080\nsocks://example.org:8080'); },
    loadSettings: () => structuredClone(state), saveSettings: s => Object.assign(state, s),
    servers: s => s.vpnServers, diag: { log() {} },
  });
  await vpnAdd(url, id);
  assert.equal(state.theme, 'new');
  assert.equal(state.vpnSubs[0].n, 1);
  assert.equal(state.vpnServers.length, 1);
  state.vpnSubs = []; state.vpnServers = [];
  await vpnAdd(url, id);
  assert.equal(state.vpnSubs.length, 0);
  assert.equal(state.vpnServers.length, 0);
});

test('YouTube: смена маршрута повторяет только неудачные загрузки', async () => {
  const script = fs.readFileSync(path.join(__dirname, '../renderer/features3.js'), 'utf8');
  const handlers = {}, calls = [], timers = [];
  const wv = {
    isConnected: true, addEventListener(name, fn) { handlers[name] = fn; },
    loadURL(url) { calls.push(url); }, reload() { throw Error('Нельзя обновлять прежнюю страницу'); },
  };
  const tab = { wv, loading: true, url: 'file:///newtab.html' };
  const window = {};
  let recover, enabled = true;
  const context = {
    window, tabs: [tab], active: null, ERRPAGE: 'file:///error.html',
    L: { onYoutubeRoute(fn) { recover = fn; }, diag: { log() {} } },
    lsGet: () => enabled, quiet() {}, hostOf: url => new URL(url).hostname,
    setTimeout(fn) { timers.push(fn); return timers.length; }, clearTimeout() {},
  };
  const body = script.slice(script.indexOf('const STALL_MS'), script.indexOf('window.features3Init'));
  require('node:vm').runInNewContext(body, context);
  window.onWebviewCreated(tab, wv);
  const target = 'https://www.youtube.com/watch?v=test';
  const start = url => handlers['did-start-navigation']({ isMainFrame: true, url });
  const fail = () => handlers['did-fail-load']({ isMainFrame: true, validatedURL: target, errorCode: -2 });
  start(target);
  await timers.at(-1)();
  assert.deepEqual(calls, [target]);
  start(target); fail(); start(context.ERRPAGE + '#error');
  recover(); recover();
  assert.deepEqual(calls, [target, target]);
  start(target); fail(); start('https://example.org/'); recover();
  start(target); fail(); tab.playing = true; recover(); tab.playing = false;
  start(target); fail(); enabled = false; recover(); enabled = true;
  start(target); tab.url = target; handlers['did-finish-load'](); recover();
  assert.equal(calls.length, 2);
});

test('Liquid Player: лимит 60 относится к сумме исходных и промежуточных кадров', () => {
  const src = fs.readFileSync(path.join(__dirname, '../webview-preload.js'), 'utf8');
  const FrameGen = require('node:vm').runInNewContext(src.slice(src.indexOf('const FG_LIMIT ='), src.indexOf('// Следит, успевает ли видеокарта')) + '\nFrameGen');
  for (const hz of [48, 60, 75, 120, 144, 165, 240]) {
    let count = 0;
    const fg = Object.assign(Object.create(FrameGen.prototype), {
      n: 2, slots: [{}, {}], sB: 1, fields: [{}], p: {}, rate: 1, lagS: 0,
      history: [{index: 0, stamp: 0}, {index: 1, stamp: 0.04, field: {}}],
      ofs: 0, e: { run() { count++; } },
    });
    for (let i = 0; i < hz * 10; i++) {
      const t = i * 1000 / hz;
      fg.sa = Math.floor(t * 0.025) / 25; fg.sb = fg.sa + 0.04;
      fg.fresh = true;
      fg.present(t + 2, false, t);
      fg.present(t + 3, false, t);
    }
    assert.equal(count, Math.min(60, hz) * 10, hz + ' Гц');
    const before = count;
    fg.fresh = true;
    fg.present(30000, false);
    fg.fresh = true;
    fg.present(30001, false);
    assert.equal(count, before + 1, 'без серии кадров после долгой паузы');
  }
});

test('Anime4K: 2K, 4K, вертикальное видео и исходники выше лимита', () => {
  const script = fs.readFileSync(path.join(__dirname, '../webview-preload.js'), 'utf8');
  const target = Function(script.match(/function srTarget\([\s\S]*?\n\}/)[0] + '; return srTarget;')();
  assert.deepEqual(target(1920, 1080, 'off'), [1920, 1080]);
  assert.deepEqual(target(1920, 1080, 'mid'), [2560, 1440]);
  assert.deepEqual(target(1920, 1080, 'max'), [3840, 2160]);
  assert.deepEqual(target(1080, 1920, 'max'), [2160, 3840]);
  assert.deepEqual(target(1440, 1080, 'mid'), [1920, 1440]);
  assert.deepEqual(target(3840, 2160, 'mid'), [3840, 2160]);
});

test('Кольцо кадров: выбор по времени, проверка следующего движения, склейки и перемотка', () => {
  const src = fs.readFileSync(path.join(__dirname, '../webview-preload.js'), 'utf8');
  const FrameGen = require('node:vm').runInNewContext(src.slice(src.indexOf('const FG_LIMIT ='), src.indexOf('// Следит, успевает ли видеокарта')) + '\nFrameGen');
  const fg = Object.assign(Object.create(FrameGen.prototype), { depth: 4, sB: 0 });
  fg.restart();
  for (let i=0; i<10; i++) {
    fg.sb = i * 0.04; fg.pa = -1; fg.commit();
    fg.history.at(-1).field = { id: i };
  }
  assert.equal(fg.history.length, 4);
  const mid = fg.pairAt(0.30);
  assert.ok(Math.abs(mid.t - 0.5) < 1e-6);
  assert.equal(mid.next.id, 9);
  fg.history[2].field = null;
  assert.equal(fg.pairAt(0.29).t, 0);
  assert.equal(fg.pairAt(0.31).t, 1);
  assert.equal(fg.pairAt(0.26).next, null);
  fg.restart();
  assert.equal(fg.history.length, 0);
  assert.equal(fg.lastStamp, null);
});

test('Компенсация звука: частота, трансляции, DRM и чужие источники', () => {
  const src = fs.readFileSync(path.join(__dirname, '../webview-preload.js'), 'utf8');
  const delay = require('node:vm').runInNewContext(src.slice(src.indexOf('function fgDelay('), src.indexOf('function lpReleaseAudio(')) + '\nfgDelay',
    { URL, location: { origin: 'https://example.org' }, document: { querySelector: () => null } });
  const v = { currentSrc: 'blob:https://example.org/id', duration: 100 };
  for (const fps of [24, 25, 30]) assert.ok(Math.abs(delay(v, fps, 120) - (2/fps + 1/120)) < 1e-6);
  for (const patch of [{ duration: Infinity }, { mediaKeys: {} }, { srcObject: {} }, { currentSrc: 'https://other.example/video' }, { seekable: { length: 1, start: () => 400 } }])
    assert.equal(delay({ ...v, ...patch }, 25, 120), 0);
  assert.equal(delay(v, 60, 120), 0);
});

test('Liquid Player сохраняет холст 4K для Full HD на экране 1440p', () => {
  const src = fs.readFileSync(path.join(__dirname, '../webview-preload.js'), 'utf8');
  const cv = { style: {} }, vt = { sr: 'max' };
  const lp = { open: true, v: { videoWidth: 1920, videoHeight: 1080 }, cv,
    wrap: { clientWidth: 2560, clientHeight: 1440 }, host: { dataset: {} },
    eng: { size(w, h) { cv.width = w; cv.height = h; } } };
  const layout = require('node:vm').runInNewContext(
    src.slice(src.indexOf('function srTarget('), src.indexOf('class RtxEngine')) +
    src.slice(src.indexOf('function lpLayout()'), src.indexOf('function lpPlaceSplit()')) + '\nlpLayout',
    { lp, vt, window: { devicePixelRatio: 1 }, lpPlaceSplit() {} });
  layout();
  assert.deepEqual([cv.width, cv.height], [3840, 2160]);
  assert.deepEqual([cv.style.width, cv.style.height], ['2560px', '1440px']);
  vt.sr = 'off';
  layout();
  assert.deepEqual([cv.width, cv.height], [2560, 1440]);
});

test('YouTube ограничивает скрипты фильтров только на своём домене', () => {
  const { AdBlock } = require('../main/adblock');
  const scripts = ['run([`unsafe`])', 'run([`ytInitialPlayerResponse.adSlots`])'];
  const ctx = { scripts: true, activeFor: () => true, parseUrl: url => new URL(url),
    blocker: { getCosmeticsFilters: () => ({ scripts }) } };
  const select = url => AdBlock.prototype.scriptsFor.call(ctx, url);
  assert.deepEqual(select('https://www.youtube.com/'), [scripts[1]]);
  assert.deepEqual(select('https://notyoutube.com/'), scripts);
});

test('Rust/Wasm version ordering and JS fallback', () => {
  const compare = require('../main/version');
  const versions = ['1.2.0-beta', '1.2.0-beta.0', '1.2.0-beta.10', '1.2.0', '1.2.1-beta', '1.12.0', '2.0.0'];
  for (const [i,a] of versions.entries()) for (const [j,b] of versions.entries())
    assert.equal(compare(a, b), i > j);
  assert.equal(compare('1.2.0+build', '1.2.0'), false);
  assert.equal(compare('1.2.0-rc.1', '1.2.0'), undefined);
  assert.equal(load(['newer']).newer('1.2.0-rc.2', '1.2.0-rc.1'), true);
});

test('Rust browser settings and suggestion cache match fallback', () => {
  const { core, sleepSetting, suggestions } = require('../main/browser-core');
  assert.ok(core);
  for (const n of [0, 5, 10, 20, 60]) assert.equal(sleepSetting(false, String(n)), n);
  for (const n of [0, 1024, 1536, 2048, 3072]) assert.equal(sleepSetting(true, n), n);
  for (const bad of [NaN, Infinity, -1, 0.5, 'x']) assert.equal(sleepSetting(true, bad), 0);
  for (const cache of [suggestions(), suggestions(null)]) {
    const epoch = cache.epoch;
    for (let i = 0; i < 300; i++) cache.set(i, [i], epoch);
    assert.deepEqual(cache.get(0), [0]);
    cache.set(300, [], epoch);
    assert.equal(cache.get(1), undefined);
    assert.deepEqual(cache.get(300), []);
    cache.set(0, [42], epoch);
    assert.equal(cache.size, 300);
    assert.deepEqual(cache.get(0), [42]);
    cache.clear();
    cache.set(400, [400], epoch);
    assert.equal(cache.size, 0);
    cache.set(0, [7], cache.epoch);
    assert.deepEqual(cache.get(0), [7]);
  }
});

test('Rust planner counts shared renderers once and protects active groups', () => {
  const { memoryPlan } = require('../main/browser-core');
  const tabs = [ [1,11,400], [2,11,400], [3,12,300], [4,13,300], [5,0,500] ]
    .map(([wcId,pid,mb]) => ({wcId,pid,mb}));
  const plan = (limit, times) => memoryPlan(tabs, {limit,
    candidates: times.map((time,i) => ({id:i+1,time}))});
  assert.deepEqual(plan(900,[1,null,3,4,0]), { before:1000, ids:[3] });
  assert.deepEqual(plan(900,[1,5,3,4]), { before:1000, ids:[3] });
  assert.deepEqual(plan(900,[1,2,3,4]), { before:1000, ids:[1,2] });
  assert.deepEqual(plan(1000,[1,2,3,4]), { before:1000, ids:[] });
  assert.deepEqual(plan(0,[1,2,3,4]), { before:1000, ids:[] });
  assert.deepEqual(plan(100,[1,null,3,4]), { before:1000, ids:[3,4] });
});

test('Rust and fallback select identical tabs across mixed processes', () => {
  const { memoryPlan } = require('../main/browser-core');
  let seed = 123;
  const rand = n => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) % n;
  for (let i = 0; i < 250; i++) {
    const tabs = Array.from({length: rand(90)}, (_,j) => ({wcId: j+1, pid: rand(38), mb: rand(500)}));
    const candidates = tabs.filter(() => rand(5)).map(t => ({id:t.wcId, time:rand(20)}));
    const request = {limit:rand(7000), candidates};
    assert.deepEqual(memoryPlan(tabs, request), memoryPlan(tabs, request, null));
  }
});

test('Rust and fallback: icons, cache TTL, screenshots, downloads, mini window', () => {
  const {createTools} = require('../main/browser-tools');
  for (const tools of [createTools(), createTools(null)]) {
    assert.equal(tools.iconSize('32x32 192X192 512x16 any', 96), 192);
    assert.equal(tools.iconSize('0x0 12bad 300x 65536x65536', 96), 96);
    assert.equal(tools.iconSize('x'.repeat(5000), 32), 32);
    const list = tools.icons([{url:'https://a',size:32},{url:'https://b',size:180},
      {url:'https://a',size:192},{url:'file:///private',size:192}]);
    assert.deepEqual(list.map(i=>i.size),[192,180]);
    assert.equal(tools.iconFresh(0,true,14*864e5-1),true);
    assert.equal(tools.iconFresh(0,true,14*864e5),false);
    assert.equal(tools.iconFresh(0,false,864e5),false);
    assert.equal(tools.iconFresh(100,false,99),false);
    const shot = tools.capture({width:5000,height:30333});
    assert.equal(shot.cut,true);
    assert.equal(shot.width,4000);
    assert.equal(shot.clips.length,8);
    assert.equal(shot.clips.at(-1).height,2000);
    assert.equal(tools.capture({width:3.1,height:4000.1}).clips[1].height,1);
    assert.throws(()=>tools.capture({width:NaN,height:1}));
    assert.equal(tools.speed(1500,500),3000);
    assert.equal(tools.speed(-1,500),0);
    assert.equal(tools.speed(1,0),0);
    assert.equal(tools.percent(1,0),-1);
    assert.equal(tools.percent(3,2),100);
    assert.equal(tools.percent(1,8),13);
    assert.equal(tools.opacity(0.1),0.3);
    assert.equal(tools.opacity(2),1);
  }
});

test('Rust translation batches preserve order, repeated lines and encoded lengths', async () => {
  const {chunk,translateBatch} = require('../main/translate');
  const input = Array.from({length:200}, (_,i) => 'Я🎥'.repeat(i % 110));
  for (const [chars,items,measure] of [[1800,120,t=>encodeURIComponent(t).length],
    [1800,60,t=>encodeURIComponent(t).length+3],[9000,100,t=>t.length]]) {
    const result = chunk(input,chars,items,measure);
    assert.deepEqual(result,chunk(input,chars,items,measure,null));
    assert.deepEqual(result.flat(),input.map((_,i)=>i));
  }
  let requests = 0;
  const fetchFn = async url => {
    requests++;
    assert.equal(new URL(url).searchParams.get('q'),'one\ntwo');
    return {ok:true,json:async()=>[[['один\nдва']]]};
  };
  assert.deepEqual(await translateBatch(fetchFn,['one','two','one']),['один','два','один']);
  assert.deepEqual(await translateBatch(fetchFn,['two','one']),['два','один']);
  assert.equal(requests,1);
});
