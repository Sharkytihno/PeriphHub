// Écrans : défauts déjà rencontrés, pour qu'ils ne reviennent pas.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';

const read = p => fs.readFileSync(p, 'utf8').replace(/\r\n/g, '\n');

test('DPI : une souris sans pas connu n’affiche pas « par pas de 0 »', () => {
  const line = read('ui/js/drivers/core.js').split('\n').find(l => l.startsWith('const dpiRange'));
  const dpiRange = vm.runInNewContext(line + '; dpiRange');
  assert.equal(dpiRange({ min: 100, max: 3200, step: 0 }), 'De 100 à 3200 DPI.');
  assert.equal(dpiRange({ min: 100, max: 3200, step: 50 }), 'De 100 à 3200 DPI, par pas de 50.');
});

test('Accessibilité : un titre principal, et des couleurs lisibles en thème clair (contraste 4,5:1)', () => {
  assert.equal((read('ui/index.html').match(/<h1\b/g) || []).length, 1);
  const light = read('ui/style.css').split(':root[data-theme=light] {')[1].split('}')[0];
  const color = n => new RegExp(`--${n}: (#[0-9a-f]{6})`).exec(light)[1];
  const lum = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map(c => c <= .03928 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4).reduce((a, c, i) => a + c * [.2126, .7152, .0722][i], 0);
  for (const n of ['cost', 'ok', 'accent']) assert.ok(1.05 / (lum(color(n)) + .05) >= 4.5, `--${n} trop clair sur blanc`);
});

test('Catalogue : les appareils des testeurs sont reconnus sans être annoncés réglables', () => {
  const list = JSON.parse(read('data/devices.json'));
  // Lu aussi par le programme (vendors.rs) : un champ vide (null) y arrête l'analyse du PC au lancement
  for (const d of list) for (const [k, v] of Object.entries(d)) assert.ok(k === 'missing' ? Array.isArray(v) : typeof v === 'string', `${d.vid}:${d.pid} ${k}`);
  for (const [vid, pid, kind] of [['258A', '0222', 'clavier'], ['03F0', '0B92', 'casque'], ['1B1C', '1B40', 'clavier']]) {
    const d = list.filter(x => x.vid === vid && x.pid === pid && x.kind === kind);
    assert.equal(d.length, 1, `${vid}:${pid}`);
    assert.equal(d[0].status, 'known');
    assert.ok(!d[0].plugin);
  }
});

test('Accueil : pas d’échec affiché tant qu’un autre pilote est à l’essai', () => {
  const line = read('ui/js/shell.js').split('\n').find(l => l.startsWith('const lastDeviceError'));
  const drvTrying = new Set(['046D:C547']), drvErrors = new Map([['046D:C547', ['openmouse : aucune réponse']]]);
  const last = vm.runInNewContext(line + '; lastDeviceError', { drvTrying, drvErrors, deviceId: d => d.id });
  assert.equal(last({ id: '046D:C547' }), undefined);
  drvTrying.clear();
  assert.equal(last({ id: '046D:C547' }), 'openmouse : aucune réponse');
  const loop = read('ui/js/drivers/core.js');
  assert.ok(loop.indexOf('drvTrying.add(id)') < loop.indexOf('await drv.connect(') && loop.indexOf('await drv.connect(') < loop.indexOf('drvTrying.delete(id)'));
});

test('Accueil : « Connexion en cours » s’arrête quand aucun pilote ne répond', () => {
  const src = read('ui/js/shell.js');
  const code = src.slice(src.indexOf('const joinSince'), src.indexOf('\n}', src.indexOf('function joiningDriver')) + 2);
  const drvTrying = new Set();
  const joining = vm.runInNewContext(code + '; joiningDriver', { drvTrying, deviceId: d => d.id, awaitingDriver: () => true, lastDeviceError: d => d.error });
  assert.equal(joining({ id: 'A' }, 1000), true);
  assert.equal(joining({ id: 'A', error: 'aucune réponse' }, 2000), false);
  assert.equal(joining({ id: 'A' }, 30000), false);
  drvTrying.add('A');
  assert.equal(joining({ id: 'A' }, 30000), true);
});

test('Mise à jour : la fenêtre attend qu’une autre se ferme, et la pastille rouge est sur « Accueil »', () => {
  const src = read('ui/js/shell.js');
  const code = src.slice(src.indexOf('function updAsk('), src.indexOf('\n}', src.indexOf('function updAsk(')) + 2);
  const later = [], ctx = {
    upd: { available: true, version: '2.0.0' }, updDlg: null, updAskedAt: 0, updAskedFor: null, updWait: 0, shown: 0, busy: true, Date,
    clearTimeout: () => {}, setTimeout: f => later.push(f), updDialog: () => { ctx.shown++; },
    document: { hidden: false, querySelector: () => ctx.busy },
  };
  vm.runInNewContext(code, ctx);
  ctx.updAsk();
  assert.deepEqual([ctx.shown, later.length], [0, 1], 'une autre fenêtre est ouverte : nouvel essai prévu');
  ctx.busy = false;
  later[0]();
  assert.equal(ctx.shown, 1);
  ctx.updAsk();
  ctx.updAsk(false, true);
  assert.equal(ctx.shown, 1, 'pas deux fois en 10 minutes');
  ctx.updAskedAt -= 11 * 60000;
  ctx.updAsk();
  assert.equal(ctx.shown, 1, '« Plus tard » : la vérification régulière ne la remontre pas');
  ctx.updAsk(false, true);
  assert.equal(ctx.shown, 2, 'PeriphHub rouvert : proposée de nouveau');
  ctx.upd.version = '2.0.1';
  ctx.updAsk();
  assert.equal(ctx.shown, 3, 'version encore plus récente : tout de suite');
  assert.match(read('ui/index.html'), /data-tab="home">[\s\S]*?id="homeBadge"[^>]*hidden>1<\/span>\s*<\/button>/);
});

test('Ambiances : mêmes noms partout, textes et boutons lisibles (contraste 4,5:1) en sombre comme en clair', () => {
  const base = read('ui/style.css'), glass = read('ui/glass.css');
  const names = JSON.parse(/AMBIANCES = (\[.*?\])/.exec(read('ui/js/theme.js'))[1].replace(/'/g, '"'));
  const shown = /const AMBIANCE_NAMES = ([\s\S]*?\]\]);/.exec(read('ui/js/shell.js'))[1];
  assert.deepEqual([...vm.runInNewContext(shown)].map(a => a[0]), names);
  // Variables d'un bloc CSS, puis cascade : style.css, glass.css, ambiance, thème clair, ambiance claire
  const vars = (css, sel) => Object.fromEntries(css.split('\n' + sel + ' {').slice(1)
    .flatMap(b => [...b.split('}')[0].matchAll(/--([a-z0-9]+): (#[0-9a-f]{6})\b/g)].map(m => [m[1], m[2]])));
  const lum = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255)
    .map(c => c <= .03928 ? c / 12.92 : ((c + .055) / 1.055) ** 2.4).reduce((a, c, i) => a + c * [.2126, .7152, .0722][i], 0);
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m); return (x + .05) / (y + .05); };
  for (const light of [false, true]) for (const n of names) {
    const amb = `[data-ambience=${n}]`, th = ':root[data-theme=light]';
    if (n !== names[0]) assert.ok(glass.includes(`:root${amb} {`) && glass.includes(`${th}${amb} {`), `ambiance ${n} absente de glass.css`);
    const v = { ...vars(base, ':root'), ...vars(glass, ':root'), ...vars(glass, `:root${amb}`),
      ...(light ? { ...vars(base, th), ...vars(glass, th), ...vars(glass, th + amb) } : {}) };
    for (const [text, bg] of [['fg', 'base'], ['muted', 'base'], ['faint', 'base'], ['accentfg', 'base'], ['fg', 'aurbg'], ['muted', 'solid'], ['ink', 'g1'], ['ink', 'g2']])
      assert.ok(ratio(v[text], v[bg]) >= 4.5, `${n} ${light ? 'clair' : 'sombre'} : --${text} sur --${bg} = ${ratio(v[text], v[bg]).toFixed(2)}`);
  }
});

test('Ventilateurs : le profil global affiché est celui que suivent vraiment les ventilateurs', () => {
  const ctx = { console };
  vm.runInNewContext(read('ui/js/fancontrol.js') + `
    ;sensMain = () => null; sensName = s => s.n; sensIgpu = () => false; SENS_KIND = {};
    globalThis.api = { presets: FC_PRESETS, outs: fcOutputs, points: fcPoints, active: fcGlobalActive, min: fcMin, guard: fcGuard,
      gpu: g => { gpuFanLast = g; }, want: w => { fcGlobalWant = w; } };`, ctx);
  const { api } = ctx;
  const ctl = (i, n) => [{ k: 'Fan', i, n, v: 900 }, { k: 'Control', i, n, id: 'c' + i, v: 40, ctl: { n } }];
  const v = { hw: [{ k: 'SuperIO', n: 'NCT', s: [...ctl(1, 'CPU Fan'), ...ctl(2, 'System Fan #1')] }], fan: { minCpu: 30, cfg: [] } };
  const gpu = cfg => api.gpu({ available: true, name: 'RX', rpm: 0, speedRange: { min: 15, max: 100 }, tempRange: { min: 25, max: 100 }, states: Array(5).fill({ t: 1, p: 1 }), cfg });
  gpu({ mode: 'auto' });
  assert.equal(api.active(v), 'auto');
  for (const pr of api.presets) {
    v.fan.cfg = api.outs(v).filter(o => !o.adlx).map(o => { const q = api.points(o, pr.pts); return { id: o.id, mode: 'curve', t: q.t, p: q.p.map(p => Math.max(api.min(v, o), p)) }; });
    assert.equal(api.active(v), null, 'la carte graphique ne suit pas encore ce profil');
    const q = api.points(api.outs(v).find(o => o.adlx), pr.pts);
    gpu({ mode: 'curve', t: q.t, p: q.p });
    assert.equal(api.active(v), pr.name);
    gpu({ mode: 'auto' });
  }
  v.fan.cfg[1] = { id: 'c2', mode: 'fixed', pct: 60 };
  assert.equal(api.active(v), null, 'réglages différents : personnalisé');
  api.want('Silencieux');
  assert.equal(api.active(v), 'Silencieux', 'profil demandé montré pendant son application');
  // Portable ASUS : les garde-fous du service ne font pas perdre le profil
  assert.deepEqual([...api.guard({ asus: true }, [70, 80, 90], [10, 20, 30])], [10, 50, 80]);
});

test('Optimisation : le réglage actif est celui relu sur la carte, pas le dernier enregistré', () => {
  const src = read('ui/js/tune.js');
  const i = src.indexOf('function tuneActivePreset(');
  const active = vm.runInNewContext(src.slice(i, src.indexOf('\n}', i) + 2) + ';tuneActivePreset', {});
  const p = (label, mv, w) => ({ label, amd_target: { voltage_offset_mv: mv, power_limit_pct: w }, nvidia_target: { power_limit_pct: 100 + w } });
  const list = [p('Silence', -40, -20), p('Équilibré', -60, -15)];
  assert.equal(active({ amd_current: { voltage_offset_mv: -60, power_limit_pct: -15 } }, list, 'Silence').label, 'Équilibré');
  assert.equal(active({ amd_current: { voltage_offset_mv: 0, power_limit_pct: 0 } }, list, 'Équilibré'), null, 'perdu au redémarrage');
  assert.equal(active({ nvidia_current: { power_limit_pct: 80 } }, list, '').label, 'Silence');
  assert.equal(active({}, list, 'Équilibré').label, 'Équilibré', 'carte sans relecture : nom enregistré');
});

test('Choix actif : même couleur partout, y compris les boutons isolés', () => {
  assert.match(read('ui/glass.css'), /button\.ghost\.on[^{]*\{[^}]*background: var\(--btn\)[^}]*color: var\(--btnfg\)/);
  for (const f of ['devices.js', 'drivers/openrgb.js', 'drivers/steelseries-apex.js']) assert.match(read('ui/js/' + f), /\bchoice\(/);
});

test('Réglages visuels : DPI en proportion, durées rangées, actif annoncé', () => {
  const src = read('ui/js/controls.js');
  const el = (tag, props = {}, ...kids) => ({ tag, props, kids: kids.flat(9).filter(k => k != null), style: {} });
  const picked = [];
  const { dpiPct, dpiAt, track, bars, dpiTanks } = vm.runInNewContext(src + '; ({ dpiPct, dpiAt, track, bars, dpiTanks })', { document: {}, h: el });
  // Doubler le DPI fait toujours monter le niveau d'autant ; l'aller-retour redonne la même valeur
  assert.ok(Math.abs((dpiPct(800, 200, 12800) - dpiPct(400, 200, 12800)) - (dpiPct(6400, 200, 12800) - dpiPct(3200, 200, 12800))) < 1e-9);
  for (const v of [200, 400, 800, 1600, 3200, 12800]) assert.equal(dpiAt(dpiPct(v, 200, 12800), 200, 12800, 50), v);
  // « Jamais » (0) est la plus longue durée : au bout ; un seul choix actif, et cliquer dessus n'envoie rien
  const t = track([{ v: 0, label: 'Jamais' }, { v: 15, label: '15 min' }, { v: 30, label: '30 min' }], 15, v => picked.push(v));
  assert.deepEqual(t.kids.map(k => k.kids[1].kids[0]), ['15 min', '30 min', 'Jamais']);
  assert.deepEqual(t.kids.map(k => k.props['aria-pressed']), ['true', 'false', 'false']);
  t.kids[0].props.onclick(); t.kids[2].props.onclick();
  assert.deepEqual(picked, [0]);
  assert.equal(bars([{ v: 125, label: '125 Hz' }, { v: 1000, label: '1000 Hz' }], 1000, () => {}, String).kids[0].props.class, 'lit');
  // Une valeur tapée hors limites est ramenée dans la plage de la souris
  const set = [];
  const box = dpiTanks([400, 800], 1, { onPick: () => {}, onSet: (i, v) => set.push([i, v]), onCount: () => {} });
  const input = box.kids[0].kids[0].kids.find(k => k.tag === 'input');
  input.props.onchange({ target: { value: '999999' } }); input.props.onchange({ target: { value: '' } });
  assert.deepEqual(JSON.parse(JSON.stringify(set)), [[0, 30000], [0, 400]]);
});

test('Logo : la barre des tâches et le menu Démarrer sont prévenus au lancement', () => {
  assert.match(read('src-tauri/src/main.rs'), /background::refresh_shell_icon/);
  assert.match(read('src-tauri/src/background.rs'), /SHCNE_UPDATEITEM[\s\S]*User Pinned/);
});

test('Fenêtre : ses trois boutons existent et ont les droits nécessaires', () => {
  const html = read('ui/index.html'), caps = read('src-tauri/capabilities/default.json');
  for (const id of ['winMin', 'winMax', 'winClose']) assert.match(html, new RegExp(`<button id="${id}"[^>]*aria-label=`));
  for (const p of ['start-dragging', 'minimize', 'toggle-maximize', 'close']) assert.ok(caps.includes('core:window:allow-' + p), p);
  assert.equal(JSON.parse(read('src-tauri/tauri.conf.json')).app.windows[0].decorations, false);
});

test('Programmes : la page n’envoie que des identifiants et chaque commande existe', () => {
  const js = read('ui/js/programs.js'), rs = read('src-tauri/src/uninstall.rs'), main = read('src-tauri/src/main.rs');
  const cmds = new Set([...js.matchAll(/nativeInvoke\('(\w+)'/g)].map(m => m[1]));
  assert.ok(cmds.size >= 9);
  for (const c of cmds) { assert.match(rs, new RegExp(`pub (async )?fn ${c}\\(`)); assert.ok(main.includes('uninstall::' + c), c); }
  assert.doesNotMatch(js, /nativeInvoke\('\w+', \{[^}]*(path|key|location)/);
});

test('Éclairage Gigabyte : couleurs fidèles, rythme coupé, « Tout » règle toute la puce, envois jamais mélangés', async () => {
  const sent = [];
  const dev = { sendFeatureReport: async (id, b) => { await new Promise(r => setTimeout(r, Math.random() * 3)); sent.push([...b]); } };
  const js = read('ui/js/devices.js'), part = js.slice(js.indexOf('async function rgbApply'), js.indexOf('// Prises en langage courant'));
  const ctx = vm.createContext({ setTimeout, clearTimeout, console, setStatus: () => {}, localStorage: { setItem() {} }, dev });
  vm.runInContext(read('ui/js/protocols/fusion2.js') + '; var rgbZones = {}, rgb = new GigabyteRgb(dev);' + part + '; globalThis.api = { rgbSet, ledLinear };', ctx);
  const { rgbSet, ledLinear } = ctx.api;
  // Extrêmes inchangés ; teintes moyennes assombries comme le fait un écran
  for (const c of [0xffffff, 0x000000, 0xff0000, 0x0000ff]) assert.equal(ledLinear('#' + c.toString(16).padStart(6, '0')), c);
  assert.equal(ledLinear('#ff2a2a'), 0xff0505);
  assert.equal(ledLinear('#ff7a00') >> 8 & 255, 50);
  const p = rgbSet([5, 6, 4], { effect: 1, color: '#ff2a2a' }, true);
  await Promise.all([p, rgbSet([6], { color: '#0000ff' }, true)]);
  const cmds = sent.map(b => b[0]);
  assert.deepEqual(cmds, [0x31, 0x32, 0x25, 0x26, 0x24, 0x20, 0x21, 0x22, 0x23, 0x27, 0x28, 0x31, 0x32, 0x26, 0x28]);
  assert.deepEqual(sent[2].slice(13, 16), [5, 5, 255]);
  assert.deepEqual(sent[13].slice(13, 16), [255, 0, 0]);
});
