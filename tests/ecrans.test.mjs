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
    upd: { available: true }, updDlg: null, updAskedAt: 0, updWait: 0, shown: 0, busy: true, Date,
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
  assert.equal(ctx.shown, 1, 'pas deux fois en 10 minutes');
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
