const fs = require('node:fs'), path = require('node:path');
const { chromium } = require('playwright');
const assert = require('node:assert/strict');
const read = file => fs.readFileSync(path.join(__dirname, '..', file), 'utf8');
const src = read('webview-preload.js');
const section = src.slice(src.indexOf('const SR_VS = `'), src.indexOf('// ---------- 7в.'));
(async () => {
  const browser = await chromium.launch({ channel: process.env.TEST_CHANNEL || undefined,
    args: ['--use-gl=angle', '--use-angle=swiftshader', '--enable-unsafe-swiftshader'] });
  try {
    const page = await browser.newPage();
    page.on('console', m => console.log(m.text()));
    page.on('pageerror', console.error);
    await page.evaluate(shader => { window.model = { shader }; }, read('main/rtx/Anime4K_Upscale_CNN_x2_S.glsl'));
    await page.addScriptTag({ content: 'const vt = {}, ipcRenderer = { invoke: async (_, name) => name === "anime4k" ? window.model : null };\n' + section });
    await page.addScriptTag({ content: src.slice(src.indexOf('const FG_LUMA ='), src.indexOf('// Следит, успевает ли видеокарта')) +
      '\nconst lp = {}; vt.graphs = new WeakMap();\n' + src.slice(src.indexOf('function lpReleaseAudio('), src.indexOf('function lpResetTiming(')) });
    const check = await page.evaluate(async () => {
      // Проверяем импульс для звукового тракта с точностью до одного отсчёта.
      const ctx = new OfflineAudioContext(1, 12000, 48000), gain = ctx.createGain();
      const v = { volume: 1 }, g = { ctx, gain };
      vt.graphs.set(v, g); gain.connect(ctx.destination);
      const pulse = ctx.createBufferSource();
      pulse.buffer = ctx.createBuffer(1, 1, 48000); pulse.buffer.getChannelData(0)[0] = 1;
      pulse.connect(gain); pulse.start(0);
      const suspended = ctx.suspend(0);
      const render = ctx.startRendering();
      await suspended;
      // Оффлайн-контекст приостановлен. Используем тот же узел задержки, что и при воспроизведении.
      g.ctx = { state: 'running', baseLatency: 0, destination: ctx.destination, createDelay: n => ctx.createDelay(n) };
      if (!lpAudioDelay(v, 0.1)) throw Error('audio not connected');
      await ctx.resume();
      const peak = (await render).getChannelData(0).findIndex(x => x > 0.5);
      lpReleaseAudio(v);
      const E = new RtxEngine(document.createElement('canvas')), gl = E.gl;
      E.size(96, 64);
      const fg = new FrameGen(E);
      for (let i=0; !fg.ready(); i++) {
        if (i > 100) throw Error('frame shaders failed');
        await new Promise(resolve => setTimeout(resolve, 20));
      }
      fg.configure(0.1); fg.ensureOut(96,64); fg.rate=1;
      const frame = document.createElement('canvas'); frame.width=96; frame.height=64;
      const c = frame.getContext('2d');
      const push = i => {
        c.fillStyle = i === 6 ? '#fff' : '#111'; c.fillRect(0,0,96,64);
        c.fillStyle = '#ddd'; c.fillRect(12+i*3,20,20,20);
        E.upload(frame,96,64);
        const r = fg.push(96,64,i/25,i*40,true);
        if (!(r === 'wait' ? fg.resolve(true) : r)) throw Error('unexpected duplicate');
        E.outFb = fg.fbFor(true); E.draw(null,96,64,[0,0,1,1],'off',false,0,'video'); E.outFb = null;
        fg.commit(); fg.fresh = true;
        fg.present(i*40,false,i*40,i/25);
      };
      for(let i=0; i<6; i++) push(i);
      const middle = fg.pairAt(0.14);
      const future = !!middle.next, slots = fg.history.length;
      push(6);
      const cut = fg.history.at(-1).field === null;
      const pixels = new Uint8Array(4);
      fg.present(350,false,350,0.35);
      gl.readPixels(5,5,1,1,gl.RGBA,gl.UNSIGNED_BYTE,pixels);
      const error = gl.getError();
      E.destroy();
      return { peak, future, slots, cut, error, white: pixels[0], released: !g.fgDelay };
    });
    console.log(check);
    assert.ok(Math.abs(check.peak - 4800) <= 1 && check.released);
    assert.ok(check.future && check.cut && check.slots === 4 && check.white > 240 && !check.error);
    const result = await page.evaluate(async () => {
      const E = new RtxEngine(document.createElement('canvas')), gl = E.gl;
      const frame = document.createElement('canvas'), ctx = frame.getContext('2d');
      const results = [];
      for (const [w, h] of [[127, 71], [160, 90], [127, 71]]) {
        frame.width = w; frame.height = h;
        ctx.fillStyle = '#303050'; ctx.fillRect(0, 0, w, h);
        ctx.fillStyle = '#f0d090'; ctx.beginPath(); ctx.arc(w/2, h/2, h/3, 0, Math.PI*2); ctx.fill();
        E.size(w*2, h*2);
        E.force = 'anime4k';
        const draw = () => E.draw(frame, w, h, [0,0,1,1], 'mid', false, 0, 'anime');
        for (let i=0; draw() !== 'anime4k'; i++) {
          if (i > 200 || E.forceMissing) throw Error('Anime4K shader failed');
          await new Promise(resolve => setTimeout(resolve, 20));
        }
        const res = new Float32Array(w*h*4);
        gl.bindFramebuffer(gl.FRAMEBUFFER, E.nb.fbRes);
        gl.readPixels(0,0,w,h,gl.RGBA,gl.FLOAT,res);
        const amplitude = res.reduce((a,v) => Math.max(a, Math.abs(v)), 0);
        const used = E.used;
        E.force = 'fsr';
        results.push({ used, amplitude, fallback: draw(), error: gl.getError() });
      }
      // Настоящие WebGL-буферы Liquid Player, без изменения размера экрана.
      E.player = true;
      E.force = 'anime4k';
      E.size(320, 180);
      frame.width = 160; frame.height = 90;
      for (const [mode, width, height] of [['mid', 2560, 1440], ['max', 3840, 2160], ['off', 320, 180]]) {
        const used = E.draw(frame, 160, 90, [0,0,1,1], mode, false, 0, 'anime');
        gl.bindFramebuffer(gl.FRAMEBUFFER, E.fb);
        if (E.mw !== width || E.mh !== height || E.ow !== 320 || E.oh !== 180 ||
            used !== (mode === 'off' ? 'off' : 'anime4k') || gl.checkFramebufferStatus(gl.FRAMEBUFFER) !== gl.FRAMEBUFFER_COMPLETE || gl.getError()) {
          throw Error('Incorrect processing resolution: ' + mode + ' ' + E.mw + 'x' + E.mh);
        }
      }
      E.destroy();
      return results;
    });
    console.log(result);
    for (const r of result) {
      assert.equal(r.error, 0);
      assert.equal(r.used, 'anime4k');
      assert.equal(r.fallback, 'fsr');
      assert.ok(r.amplitude > 0.001 && r.amplitude < 1);
    }
  } finally { await browser.close(); }
})().catch(err => { console.error(err); process.exitCode = 1; });
