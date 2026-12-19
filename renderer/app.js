/* Liquid — логика интерфейса */
const $ = (s) => document.querySelector(s);
const L = window.liquid;
const NEWTAB = new URL('newtab.html', location.href).href;
const ERRPAGE = new URL('error.html', location.href).href;
const PARTITION = L.part || 'persist:liquid';
// ---------- размер интерфейса (Настройки → Оформление) ----------
// Хранится в браузере, общий для всех окон; увеличивает панели, меню и окошки Liquid, а не сайты
const UI_SCALES = [0.9, 1, 1.1, 1.25, 1.5];
function uiScale() { const v = parseFloat(document.documentElement.style.getPropertyValue('--ui')); return v > 0 ? v : 1; }
function applyUiScale(v) {
  v = UI_SCALES.includes(+v) ? +v : 1;
  document.documentElement.style.setProperty('--ui', String(v));
  window.dispatchEvent(new Event('resize')); // полоса вкладок пересчитывает ширину вкладок
  return v;
}
try { applyUiScale(localStorage.getItem('liquid.ui') || 1); } catch { applyUiScale(1); }
window.addEventListener('storage', (e) => { if (e.key === 'liquid.ui') applyUiScale(e.newValue || 1); }); // поменяли в другом окне
window.setUiScale = (v) => { v = applyUiScale(v); try { localStorage.setItem('liquid.ui', String(v)); } catch {} return v; };
window.uiScale = uiScale;
if (L.incognito) document.body.classList.add('incognito');

const SEARCH = {
  google: 'https://www.google.com/search?q=',
  yandex: 'https://yandex.ru/search/?text=',
  ddg: 'https://duckduckgo.com/?q=',
  bing: 'https://www.bing.com/search?q=',
};

let settings = { search: 'google' };
const tabs = [];
let active = null;
let uid = 0;

if (L.platform === 'darwin') document.body.classList.add('mac');

// ---------- журнал: всё, что ломается в интерфейсе, уходит в лог ----------
window.addEventListener('error', (e) => L.diag.log('error', 'интерфейс', e.message || String(e.error), `${(e.filename || '').split('/').pop()}:${e.lineno}:${e.colno}${e.error && e.error.stack ? ' ' + e.error.stack.split('\n').slice(1, 3).join(' ').trim() : ''}`));
window.addEventListener('unhandledrejection', (e) => L.diag.log('error', 'интерфейс', 'Необработанная ошибка: ' + ((e.reason && (e.reason.stack || e.reason.message)) || e.reason)));


// датчик заминок окна браузера: долгие задачи интерфейса (больше 300 мс) — в журнал
try { new PerformanceObserver((l) => { for (const e of l.getEntries()) if (e.duration > 300) L.diag.log('warn', 'заминка', `Окно браузера было занято ${Math.round(e.duration)} мс`); }).observe({ type: 'longtask', buffered: false }); } catch {}

// ---------- утилиты ----------
// loadURL отклоняется, если загрузку прервали (ушли на другую страницу, перезагрузили) — это не ошибка;
// настоящие ошибки загрузки и так приходят событием did-fail-load и показываются страницей «Не открылось»
const quiet = (p) => { if (p && p.catch) p.catch(() => {}); return p; };
let toastT;
function toast(text, error, action) {
  if (error) L.diag.log('warn', 'сообщение', text); // всё, что браузер показал как ошибку, тоже пишем
  const t = $('#toast');
  t.textContent = text;
  if (action) {
    const b = document.createElement('button'); b.className = 'toast-act'; b.textContent = action.label;
    b.onclick = () => { t.classList.remove('show'); action.run(); };
    t.appendChild(b);
  }
  t.classList.toggle('act', !!action);
  t.classList.toggle('error', !!error);
  t.classList.add('show');
  clearTimeout(toastT);
  toastT = setTimeout(() => t.classList.remove('show'), action ? 6000 : error ? 5200 : 2600);
}

function toUrl(input) {
  const s = input.trim();
  if (!s) return NEWTAB;
  if (/^(https?|file|about|data):/i.test(s)) return s;
  if (/^localhost(:\d+)?(\/|$)/i.test(s) || /^\d{1,3}(\.\d{1,3}){3}(:\d+)?(\/|$)/.test(s) || /^\[[0-9a-f:]+\](:\d+)?(\/|$)/i.test(s)) return 'http://' + s;
  if (!/\s/.test(s) && /^[^\s/]+\.[a-zа-яё]{2,}(:\d+)?(\/.*)?$/i.test(s)) return 'https://' + s;
  return (SEARCH[settings.search] || SEARCH.google) + encodeURIComponent(s);
}
const isInternal = (u) => !u || u.startsWith(NEWTAB.split('#')[0]) || u.startsWith(ERRPAGE.split('#')[0]);
const newtabUrl = () => `${NEWTAB}#search=${settings.search}${L.incognito ? '&private=1' : ''}`;

// ---------- вкладки ----------
// Вкладка живёт и без webview: «спящая» вкладка хранит только адрес, заголовок и иконку (почти 0 МБ ОЗУ)
const BLOCK_ERRORS = [-101, -100, -118, -7, -105, -107, -324, -356, -137, -21];
const closedTabs = [];

function createTab(url, { background = false, lazy = false, title = '', favicon = '', after = null } = {}) {
  const id = ++uid;
  const el = document.createElement('div');
  el.className = 'tab';
  el.innerHTML = `
    <span class="spin"></span>
    <img class="fav" alt="" />
    <span class="title">Новая вкладка</span>
    <svg class="audio" viewBox="0 0 24 24"><path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M16 9a4 4 0 0 1 0 6M18.5 6.5a7.5 7.5 0 0 1 0 11"/></svg>
    <button class="x" title="Закрыть"><svg viewBox="0 0 24 24"><path d="M7 7l10 10M17 7L7 17"/></svg></button>`;
  const fav = el.querySelector('.fav');
  fav.src = favicon || 'favicon.svg';
  fav.onerror = () => { fav.src = 'favicon.svg'; };

  unfreezeTabWidths();
  const startUrl = url ? toUrl(url) : newtabUrl();
  const tab = { id, wv: null, el, fav, title: title || 'Новая вкладка', url: startUrl, favicon, loading: false, wcId: null, lastActive: Date.now(), page: {}, ads: 0 };
  if (after && tabs.includes(after)) tabs.splice(tabs.indexOf(after) + 1, 0, tab); else tabs.push(tab);

  el.addEventListener('mousedown', (e) => {
    if (e.button === 1) { e.preventDefault(); freezeTabWidths(); closeTab(tab); return; }
    if (e.button === 0 && !e.target.closest('.x')) activate(tab);
  });
  el.addEventListener('pointerdown', (e) => { if (e.button === 0 && !e.target.closest('.x')) tabDrag(tab, e); });
  el.addEventListener('dragstart', (e) => e.preventDefault()); // значок — картинка: без этого браузер начинал свой перенос картинки и обрывал наш
  el.addEventListener('contextmenu', (e) => { e.preventDefault(); tabMenu(tab, e.clientX, e.clientY); });
  el.querySelector('.x').addEventListener('click', (e) => { e.stopPropagation(); freezeTabWidths(); closeTab(tab); });

  flipTabs(() => { if (after && tabs.includes(after) && after.el.nextSibling) $('#tabs').insertBefore(el, after.el.nextSibling); else $('#tabs').appendChild(el); });
  window.onTabCreated && window.onTabCreated(tab, { after }); // пространства и группы (features4.js)
  if (lazy) { tab.sleeping = true; el.classList.add('sleeping'); updateTab(tab); }
  else attachWebview(tab, startUrl);
  if (!background || !active) activate(tab);
  fitTabs();
  saveSession();
  return tab;
}

// Заготовленная вкладка: процесс страницы запускается заранее, в фоне. Новой вкладке не нужно ждать
// запуска процесса (на Windows это 100–300 мс) — она берёт готовую и сразу начинает грузить сайт.
// (Запасной процесс самого Chromium вкладкам Liquid не подходит: у них своя сессия.)
let spareWv = null, spareT = 0;
function makeSpare() {
  clearTimeout(spareT);
  // запуск webview — тяжёлая задача окна: делаем её, когда окно свободно, а не посреди анимации вкладок
  spareT = setTimeout(() => (window.requestIdleCallback || setTimeout)(() => {
    if (spareWv || document.hidden) return;
    try { if (localStorage.getItem('liquid.noSpare')) return; } catch {} // для замеров «без заготовки»
    const wv = document.createElement('webview');
    wv.setAttribute('partition', PARTITION);
    wv.setAttribute('allowpopups', '');
    wv.setAttribute('webpreferences', 'contextIsolation=yes');
    wv.src = 'about:blank';
    wv.className = 'spare';
    wv.addEventListener('dom-ready', () => { wv.__ready = true; }, { once: true });
    $('#views').appendChild(wv);
    spareWv = wv;
  }, { timeout: 2000 }), 1200);
}
function takeSpare() {
  const wv = spareWv;
  if (!wv || !wv.__ready) return null;
  spareWv = null;
  wv.classList.remove('spare');
  makeSpare(); // следующую — заготавливаем снова
  return wv;
}
window.spareReady = () => !!(spareWv && spareWv.__ready);
// заготовка помнит, кем представляться (сменили в настройках) — делаем новую
window.dropSpare = () => { if (spareWv) { spareWv.remove(); spareWv = null; } makeSpare(); };

function attachWebview(tab, url) {
  // Заготовка подходит, если вкладка открывается сразу с адресом (а не просыпается из сна со своей историей)
  let wv = takeSpare();
  const reused = !!wv;
  if (!wv) {
    wv = document.createElement('webview');
    wv.setAttribute('partition', PARTITION);
    wv.setAttribute('allowpopups', '');
    wv.setAttribute('webpreferences', 'contextIsolation=yes');
    wv.src = url;
  }
  tab.wv = wv;
  if (reused) { try { tab.wcId = wv.getWebContentsId(); applyNav(tab); } catch {} }
  else wv.addEventListener('did-attach', () => { try { if (!tab.wcId) { tab.wcId = wv.getWebContentsId(); applyNav(tab); } } catch {} }, { once: true });
  tab.sleeping = false;
  tab.loading = true;
  tab.el.classList.remove('sleeping');
  tab.sleptWhy = '';
  // проснулась из сна — возвращаем прокрутку, на которой её усыпили
  const sc = tab.scroll; tab.scroll = null;
  if (sc && sc.url === url) wv.addEventListener('did-finish-load', () => { try { quiet(wv.executeJavaScript(`scrollTo(${+sc.x || 0}, ${+sc.y || 0})`)); } catch {} }, { once: true });
  const { fav, el } = tab;

  wv.addEventListener('dom-ready', () => {
    if (!tab.wcId) { tab.wcId = wv.getWebContentsId(); applyNav(tab); }
    if (isInternal(tab.url) && window.sendTheme) window.sendTheme(wv);
  });
  wv.addEventListener('page-title-updated', (e) => { tab.title = e.title; updateTab(tab); window.historyTitle && window.historyTitle(tab); });
  wv.addEventListener('page-favicon-updated', (e) => { if (e.favicons?.length) { tab.favicon = e.favicons[e.favicons.length - 1]; fav.src = tab.favicon; saveSession(); } });
  wv.addEventListener('did-start-loading', () => { tab.loading = true; updateTab(tab); });
  wv.addEventListener('did-stop-loading', () => { tab.loading = false; updateTab(tab); guardScan(tab); saveSession(); });
  wv.addEventListener('media-started-playing', () => { el.classList.add('playing'); tab.playing = true; });
  wv.addEventListener('media-paused', () => { el.classList.remove('playing'); tab.playing = false; });
  wv.addEventListener('ipc-message', (e) => {
    if (e.channel !== 'liquid') return;
    const m = e.args[0] || {};
    if (m.type === 'nav') { mouseNav(tab, m.dir); return; }
    if (m.type === 'typed') { tab.typed = !!m.on; return; } // человек печатает на странице — сам браузер её не усыпит
    window.onPageMsg && window.onPageMsg(tab, m);
  });
  const onNav = (e) => {
    if (e.isMainFrame === false) return;
    if (e.url) tab.url = e.url; // адрес приходит в самом событии — синхронно спрашивать вкладку не нужно
    if (isInternal(tab.url)) { fav.src = 'favicon.svg'; tab.favicon = ''; }
    updateTab(tab);
  };
  wv.addEventListener('did-navigate', (e) => {
    fav.src = 'favicon.svg'; tab.favicon = ''; tab.guard = null; tab.page = {}; tab.translated = false; tab.ads = 0; tab.typed = false;
    onNav(e);
    if (/^https?:/.test(e.url)) {
      window.historyAdd && window.historyAdd(tab, e.url);
    }
  });
  wv.addEventListener('did-navigate-in-page', (e) => { onNav(e); if (e.isMainFrame && /^https?:/.test(e.url)) window.historyAdd && window.historyAdd(tab, e.url); });
  wv.addEventListener('did-fail-load', async (e) => {
    if (!e.isMainFrame || e.errorCode === -3) return; // -3 = отменено
    const blocked = BLOCK_ERRORS.includes(e.errorCode);
    L.diag.log('warn', 'загрузка', `${e.errorDescription} (${e.errorCode})${blocked ? ' — похоже на блокировку' : ''}`, L.incognito ? '(инкогнито — адрес не записан)' : e.validatedURL);
    // Авто-VPN: сайт похож на заблокированный → пробуем через VPN один раз
    if (blocked && !(tab.unblocked || (tab.unblocked = new Set())).has(e.validatedURL)) {
      tab.unblocked.add(e.validatedURL);
      const r = await L.vpnUnblock(e.validatedURL);
      if (r.ok) {
        toast(`${r.host} похоже заблокирован — открываю через VPN`);
        quiet(wv.loadURL(e.validatedURL));
        return;
      }
    }
    const hint = settings._vpnOn ? '' : 'vpn';
    quiet(wv.loadURL(`${ERRPAGE}#${encodeURIComponent(JSON.stringify({ url: e.validatedURL, code: e.errorCode, desc: e.errorDescription, hint }))}`));
  });
  // событие «crashed» в новых Electron убрано — падение вкладки приходит только так
  wv.addEventListener('render-process-gone', (e) => {
    const why = (e.details && e.details.reason) || e.reason || '';
    if (why === 'clean-exit') return;
    // в журнал падение пишет основной процесс, здесь только сообщение
    if (tab === active) toast('Вкладка упала — нажми «Обновить». Ошибка записана в журнал.', true);
  });
  wv.addEventListener('enter-html-full-screen', () => document.body.classList.add('fs'));
  wv.addEventListener('leave-html-full-screen', () => document.body.classList.remove('fs'));
  wv.addEventListener('found-in-page', (e) => {
    const r = e.result;
    if (r.finalUpdate) $('#findCount').textContent = r.matches ? `${r.activeMatchOrdinal}/${r.matches}` : '0';
  });
  if (!reused) $('#views').appendChild(wv); // заготовка уже на месте: перенос webview в DOM перезапустил бы его
  layoutViews();
  window.onWebviewCreated && window.onWebviewCreated(tab, wv); // дополнения (features3.js) вешают свои обработчики
  if (reused) {
    // пустая заготовка не должна остаться в истории: «Назад» с первой страницы вкладки вёл бы на белый лист
    wv.addEventListener('did-navigate', () => { try { wv.clearHistory(); } catch {} }, { once: true });
    quiet(wv.loadURL(url)); // обработчики уже висят — теперь можно грузить
  }
  else makeSpare();
  return wv;
}

// боковые кнопки мыши (XButton1/2): назад и вперёд — и над страницей, и над панелью браузера
let lastMouseNav = 0;
function mouseNav(tab, dir) {
  const wv = tab && tab.wv; if (!wv) return;
  // одно нажатие приходит и событием мыши, и командой окна Windows — второе пропускаем
  if (Date.now() - lastMouseNav < 350) return;
  lastMouseNav = Date.now();
  try { if (dir === 'back' ? tab.canBack : tab.canFwd) dir === 'back' ? wv.goBack() : wv.goForward(); } catch {}
}
window.mouseNav = mouseNav;
for (const ev of ['mousedown', 'mouseup', 'auxclick']) {
  window.addEventListener(ev, (e) => {
    if (e.button !== 3 && e.button !== 4) return;
    e.preventDefault();
    if (ev === 'mouseup') mouseNav(active, e.button === 3 ? 'back' : 'forward');
  }, true);
}

function sleepTab(tab, why) {
  if (!tab.wv || tab === active || tab.playing) return false;
  // Перед сном запоминаем, докуда страница прокручена — проснётся на том же месте. Ответа ждём недолго:
  // вкладка уже считается спящей, а её webview убирается сразу после ответа (или через 0,8 с)
  const wv = tab.wv;
  wv.style.visibility = 'hidden';
  let gone = false;
  const drop = () => { if (gone) return; gone = true; wv.remove(); };
  try {
    const url = tab.url;
    Promise.race([wv.executeJavaScript('[scrollX, scrollY]'), new Promise((r) => setTimeout(r, 800))])
      .then((s) => { if (Array.isArray(s) && (s[0] || s[1]) && tab.url === url) tab.scroll = { url, x: s[0], y: s[1] }; }, () => {})
      .finally(drop);
  } catch { drop(); }
  tab.wv = null;
  tab.wcId = null;
  tab.sleeping = true;
  tab.sleptWhy = why || '';
  tab.loading = false;
  tab.typed = false;
  tab.el.classList.add('sleeping');
  tab.el.classList.remove('playing');
  updateTab(tab);
  return true;
}
// Сам браузер не усыпляет вкладку, где человек начал что-то печатать (форма, письмо, комментарий) — текст пропал бы
const autoSleepable = (t) => t.wv && t !== active && !t.playing && !t.typed && !t.pinned;
// фоновые вкладки засыпают сами
setInterval(() => {
  const mins = Number(settings.sleepAfter ?? 20);
  if (!mins) return;
  const now = Date.now();
  for (const t of tabs) if (autoSleepable(t) && now - t.lastActive > mins * 60e3) sleepTab(t);
}, 60e3);
// Не хватает памяти: вкладки вместе занимают больше порога (Настройки → Скорость, по умолчанию 1,5 ГБ) — усыпляем
// самые давно не открывавшиеся фоновые, не дожидаясь срока. Не молча: сообщение, пометка на вкладке и строка в журнале
async function memPressureCheck() {
  const limit = Number(settings.sleepMem ?? 1536);
  if (!limit) return 0;
  const cand = tabs.filter(autoSleepable);
  if (!cand.length) return 0;
  const snapshot = new Map(cand.filter(t => t.wcId).map(t => [t.wcId, { t, time: t.lastActive, url: t.url }]));
  const candidates = Array.from(snapshot, ([id, entry]) => ({ id, time: entry.time }));
  let m;
  try { m = await L.mem({ limit, candidates }); } catch { return 0; }
  if (Number(settings.sleepMem ?? 1536) !== limit) return 0;
  if (!m.plan) return 0;
  let n = 0;
  const before = m.plan.before;
  // Пока шёл запрос, пользователь мог переключиться, открыть страницу или начать ввод.
  const selected = [];
  for (const id of m.plan.ids) {
    const entry = snapshot.get(id);
    if (!entry || entry.t.wcId !== id || !autoSleepable(entry.t) ||
        entry.t.lastActive !== entry.time || entry.t.url !== entry.url || !tabs.includes(entry.t)) return 0;
    selected.push(entry.t);
  }
  for (const t of selected) if (sleepTab(t, 'память')) n++;
  if (n) {
    const k = n % 10 === 1 && n % 100 !== 11 ? 'фоновую вкладку' : n % 10 >= 2 && n % 10 <= 4 && (n % 100 < 12 || n % 100 > 14) ? 'фоновые вкладки' : 'фоновых вкладок';
    toast(`Усыпил ${n} ${k} — не хватало памяти`);
    L.diag.log('info', 'память', `Усыпил фоновых вкладок: ${n} — вкладки занимали ${before} МБ при пороге ${limit} МБ (Настройки → Скорость)`);
  }
  return n;
}
window.memPressureCheck = memPressureCheck;
setInterval(memPressureCheck, 30e3);

function updateTab(tab) {
  const { el } = tab;
  el.classList.toggle('loading', !!tab.loading);
  const title = isInternal(tab.url) ? (tab.url.startsWith(ERRPAGE.split('#')[0]) ? 'Не открылось' : 'Новая вкладка') : (tab.title || tab.url);
  el.querySelector('.title').textContent = title;
  el.title = title + (tab.sleeping ? (tab.sleptWhy === 'память' ? '\n💤 Усыплена — не хватало памяти. Проснётся при клике' : '\n💤 Спит — проснётся при клике') : '');
  if (tab === active) syncChrome();
}

function activate(tab) {
  if (active === tab) return;
  if (active) active.lastActive = Date.now();
  active?.el.classList.remove('active');
  active = tab;
  if (!tab.wv) attachWebview(tab, tab.url);
  tab.el.classList.add('active');
  tab.lastActive = Date.now();
  tab.el.scrollIntoView({ inline: 'nearest', behavior: 'smooth' });
  layoutViews();
  syncChrome();
  closeFind();
  window.onTabActivated && window.onTabActivated(tab);
  if (isInternal(tab.url)) setTimeout(() => $('#url').focus(), 60);
  else tab.wv.focus();
  saveSession();
}

function layoutViews() {
  for (const t of tabs) if (t.wv) t.wv.classList.toggle('active', t === active);
}

function closeTab(tab, opts) {
  const i = tabs.indexOf(tab);
  if (i < 0) return;
  const moved = !!(opts && opts.moved); // вкладку унесли в другое окно — в «закрытые» не кладём
  if (!moved && !L.incognito && !isInternal(tab.url)) { closedTabs.push({ url: tab.url, title: tab.title, i }); if (closedTabs.length > 25) closedTabs.shift(); }
  tabs.splice(i, 1);
  flipTabs(() => {
    // вкладка покидает ряд сразу и гаснет на своём месте поверх него; соседи плавно съезжаются (трансформацией)
    const el = tab.el, x = el.offsetLeft, y = el.offsetTop, w = el.offsetWidth;
    Object.assign(el.style, { position: 'absolute', left: x + 'px', top: y + 'px', width: w + 'px' });
    el.classList.add('closing');
  });
  if (tab.wv) { tab.wv.style.visibility = 'hidden'; try { tab.wv.setAudioMuted(true); } catch {} }
  // разбор webview — тяжёлая операция; делаем её, когда окно свободно, а не во время анимации закрытия
  setTimeout(() => { tab.el.remove(); fitTabs(); }, 300);
  if (tab.wv) { const wv = tab.wv; (window.requestIdleCallback || setTimeout)(() => wv.remove(), { timeout: 1500 }); }
  if (active === tab) {
    active = null;
    // следующая вкладка — из того же пространства (features4.js), иначе соседняя
    const next = window.nextTabAfterClose ? window.nextTabAfterClose(i, tab) : tabs[Math.min(i, tabs.length - 1)];
    if (next) activate(next);
    else if (extraWin) { L.win.close(); return; } // в дополнительном окне закрыли последнюю вкладку — закрываем окно, как Chrome
    else createTab();
  }
  saveSession();
}

// ---------- перетаскивание вкладок: порядок и вынос в отдельное окно ----------
// Потянул вкладку вдоль полосы — она меняется местами с соседями (в пределах своей группы).
// Вытянул вниз на страницу или за край окна и отпустил — вкладка открывается в новом окне под курсором.
function tearOutAt(ev) {
  const row = $('#tabsrow').getBoundingClientRect();
  return ev.clientY > row.bottom + 56 || ev.clientY < -8 || ev.clientX < -8 || ev.clientX > innerWidth + 8;
}
function moveTabNear(tab, target, before) {
  if (tab === target) return;
  flipTabs(() => target.el.parentNode.insertBefore(tab.el, before ? target.el : target.el.nextSibling), tab);
  tabs.splice(tabs.indexOf(tab), 1);
  tabs.splice(tabs.indexOf(target) + (before ? 0 : 1), 0, tab);
}
// Закрываешь вкладки крестиком подряд — оставшиеся не меняют ширину, пока мышь над полосой (как в Chrome):
// следующий крестик оказывается под курсором. Ушла мышь с полосы — вкладки плавно занимают место
let tabsFrozen = false;
function freezeTabWidths() {
  if (tabsFrozen) return;
  tabsFrozen = true;
  for (const t of tabs) t.el.style.flex = `0 0 ${t.el.offsetWidth}px`;
}
function unfreezeTabWidths() {
  if (!tabsFrozen) return;
  tabsFrozen = false;
  flipTabs(() => { for (const t of tabs) t.el.style.flex = ''; });
  window.tabGlider && window.tabGlider.kick();
}
$('#tabsrow').addEventListener('pointerleave', unfreezeTabWidths);
window.addEventListener('resize', unfreezeTabWidths);

function tabDrag(tab, e) {
  const el = tab.el, sx = e.clientX, sy = e.clientY, pid = e.pointerId, x0 = el.offsetLeft;
  let moving = false, moved = false;
  try { el.setPointerCapture(pid); } catch {} // мышь продолжаем слышать и за пределами окна
  const move = (ev) => {
    if (!moving) {
      if (Math.abs(ev.clientX - sx) < 6 && Math.abs(ev.clientY - sy) < 6) return;
      moving = true; el.classList.add('dragging'); document.body.classList.add('tab-dragging');
      el.style.transition = 'opacity .2s'; // вкладка едет за мышью без запаздывания
    }
    const out = tearOutAt(ev) && !L.incognito;
    el.classList.toggle('tear', out);
    document.body.classList.toggle('tab-tearing', out);
    // вкладка под пальцем: сдвиг от её места в ряду до курсора (в пределах полосы)
    const box = $('#tabs'), want = Math.max(0, Math.min(box.clientWidth - el.offsetWidth, x0 + ev.clientX - sx));
    el.style.transform = out ? '' : `translate3d(${(want - el.offsetLeft).toFixed(1)}px, -1px, 0) scale(1.03)`;
    if (out) return;
    // сосед под курсором: та же группа и пространство, середину перешли — меняемся местами
    for (const t of tabs) {
      if (t === tab || t.el.offsetParent === null || t.group !== tab.group || t.space !== tab.space) continue;
      const r = t.el.getBoundingClientRect();
      if (ev.clientX < r.left || ev.clientX > r.right) continue;
      const before = ev.clientX < r.left + r.width / 2;
      const ti = tabs.indexOf(t), mi = tabs.indexOf(tab);
      if ((before && mi > ti) || (!before && mi < ti)) { moveTabNear(tab, t, before); moved = true; fitTabs(); }
      break;
    }
  };
  const up = (ev) => {
    el.removeEventListener('pointermove', move); el.removeEventListener('pointerup', up); el.removeEventListener('pointercancel', up);
    try { el.releasePointerCapture(pid); } catch {}
    el.classList.remove('dragging', 'tear'); document.body.classList.remove('tab-dragging', 'tab-tearing');
    el.style.transition = ''; el.style.transform = ''; // мягко встаёт на своё место в ряду (переход из CSS)
    if (!moving) return;
    if (ev.type === 'pointerup' && tearOutAt(ev)) { tearOffTab(tab, ev.screenX, ev.screenY); return; }
    if (moved) saveSession();
  };
  el.addEventListener('pointermove', move); el.addEventListener('pointerup', up); el.addEventListener('pointercancel', up);
}
// открыть вкладку в новом окне (x, y — экранные координаты курсора; без них окно встанет само)
function tearOffTab(tab, x, y) {
  if (L.incognito) { toast('Вкладку из инкогнито нельзя унести в обычное окно'); return; }
  if (tabs.length < 2) { toast('Это единственная вкладка в окне'); return; }
  const url = tab.url;
  L.win.open(isInternal(url) ? '' : url, x, y);
  closeTab(tab, { moved: true });
}
window.tearOffTab = tearOffTab;

function reopenClosed() {
  const c = closedTabs.pop();
  if (!c) { toast('Нет закрытых вкладок'); return; }
  const t = createTab(c.url, { title: c.title });
  const at = Math.min(c.i, tabs.length - 1);
  tabs.splice(tabs.indexOf(t), 1); tabs.splice(at, 0, t);
  // вставляем перед следующей вкладкой, а не по номеру элемента: в полосе вкладок есть ещё и подсветка активной
  $('#tabs').insertBefore(t.el, tabs[at + 1]?.el || null);
  saveSession();
}

// ---------- меню вкладки ----------
function tabMenu(tab, x, y) {
  const m = $('#tabMenu');
  const items = [
    [tab.sleeping ? 'Разбудить' : 'Усыпить (освободить память)', () => { if (tab.sleeping) activate(tab); else if (!sleepTab(tab)) toast('Эту вкладку сейчас нельзя усыпить'); }],
    ['Дублировать', () => createTab(tab.url, { after: tab })],
    ...(L.incognito ? [] : [['В отдельное окно', () => tearOffTab(tab)]]),
    ...(window.tabMenuExtra ? window.tabMenuExtra(tab) : []), // группы и пространства (features4.js)
    null,
    ['Закрыть другие', () => (window.visibleTabs ? window.visibleTabs() : tabs).filter((t) => t !== tab).forEach(closeTab)],
    ['Закрыть', () => closeTab(tab)],
  ];
  const escT = (t) => String(t).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
  m.innerHTML = items.map((it, i) => (it ? `<button data-i="${i}">${escT(it[0])}</button>` : '<hr>')).join('');
  m.onclick = (e) => { const b = e.target.closest('button'); if (!b) return; hideTabMenu(); items[+b.dataset.i][1](); };
  placeCtx(m, x, y);
  m.classList.add('open');
  setTimeout(() => document.addEventListener('mousedown', hideTabMenu, { once: true }), 0);
}
// меню у курсора. Меню увеличено вместе с интерфейсом (zoom), а его left/top тоже умножаются на масштаб — делим
function placeCtx(m, x, y) {
  const k = uiScale(), w = 240 * k, h = m.getBoundingClientRect().height || m.offsetHeight * k;
  m.style.left = Math.max(8, Math.min(x, innerWidth - w)) / k + 'px';
  m.style.top = Math.max(8, Math.min(y + 6, innerHeight - h - 8)) / k + 'px';
}
window.placeCtx = placeCtx;
function hideTabMenu(e) { if (e && e.target.closest && e.target.closest('#tabMenu')) { document.addEventListener('mousedown', hideTabMenu, { once: true }); return; } $('#tabMenu').classList.remove('open'); }

// ---------- восстановление сессии ----------
let saveT = 0;
// дополнительное окно (вытянутая вкладка, Ctrl+N) свои вкладки не сохраняет — иначе затёрло бы вкладки главного.
// Если главное закрыли, это окно становится главным и начинает сохранять
let extraWin = !!L.extra;
window.isExtraWin = () => extraWin;
L.win.onPromote(() => { extraWin = false; document.body.classList.remove('extra-win'); saveSession(); });
if (extraWin) document.body.classList.add('extra-win');
function saveSession() {
  if (L.incognito || extraWin) return;
  clearTimeout(saveT);
  saveT = setTimeout(writeSession, 400);
}
function writeSession() {
  const data = {
    tabs: tabs.map((t) => ({ url: t.url, title: t.title, favicon: t.favicon || '', space: t.space, group: t.group })),
    active: Math.max(0, tabs.indexOf(active)),
  };
  try { localStorage.setItem('liquid.session', JSON.stringify(data)); } catch {}
}
function restoreSession() {
  if (L.incognito || !settings.restore) return false;
  let data;
  try { data = JSON.parse(localStorage.getItem('liquid.session')); } catch {}
  // номер активной считаем до фильтрации, иначе после выброшенных страниц ошибки откроется соседняя вкладка
  const all = (data?.tabs || []).map((t, i) => ({ ...t, i }));
  const list = all.filter((t) => t.url && !t.url.startsWith(ERRPAGE.split('#')[0]));
  if (!list.length || list.every((t) => isInternal(t.url))) return false;
  let ai = list.findIndex((t) => t.i === (data.active || 0));
  if (ai < 0) ai = list.length - 1;
  list.forEach((t, i) => {
    const internal = isInternal(t.url);
    const nt = createTab(internal ? null : t.url, { background: i !== ai, lazy: i !== ai, title: t.title, favicon: t.favicon });
    window.onTabRestored && window.onTabRestored(nt, t);
  });
  activate(tabs[ai]);
  return true;
}
window.addEventListener('beforeunload', () => { clearTimeout(saveT); if (!L.incognito && !extraWin) writeSession(); });

function fitTabs() {
  if (fitTabs.raf) return; // несколько вызовов за кадр — один пересчёт
  fitTabs.raf = requestAnimationFrame(() => {
    fitTabs.raf = 0;
    const w = ($('#tabsrow').clientWidth - 230 - (window.tabsChromeWidth ? window.tabsChromeWidth() : 0)) / Math.max((window.visibleTabs ? window.visibleTabs() : tabs).length, 1);
    if (tabs.some((t) => t.el.classList.contains('narrow') !== (w < 90 && t !== active)))
      flipTabs(() => tabs.forEach((t) => t.el.classList.toggle('narrow', w < 90 && t !== active)));
  });
}
// Плавное движение вкладок (FLIP): состав и порядок меняем сразу, а каждую вкладку ведём трансформацией от старого
// места к новому. Раньше анимировались ширина и отступы — браузер пересчитывал раскладку всей полосы на каждом кадре
const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)');
function flipTabs(change, skip) {
  const box = $('#tabs');
  const live = () => box.querySelectorAll('.tab:not(.closing)');
  const before = new Map();
  if (!reduceMotion.matches && !document.hidden) for (const el of live()) before.set(el, el.getBoundingClientRect().left);
  change();
  if (!before.size) return;
  for (const el of live()) {
    if (skip && el === skip.el) continue;
    const b = before.get(el); if (b == null) continue;
    const dx = b - el.getBoundingClientRect().left;
    if (Math.abs(dx) < 1) continue;
    el.animate([{ transform: `translate3d(${dx}px,0,0)` }, { transform: 'translate3d(0,0,0)' }], { duration: 320, easing: 'cubic-bezier(.22,.9,.26,1)', composite: 'add' });
  }
}
window.addEventListener('resize', fitTabs);

function syncChrome() {
  if (!active) return;
  const { wv, url, loading } = active;
  const urlInput = $('#url');
  if (document.activeElement !== urlInput) urlInput.value = isInternal(url) ? '' : decodeSafe(url);
  $('#omni').classList.toggle('https', url.startsWith('https://'));
  renderGuard(active);
  const showLoad = loading && !isInternal(url);
  const wasLoading = document.body.classList.contains('loading');
  document.body.classList.toggle('loading', showLoad);
  if (wasLoading && !showLoad) {
    document.body.classList.add('loaded');
    clearTimeout(syncChrome.t);
    syncChrome.t = setTimeout(() => document.body.classList.remove('loaded'), 600);
  }
  $('#back').disabled = !active.canBack;
  $('#fwd').disabled = !active.canFwd;
  window.syncOmniExtras && window.syncOmniExtras(active);
}
function decodeSafe(u) { try { return decodeURI(u); } catch { return u; } }

function navigate(input) {
  const url = toUrl(input);
  if (!active) return createTab(url);
  if (!active.wv) attachWebview(active, url);
  else quiet(active.wv.loadURL(url === NEWTAB ? newtabUrl() : url));
  active.wv.focus();
}

// ---------- навигация ----------
$('#back').onclick = () => active?.canBack && active.wv.goBack();
$('#fwd').onclick = () => active?.canFwd && active.wv.goForward();
// «назад/вперёд» присылает основной процесс после каждого перехода (раньше — синхронный вопрос вкладке)
const navPending = new Map();
function applyNav(tab) { const s = navPending.get(tab.wcId); if (s) { navPending.delete(tab.wcId); tab.canBack = s.back; tab.canFwd = s.fwd; if (tab === active) syncChrome(); } }
L.tabs.onNav((s) => {
  const tab = tabs.find((t) => t.wcId === s.id);
  if (!tab) { navPending.set(s.id, s); if (navPending.size > 50) navPending.delete(navPending.keys().next().value); return; }
  tab.canBack = s.back; tab.canFwd = s.fwd;
  if (tab === active) { $('#back').disabled = !s.back; $('#fwd').disabled = !s.fwd; }
});
$('#reload').onclick = () => { if (!active) return; active.loading ? active.wv.stop() : active.wv.reload(); };
$('#newTab').onclick = () => createTab();
$('#omni').addEventListener('submit', (e) => { e.preventDefault(); navigate($('#url').value); $('#url').blur(); });
$('#url').addEventListener('focus', (e) => setTimeout(() => e.target.select(), 0));
$('#url').addEventListener('blur', syncChrome);
$('#url').addEventListener('keydown', (e) => { if (e.key === 'Escape') { $('#url').blur(); active?.wv.focus(); } });

// окно
$('#winctl').addEventListener('click', (e) => {
  const b = e.target.closest('button');
  if (b) L.win[b.dataset.act]();
});
$('.drag-fill').addEventListener('dblclick', () => L.win.max());

// ---------- поповеры ----------
function openPop(id) {
  closePops();
  $(id).classList.add('open');
  document.body.classList.add('popped');
}
function closePops() {
  document.querySelectorAll('.pop.open').forEach((p) => p.classList.remove('open'));
  document.body.classList.remove('popped');
}
$('#scrim').onclick = closePops;

// ---------- VPN ----------
// Окно VPN: состояние, серверы (нажал — подключился), куда идёт открытый сайт, скорость.
// Серверов может быть много: ключи по одному, несколько сразу или подписка https://… от VPN-сервиса
const vpnOpen = () => $('#vpnPop').classList.contains('open');
function renderVpn(s) {
  settings._vpnOn = s.on;
  const btn = $('#vpnBtn');
  const pop = $('#vpnPop');
  btn.classList.toggle('on', s.on);
  btn.classList.toggle('busy', !!s.busy);
  pop.classList.toggle('on', s.on);
  pop.classList.toggle('busy', !!s.busy);
  btn.querySelector('.lbl').textContent = s.on ? (s.country || 'VPN') : 'VPN';
  btn.title = s.on ? `VPN: ${s.name}${s.ping ? ' · ' + s.ping + ' мс' : ''}` : 'VPN выключен';
  $('#vpnTitle').textContent = s.busy ? 'Подключаю…' : s.on ? 'Подключён' : 'Выключен';
  $('#vpnSub').textContent = s.on
    ? `${s.flag ? s.flag + ' ' : ''}${s.name}${s.ip ? ' · ' + s.ip : ''}${s.ping ? ' · ' + s.ping + ' мс' : ''}`
    : settings.hasVpnKey ? `Готов: ${settings.vpnName || 'сервер'}` : 'Вставь ключ или ссылку подписки ниже';
  $('#vpnConnect').textContent = s.on ? 'Отключить' : 'Подключить';
  $('#vpnConnect').disabled = !!s.busy;
  $('#vpnSpeed').hidden = !s.on;
  if (!s.on) $('#vpnSpeedOut').hidden = true;
  if (vpnOpen()) { renderServers(); renderVpnSite(); }
}

let vpnServers = { list: [], subs: [] };
const pingCls = (p) => (p == null ? '' : p < 0 ? 'bad' : p < 150 ? 'good' : p < 400 ? 'mid' : 'bad');
async function renderServers(data) {
  if (data && data.list) vpnServers = data; else { try { vpnServers = await L.vpn.servers(); } catch {} }
  const { list, subs } = vpnServers;
  const box = $('#vpnList');
  box.replaceChildren(...list.map((x) => {
    const r = document.createElement('div');
    r.className = 'vs-row' + (x.on ? ' on' : '') + (x.cur ? ' cur' : '');
    r.dataset.id = x.id;
    r.title = x.on ? 'Подключён к этому серверу' : 'Подключиться к этому серверу';
    const f = Object.assign(document.createElement('span'), { className: 'vs-flag', textContent: x.flag || '🌐' });
    const n = document.createElement('span'); n.className = 'vs-name';
    n.append(Object.assign(document.createElement('span'), { textContent: x.name }), Object.assign(document.createElement('small'), { textContent: [x.proto, x.sub ? 'подписка ' + x.sub : '', x.host].filter(Boolean).join(' · ') }));
    const p = Object.assign(document.createElement('span'), { className: 'vs-ping ' + pingCls(x.ping), textContent: x.ping == null ? '' : x.ping < 0 ? 'нет ответа' : x.ping + ' мс' });
    const del = Object.assign(document.createElement('button'), { className: 'vs-x', textContent: '×', title: 'Удалить сервер' });
    r.append(f, n, p, del);
    return r;
  }));
  box.hidden = !list.length;
  $('#vpnListTools').hidden = !list.length;
  $('#vpnBest').checked = settings.vpnBest !== false;
  $('#vpnSubsUpd').hidden = !subs.length;
  $('#vpnKeyLbl').textContent = list.length ? 'Добавить ещё: ключ, несколько ключей или подписка' : 'Ключ, несколько ключей или ссылка подписки';
}

// куда идёт открытый сайт — и кнопка, чтобы поменять
const ROUTE_WHY = {
  builtin: 'через VPN — в списке известных заблокированных', community: 'через VPN — в общем списке заблокированных',
  learned: 'через VPN — не открывался напрямую, браузер запомнил', custom: 'через VPN — ты добавил его сам', all: 'через VPN — весь трафик',
  dpi: 'напрямую, через обход замедления', exclude: 'напрямую — ты так выбрал', russian: 'напрямую — российский сайт',
  'vpn-off': 'в списке для VPN, но VPN выключен', '': 'напрямую — не в списке заблокированных',
};
let vpnSiteHost = '';
async function renderVpnSite() {
  let host = ''; try { if (active && /^https?:/.test(active.url)) host = new URL(active.url).hostname.replace(/^www\./, ''); } catch {}
  vpnSiteHost = host;
  $('#vpnSite').hidden = !host;
  if (!host) return;
  const r = await L.vpn.route(host);
  if (host !== vpnSiteHost) return;
  $('#vpnSiteHost').textContent = host;
  $('#vpnSiteWhy').textContent = ROUTE_WHY[r.why] ?? (r.via === 'vpn' ? 'через VPN' : 'напрямую');
  $('#vpnSite').classList.toggle('via-vpn', r.via === 'vpn');
  const toVpn = r.via !== 'vpn' && r.why !== 'vpn-off';
  $('#vpnSiteBtn').textContent = toVpn ? 'Через VPN' : 'Напрямую';
  $('#vpnSiteBtn').dataset.via = toVpn ? 'vpn' : 'direct';
}
$('#vpnSiteBtn').onclick = async () => {
  const host = vpnSiteHost, via = $('#vpnSiteBtn').dataset.via;
  if (!host) return;
  await L.vpn.site(host, via);
  settings = await L.settings.get();
  await renderVpnSite();
  window.renderVpnExtras && window.renderVpnExtras();
  toast(via === 'vpn' ? `${host} теперь через VPN${settings._vpnOn ? '' : ' (когда VPN включён)'}` : `${host} теперь напрямую`);
  active?.wv?.reload();
};

async function vpnToggle(text) {
  $('#vpnErr').classList.remove('show');
  const st = await L.vpn.state();
  if (st.on && !text) { renderVpn((await L.vpn.disconnect()).state); toast('VPN выключен'); return; }
  if (!text && !settings.hasVpnKey) { $('#vpnKey').focus(); showVpnErr('Сначала вставь ключ или ссылку подписки'); return; }
  await vpnConnectTo(text || undefined);
}
async function vpnConnectTo(arg) {
  $('#vpnErr').classList.remove('show');
  const r = await L.vpn.connect(arg);
  settings = await L.settings.get();
  if (r.ok) {
    if (typeof arg === 'string') $('#vpnKey').value = '';
    renderVpn(r.state);
    toast(`VPN включён: ${r.state.flag ? r.state.flag + ' ' : ''}${r.state.name}${r.state.ping ? ' · ' + r.state.ping + ' мс' : ''}`);
    if (active && /^https?:/.test(active.url)) active.wv?.reload();
  } else { showVpnErr(r.error); renderServers(); }
}
function showVpnErr(t) { const e = $('#vpnErr'); e.textContent = t; e.classList.add('show'); }

$('#vpnBtn').onclick = () => { openPop('#vpnPop'); renderVpnFromState(); renderServers(); renderVpnSite(); };
$('#vpnOrb').onclick = () => vpnToggle($('#vpnKey').value.trim());
$('#vpnConnect').onclick = () => vpnToggle($('#vpnKey').value.trim());
$('#vpnAdd').onclick = async () => {
  const t = $('#vpnKey').value.trim();
  if (!t) { $('#vpnKey').focus(); return; }
  $('#vpnErr').classList.remove('show');
  $('#vpnAdd').disabled = true;
  const r = await L.vpn.add(t);
  $('#vpnAdd').disabled = false;
  if (!r.ok) { showVpnErr(r.error); return; }
  $('#vpnKey').value = '';
  settings = await L.settings.get();
  renderServers(r); renderVpnFromState();
  toast(`Серверов в списке: ${r.list.length}`);
  L.vpn.ping().then(renderServers).catch(() => {});
};
$('#vpnList').addEventListener('click', async (e) => {
  const row = e.target.closest('.vs-row'); if (!row) return;
  if (e.target.closest('.vs-x')) { renderServers(await L.vpn.remove(row.dataset.id)); settings = await L.settings.get(); renderVpnFromState(); return; }
  if (row.classList.contains('on')) return;
  await vpnConnectTo({ id: row.dataset.id });
});
$('#vpnPing').onclick = async () => { $('#vpnPing').disabled = true; renderServers(await L.vpn.ping()); $('#vpnPing').disabled = false; };
$('#vpnSubsUpd').onclick = async () => {
  $('#vpnSubsUpd').disabled = true;
  const r = await L.vpn.subsUpdate();
  $('#vpnSubsUpd').disabled = false;
  if (r.ok) { renderServers(r); toast('Подписка обновлена'); } else showVpnErr(r.error);
};
$('#vpnBest').onchange = async (e) => { settings = await L.settings.set({ vpnBest: e.target.checked }); };
$('#vpnSpeed').onclick = async () => {
  const out = $('#vpnSpeedOut');
  out.hidden = false; out.textContent = 'Проверяю скорость через VPN… (до 10 секунд)';
  $('#vpnSpeed').disabled = true;
  const r = await L.vpn.speed();
  $('#vpnSpeed').disabled = false;
  if (!r.ok) { out.textContent = 'Не получилось: ' + r.error; return; }
  out.replaceChildren('Скорость ', Object.assign(document.createElement('b'), { textContent: `${String(r.mbps).replace('.', ',')} Мбит/с` }), ` · пинг ${r.ping} мс`);
};
$('#vpnForget').onclick = async () => {
  if (!confirm('Удалить все серверы и подписки VPN?')) return;
  await L.vpn.disconnect();
  settings = await L.settings.set({ forgetVpn: true });
  renderVpnFromState(); renderServers();
  toast('Серверы VPN удалены');
};
$('#vpnAuto').onchange = async (e) => { settings = await L.settings.set({ vpnAuto: e.target.checked }); };
async function renderVpnFromState() { renderVpn(await L.vpn.state()); }
L.vpn.onState(renderVpn);

// ---------- настройки ----------
window.openSettings = (tab) => {
  openPop('#setPop');
  if (tab) window.setTab(tab);
  setTimeout(refreshFps, 350);
  window.onSettingsOpen && window.onSettingsOpen();
};
window.setTab = (name) => {
  document.querySelectorAll('#setNav button').forEach((b) => b.classList.toggle('on', b.dataset.t === name));
  document.querySelectorAll('#setPop .set-sec').forEach((sec) => sec.classList.toggle('on', sec.dataset.t === name));
  if (name === 'perf') setTimeout(() => { refreshFps(); window.refreshMem && window.refreshMem(); }, 200);
};
$('#setNav').addEventListener('click', (e) => { const b = e.target.closest('button'); if (b) window.setTab(b.dataset.t); });
$('#search').onchange = async (e) => { settings = await L.settings.set({ search: e.target.value }); };
$('#clearData').onclick = async () => { await L.settings.clearData(); toast('Куки и кэш очищены'); };


// ---------- Локальная защита ----------
// Известные сайты (и их поддомены) не проверяем — экономим запросы
const TRUSTED = ['google.com', 'youtube.com', 'twitch.tv', 'github.com', 'yandex.ru', 'ya.ru', 'vk.com', 'mail.ru', 'gosuslugi.ru',
  'sberbank.ru', 'tbank.ru', 'tinkoff.ru', 'alfabank.ru', 'vtb.ru', 'ozon.ru', 'wildberries.ru', 'avito.ru', 'microsoft.com', 'live.com',
  'apple.com', 'icloud.com', 'steampowered.com', 'steamcommunity.com', 'discord.com', 'telegram.org', 'reddit.com', 'x.com',
  'anthropic.com', 'claude.ai', 'epicgames.com', 'paypal.com', 'amazon.com', 'facebook.com', 'instagram.com', 'wikipedia.org'];
const guardCache = new Map(); // origin -> {verdict, reason}

function isTrusted(host) { return TRUSTED.some((d) => host === d || host.endsWith('.' + d)); }

async function guardScan(tab, force) {
  if (!settings.guard && !force) return;
  if (isInternal(tab.url) || !/^https?:/.test(tab.url)) return;
  let u; try { u = new URL(tab.url); } catch { return; }
  const origin = u.origin;
  if (guardCache.has(origin) && !force) { tab.guard = guardCache.get(origin); renderGuard(tab); return; }

  let info;
  try {
    info = await tab.wv.executeJavaScript(`(() => {
      const q = (s) => Array.from(document.querySelectorAll(s));
      const pass = q('input[type=password]').length;
      const card = q('input[autocomplete^="cc-"], input[name*="card" i], input[id*="card" i], input[placeholder*="карт" i], input[name*="cvv" i], input[name*="cvc" i]').length;
      const actions = Array.from(new Set(q('form').map(f => { try { return new URL(f.action, location.href).host; } catch { return ''; } }).filter(Boolean)));
      // текст страницы (дорогой: пересчёт раскладки всей страницы) нужен только для проверки страниц с паролем или картой
      return { pass, card, actions, title: document.title, text: (pass || card || ${force ? 'true' : 'false'}) && document.body ? document.body.innerText.slice(0, 2500) : '' };
    })()`);
  } catch { return; }
  if (!info || (!info.pass && !info.card && !force)) return;

  tab.guard = { verdict: 'checking' };
  renderGuard(tab);
  tab.guard = await guardVerdict(u, info, force);
  if (tab.guard.verdict !== 'unknown') guardCache.set(origin, tab.guard);
  renderGuard(tab);
  if (tab === active && tab.guard.verdict === 'danger') showDanger(tab.guard.reason);
  if (tab === active && tab.guard.verdict === 'caution') toast('⚠ ' + tab.guard.reason, true);
}

// вердикт для страницы с паролем или картой — одни правила для вкладок и окон входа
async function guardVerdict(u, info, force) {
  if (isTrusted(u.hostname) && !force) return { verdict: 'safe', reason: `${u.hostname} — известный сайт.` };
  if (u.protocol === 'http:' && !force) return { verdict: 'caution', reason: 'Сайт без шифрования (http) просит пароль или карту — данные могут перехватить.' };
  return localGuard(u, info);
}

// Базовая проверка без API: двойники брендов, мусорные домены, формы на чужой сайт
const BRANDS = ['steamcommunity', 'steampowered', 'steam', 'google', 'yandex', 'sberbank', 'tinkoff', 'tbank', 'gosuslugi', 'telegram',
  'discord', 'paypal', 'apple', 'icloud', 'microsoft', 'epicgames', 'twitch', 'binance', 'bybit', 'ozon', 'wildberries', 'avito',
  'alfabank', 'instagram', 'facebook', 'roblox', 'faceit', 'youtube', 'github', 'vkontakte', 'mailru', 'anthropic', 'claude'];
const BAD_TLD = ['top', 'xyz', 'click', 'icu', 'buzz', 'rest', 'cfd', 'sbs', 'cyou', 'monster', 'gq', 'tk', 'ml', 'ga', 'cf', 'shop', 'live', 'fun', 'online', 'site'];
function lev(a, b) {
  const d = Array.from({ length: a.length + 1 }, (_, i) => [i]);
  for (let j = 1; j <= b.length; j++) d[0][j] = j;
  for (let i = 1; i <= a.length; i++) for (let j = 1; j <= b.length; j++)
    d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
  return d[a.length][b.length];
}
function localGuard(u, info) {
  const host = u.hostname.toLowerCase();
  const parts = host.split('.');
  const tld = parts[parts.length - 1];
  const base = parts.length > 1 ? parts[parts.length - 2] : host;
  const tokens = host.split(/[.-]/).filter((t) => t.length >= 4);
  for (const b of BRANDS) {
    const tol = b.length >= 7 ? 2 : 1;
    for (const t of tokens) {
      if (t === b) return { verdict: 'danger', reason: `В адресе «${b}», но это не официальный сайт — так выглядят подделки.` };
      if (Math.abs(t.length - b.length) <= tol && lev(t, b) <= tol) return { verdict: 'danger', reason: `«${t}» в адресе очень похоже на «${b}» — вероятно, подделка.` };
    }
  }
  if (host.includes('xn--')) return { verdict: 'caution', reason: 'В адресе спрятаны похожие символы из других алфавитов.' };
  const foreign = (info.actions || []).filter((h) => h && h !== u.host && !h.endsWith('.' + base + '.' + tld));
  if (foreign.length) return { verdict: 'caution', reason: `Форма отправляет данные на другой сайт: ${foreign[0]}.` };
  if (BAD_TLD.includes(tld)) return { verdict: 'caution', reason: `Зона .${tld} часто используется мошенниками — проверь, тот ли это сайт.` };
  if (/бесплатн|подар|выигр|приз|код из смс|скин/i.test(info.text || '')) return { verdict: 'caution', reason: 'На странице обещают подарки или выигрыш и просят войти — частая схема угона аккаунтов.' };
  return { verdict: 'unknown', reason: 'Явных признаков обмана нет (базовая проверка без ключа API).' };
}

const GUARD_TITLE = { checking: 'Liquid проверяет сайт…', safe: 'Liquid: выглядит безопасно', caution: 'Liquid: будь осторожен', danger: 'Liquid: опасный сайт', unknown: 'Локальная защита' };
function renderGuard(tab) {
  if (tab !== active) return;
  const omni = $('#omni');
  const g = tab.guard;
  if (!g) { delete omni.dataset.guard; $('#danger').classList.remove('open'); return; }
  omni.dataset.guard = g.verdict;
  $('#shield').title = GUARD_TITLE[g.verdict] + (g.reason ? '\n' + g.reason : '');
  if (g.verdict !== 'danger') $('#danger').classList.remove('open');
}
// окна входа и оплаты: страницу разбирает основной процесс, вердикт считаем здесь теми же правилами, что для вкладок
L.site.onPopupCheck(async ({ id, url, info }) => {
  let r = { verdict: 'unknown' };
  try {
    const u = new URL(url);
    r = guardCache.get(u.origin) || await guardVerdict(u, info, false);
    if (r.verdict !== 'unknown') guardCache.set(u.origin, r);
  } catch {}
  L.site.popupResult(id, r);
});

function showDanger(reason) { $('#dangerText').textContent = reason; $('#danger').classList.add('open'); }

$('#shield').onclick = () => {
  const g = active?.guard;
  if (!g || g.verdict === 'checking') return;
  if (g.verdict === 'danger') showDanger(g.reason);
  else toast(`${GUARD_TITLE[g.verdict]}${g.reason ? '\n' + g.reason : ''}`, g.verdict === 'caution');
};
$('#dangerLeave').onclick = () => {
  $('#danger').classList.remove('open');
  if (!active) return;
  if (active.canBack) active.wv.goBack(); else quiet(active.wv.loadURL(newtabUrl()));
};
$('#dangerStay').onclick = () => $('#danger').classList.remove('open');
$('#guard').onchange = async (e) => { settings = await L.settings.set({ guard: e.target.checked }); };

// ---------- обновления ----------
// автообновление выключено — предлагаем поставить новую версию вручную
L.update.on(({ latest, current }) => {
  $('#updText').textContent = `Вышел Liquid ${latest} (у тебя ${current}). Браузер скачает установщик, закроется, обновится и откроется сам. Что нового — в CHANGELOG.`;
  $('#update').classList.add('open');
});
$('#updRun').onclick = () => { $('#update').classList.remove('open'); L.update.run(); };
$('#updLater').onclick = () => { $('#update').classList.remove('open'); L.update.later(); };


// ---------- плавность: частота монитора и реальный FPS ----------
function measureFps(ms = 1000) {
  return new Promise((res) => {
    let n = 0; const t0 = performance.now();
    const f = (t) => { n++; if (t - t0 < ms) requestAnimationFrame(f); else res(Math.round(n * 1000 / (t - t0))); };
    requestAnimationFrame(f);
  });
}
async function refreshFps() {
  const d = await L.display();
  $('#hzMon').textContent = `${d.hz} Гц`;
  $('#hzReal').textContent = '…';
  const real = await measureFps();
  const target = settings.fps === '60' ? Math.min(60, d.hz) : d.hz;
  const ok = real >= target * 0.9;
  $('#hzReal').textContent = `${Math.min(real, 999)} FPS`;
  $('#hzReal').className = 'fps-big ' + (ok ? 'good' : real < target * 0.75 ? 'bad' : '');
  let hint = '';
  if (settings.fps === '60') hint = 'Анимации ограничены 60 кадрами — меньше нагрузка на видеокарту.';
  else if (!ok && d.hz > 75) {
    hint = d.primary < d.hz
      ? 'Похоже, Windows подстраивается под основной монитор (' + d.primary + ' Гц). Сделай этот монитор основным в «Параметры → Дисплей».'
      : 'Анимации ниже частоты монитора. Проверь в Windows «Параметры → Дисплей → Частота обновления».';
  } else if (ok) hint = 'Всё отлично: анимации идут на полной частоте монитора.';
  $('#fpsHint').textContent = hint;
}
$('#fps').onchange = async (e) => {
  settings = await L.settings.set({ fps: e.target.value });
  toast('Перезапускаю браузер, чтобы применить…');
  setTimeout(() => L.relaunch(), 900);
};

// ---------- поиск по странице ----------
function openFind() {
  $('#find').classList.add('open');
  $('#findInput').focus();
  $('#findInput').select();
}
function closeFind() {
  if (!$('#find').classList.contains('open')) return;
  $('#find').classList.remove('open');
  $('#findCount').textContent = '';
  try { active?.wv.stopFindInPage('clearSelection'); } catch {}
}
function doFind(forward = true, findNext = true) {
  const q = $('#findInput').value;
  if (!q) { try { active.wv.stopFindInPage('clearSelection'); } catch {} $('#findCount').textContent = ''; return; }
  active?.wv.findInPage(q, { forward, findNext });
}
$('#findInput').addEventListener('input', () => doFind(true, false));
$('#findInput').addEventListener('keydown', (e) => {
  if (e.key === 'Enter') doFind(!e.shiftKey, true);
  if (e.key === 'Escape') closeFind();
});
$('#findNext').onclick = () => doFind(true);
$('#findPrev').onclick = () => doFind(false);
$('#findClose').onclick = closeFind;

// ---------- события из main ----------
L.tabs.onOpen(({ url, background, replace }) => {
  if (replace && active && isInternal(active.url)) { navigate(url); return; }
  createTab(url, { background, after: active });
});
L.tabs.onSearch(({ q }) => createTab((SEARCH[settings.search] || SEARCH.google) + encodeURIComponent(q)));
L.onToast(({ text, error }) => toast(text, error));
// всплывающее окно без нажатия заблокировано — можно разрешить для сайта
L.onPopupBlocked(({ site, url }) => toast('Заблокировано всплывающее окно', false, site ? { label: `Разрешать на ${site}`, run: async () => { await L.popupAllow(site); if (url) createTab(url); toast(`Всплывающие окна на ${site} разрешены. Отменить: Настройки → Защита`); } } : null));
L.win.onState((s) => { if ('full' in s) document.body.classList.toggle('fs', s.full); });

L.onShortcut(({ key, shift }) => {
  switch (key) {
    case 't': shift ? reopenClosed() : createTab(); break;
    case 'n': createTab(); break; // Ctrl+Shift+N (инкогнито) основной процесс обрабатывает сам
    case 'h': case 'y': window.openLibrary && window.openLibrary('history'); break;
    case 'b': if (shift) window.openLibrary && window.openLibrary('bookmarks'); break;
    case 'd': window.toggleBookmark && window.toggleBookmark(); break;
    case 'pip': window.togglePip && window.togglePip(); break;
    case 'w': if (active) closeTab(active); break;
    case 'l': $('#url').focus(); break;
    case 'k': window.openPalette ? window.openPalette() : $('#url').focus(); break;
    case 'r': active?.wv.reload(); break;
    case 'f': openFind(); break;
    case 'tab': { // листаем вкладки текущего пространства
      const list = window.visibleTabs ? window.visibleTabs() : tabs;
      if (list.length < 2) break;
      const i = list.indexOf(active);
      activate(list[(i + (shift ? -1 : 1) + list.length) % list.length]);
      break;
    }
    case 'back': active?.canBack && active.wv.goBack(); break;
    case 'forward': active?.canFwd && active.wv.goForward(); break;
    case '=': case '+': zoom(0.5); break;
    case '-': zoom(-0.5); break;
    case '0': active?.wv.setZoomLevel(0); toast('Масштаб 100%'); break;
    case 'i': if (active?.wcId) L.devtools(active.wcId); break;
    case 'escape': closePops(); closeFind(); window.hideSuggest && window.hideSuggest(); break;
  }
});
function zoom(d) {
  if (!active) return;
  const z = Math.max(-3, Math.min(4, active.wv.getZoomLevel() + d));
  active.wv.setZoomLevel(z);
  toast(`Масштаб ${Math.round(Math.pow(1.2, z) * 100)}%`);
}

// ---------- старт ----------
window.addEventListener('DOMContentLoaded', async function init() {
  // окно уже нарисовано; фоновые шаги запуска (расширения и т.п.) ждём только перед заполнением вкладок
  try { await Promise.race([L.boot(), new Promise((r) => setTimeout(r, 4000))]); } catch {}
  settings = await L.settings.get();
  $('#search').value = settings.search;
  $('#vpnAuto').checked = settings.vpnAuto;
  $('#guard').checked = settings.guard;
  $('#fps').value = settings.fps || 'auto';
  renderVpn(await L.vpn.state());
  window.featuresInit && window.featuresInit();
  window.features2Init && window.features2Init();
  window.features3Init && window.features3Init();
  // «Включать VPN при запуске»: ждём прокси, чтобы вкладки не успели открыться напрямую
  if (settings.vpnAuto) { try { renderVpn(await L.vpn.startup()); } catch {} }
  if (L.openUrl) createTab(L.openUrl); // окно для вытянутой вкладки
  else if (extraWin || !restoreSession()) createTab();
});
