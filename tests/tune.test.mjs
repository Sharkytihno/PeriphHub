// Tests unitaires de l'interface Optimisation (ui/js/tune.js) :
// disclaimer légal versionné, non-destruction DOM en polling live, bornes dures CPU, C2 sans bios_default client,
// alerte Watchdog, confirmation 15 s Hz, persistance opt-in (I13).
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
import path from 'node:path';

function createMiniDom() {
  const byId = new Map();
  function makeEl(tag, props = {}, children = []) {
    const el = {
      tagName: tag.toUpperCase(),
      id: props.id || '',
      className: props.class || '',
      textContent: '',
      children: [],
      hidden: false,
      disabled: !!props.disabled,
      checked: !!props.checked,
      value: props.value ?? '',
      style: '',
      classList: {
        set: new Set((props.class || '').split(/\s+/).filter(Boolean)),
        add(c) { this.set.add(c); },
        remove(c) { this.set.delete(c); },
        contains(c) { return this.set.has(c); },
      },
      append(...items) {
        for (const it of items.flat()) {
          if (it == null || it === false) continue;
          if (typeof it === 'string') {
            this.textContent += it;
          } else {
            this.children.push(it);
          }
        }
      },
      querySelector() { return null; },
      ...props,
    };
    if (el.id) byId.set(el.id, el);
    el.append(...children);
    return el;
  }
  const h = (tag, props = {}, ...children) => makeEl(tag, props, children);
  for (const id of ['tune', 'tuneBody', 'tuneAlerts', 'tuneStatus', 'tuneBadge', 'tuneRefresh', 'tuneRollback']) {
    makeEl('div', { id });
  }
  return { byId, h, $: id => byId.get(id) || null };
}

function loadTuneEnv(invokeImpl, extra = {}) {
  const { h, $ } = createMiniDom();
  const toasts = [], timers = [];
  const ctx = {
    h,
    $,
    document: { querySelector: () => null },
    setStatus: () => {},
    toast: (msg, kind = 'ok') => toasts.push({ msg, kind }),
    LANG: 'fr',
    nativeInvoke: invokeImpl,
    setInterval: fn => { timers.push(fn); return 42; },
    clearInterval: () => {},
    console,
    Math,
    Number,
    String,
    Array,
    Promise,
    Error,
    ...extra,
  };
  ctx.globalThis = ctx;
  const code = fs.readFileSync(path.resolve('ui/js/tune.js'), 'utf8');
  vm.runInNewContext(code, ctx, { filename: 'ui/js/tune.js' });
  vm.runInContext(fs.readFileSync(path.resolve('ui/js/tune-modes.js'), 'utf8') + '\nglobalThis.__modes = { PC_MODES, modeParts, modeActive, modeApply, boostAuto, tuneBoost };', ctx, { filename: 'ui/js/tune-modes.js' });
  return { api: ctx.__tuneTest, $, toasts, timers, ctx };
}

function collectText(el) {
  if (!el) return '';
  return (el.textContent || '') + ' ' + (el.children || []).map(collectText).join(' ');
}

function findButtons(el, out = []) {
  if (!el) return out;
  if (el.tagName === 'BUTTON') out.push(el);
  for (const c of el.children || []) findButtons(c, out);
  return out;
}

test('Optimisation : bornes dures CPU AMD refusent toute valeur positive et persistance GPU est opt-in', () => {
  const { api } = loadTuneEnv(async () => ({}));
  assert.equal(api.tuneClampAmdCo(15), 0);
  assert.equal(api.tuneClampAmdCo(1), 0);
  assert.equal(api.tuneClampAmdCo(-27), -27);
  assert.equal(api.tuneClampAmdCo(-99), -50);
  assert.equal(api.tuneUi.persistGpu, false, 'la persistance GPU au boot doit être décochée par défaut (I13)');
});

test('Optimisation : Palier 2 verrouillé si disclaimer non accepté ou version expirée', async () => {
  const { api, $ } = loadTuneEnv(async cmd => {
    if (cmd === 'tune_info') {
      return {
        privileged_ready: false,
        state: { disclaimer: { tier2_gpu_accepted: true, tier2_version: 1, tier3_expert_accepted: false }, alert_banner: null },
        notices: {
          tier2: { version: 2, title: 'Avertissement GPU', summary: 'Garantie', clauses: ['Clause 1'], checkbox_label: 'J’accepte' },
          tier3: { version: 2, title: 'Avertissement Expert', summary: 'CPU', clauses: ['Clause 2'], checkbox_label: 'J’accepte' },
        },
      };
    }
    if (cmd === 'tune_diag') {
      return { report: { score: 90, summary: 'OK', findings: [], free_gains_count: 0, warnings_count: 0 }, input: {}, gpus: [], cpu: {}, gpu_presets: [] };
    }
    return null;
  });

  await api.tuneLoadAll(false);
  assert.equal(api.tuneIsTier2Accepted(), false, 'version 1 doit être rejetée quand la notice est en version 2');
  api.tuneUi.tier = 2;
  api.renderTune();

  const text = collectText($('tuneBody'));
  assert.match(text, /Avertissement GPU/);
  const btns = findButtons($('tuneBody'));
  const acceptBtn = btns.find(b => collectText(b).includes('Accepter et débloquer le Palier 2'));
  assert.ok(acceptBtn, 'bouton d’acceptation présent');
  assert.equal(acceptBtn.disabled, true, 'bouton désactivé tant que la case n’est pas cochée');
});

test('Optimisation : updateTuneLive met à jour les métriques sans détruire les cases/curseurs du DOM', async () => {
  const { api, $ } = loadTuneEnv(async cmd => {
    if (cmd === 'tune_info') {
      return {
        privileged_ready: true,
        state: { disclaimer: { tier2_gpu_accepted: true, tier2_version: 2 }, alert_banner: null },
        notices: { tier2: { version: 2 }, tier3: { version: 2 } },
      };
    }
    if (cmd === 'tune_diag') {
      return {
        report: { score: 95, summary: 'OK', findings: [], free_gains_count: 0, warnings_count: 0 },
        input: {},
        gpus: [{ vendor: 'amd', name: 'Test Radeon GPU', driver_version: '32.0', total_vram_mb: 16384, tuning_supported: true }],
        cpu: {},
        gpu_presets: [],
      };
    }
    return null;
  });

  await api.tuneLoadAll(false);
  api.tuneUi.tier = 2;
  api.renderTune();
  const initialChildrenRef = $('tuneBody').children[1];
  api.tuneUi.metrics = { usage_pct: 99, gpu_clock_mhz: 2800, temp_edge_c: 55, temp_hotspot_c: 72, power_w: 258 };
  api.updateTuneLive();

  assert.equal($('tuneBody').children[1], initialChildrenRef, 'le DOM parent ne doit pas être détruit par le polling live');
  assert.match(collectText($('tuneLiveMetrics')), /258 W/);
  assert.match(collectText($('tuneLiveMetrics')), /72 °C/);
});

test('Optimisation : tuneApplyAmdCo n’envoie jamais bios_default depuis le client (C2)', async () => {
  const calls = [];
  const { api } = loadTuneEnv(async (cmd, args) => {
    calls.push({ cmd, args });
    if (cmd === 'tune_info') return { privileged_ready: true, state: { disclaimer: {} }, notices: { tier2: { version: 2 }, tier3: { version: 2 } } };
    if (cmd === 'tune_diag') return { report: { score: 100, summary: 'OK', findings: [] }, input: {}, gpus: [], cpu: {}, gpu_presets: [] };
    return { ok: true, message: 'OK' };
  });

  api.tuneUi.amdCoAll = -20;
  await api.tuneApplyAmdCo(8);
  const cpuCall = calls.find(c => c.cmd === 'tune_apply_cpu');
  assert.ok(cpuCall);
  assert.equal(cpuCall.args.target.bios_default, undefined, 'bios_default ne doit jamais provenir du client');
  assert.deepEqual(cpuCall.args.target.target.per_core, Array(8).fill(-20));
});

test('Optimisation : bandeau Watchdog affiché + badge ! quand un profil est désactivé', async () => {
  const { api, $ } = loadTuneEnv(async cmd => {
    if (cmd === 'tune_info') {
      return {
        privileged_ready: true,
        state: {
          disclaimer: { tier2_gpu_accepted: true, tier2_version: 2, tier3_expert_accepted: false },
          alert_banner: { at: '2026-12-03T12:00:00Z', scope: 'gpu', reason: 'pilote GPU changé' },
        },
        notices: { tier2: { version: 2 }, tier3: { version: 2 } },
      };
    }
    if (cmd === 'tune_diag') {
      return { report: { score: 85, summary: 'OK', findings: [], free_gains_count: 0, warnings_count: 0 }, input: {}, gpus: [], cpu: {}, gpu_presets: [] };
    }
    return null;
  });

  await api.tuneLoadAll(false);
  assert.equal($('tuneBadge').hidden, false);
  assert.equal($('tuneBadge').textContent, '!');
  const alertText = collectText($('tuneAlerts'));
  assert.match(alertText, /Réglage retiré par sécurité \(carte graphique\)/);
  assert.match(alertText, /pilote GPU changé/);
});

test('Optimisation : annulation confirmation 15 s fréquence écran restaure la fréquence précédente', async () => {
  const calls = [];
  const { api } = loadTuneEnv(async (cmd, args) => {
    calls.push({ cmd, args });
    if (cmd === 'tune_info') return { privileged_ready: true, state: { disclaimer: {} }, notices: { tier2: { version: 2 }, tier3: { version: 2 } } };
    if (cmd === 'tune_diag') return { report: { score: 100, summary: 'OK', findings: [] }, input: {}, gpus: [], cpu: {}, gpu_presets: [] };
    return { ok: true };
  });

  api.tuneStartDisplayHzConfirm('\\\\.\\DISPLAY1', 60, 240);
  await api.tuneConfirmDisplayHz(false);
  const fixCall = calls.find(c => c.cmd === 'tune_fix_action');
  assert.ok(fixCall);
  assert.equal(fixCall.args.value, 60);
  assert.equal(fixCall.args.persist, true);
});

test('Optimisation : détection qualification matériel (RTX / Intel / Zen 4) et masquage si déjà qualifié', async () => {
  const { api } = loadTuneEnv(async () => ({ ok: true }));
  const q1 = api.tuneNeedsQualification({
    gpus: [{ vendor: 'nvidia', name: 'NVIDIA GeForce RTX 5070', tuning_supported: false, hardware_beta_required: true }],
    cpu: { vendor: 'amd', name: 'AMD Ryzen 7 7800X3D', amd_codename: 'Raphael (Zen 4 / Ryzen 7000)', tuning_supported: false, hardware_beta_required: true },
  });
  assert.equal(q1.needed, true);
  assert.equal(q1.hasSoftGpuTest, true);
  assert.equal(q1.hasSoftCpuTest, true);
  assert.equal(q1.labels.length, 2);

  const qIntel = api.tuneNeedsQualification({
    gpus: [{ vendor: 'amd', name: 'AMD Radeon RX 7800 XT', tuning_supported: false, hardware_beta_required: true }],
    cpu: { vendor: 'intel', name: 'Intel Core i7-14700K', tuning_supported: false, hardware_beta_required: true, intel_pl_locked: false },
  });
  assert.equal(qIntel.needed, true);
  assert.equal(qIntel.hasSoftGpuTest, true);
  assert.equal(qIntel.hasSoftCpuTest, true);

  const q2 = api.tuneNeedsQualification({
    gpus: [{ vendor: 'amd', name: 'AMD Radeon RX 9000 Test', tuning_supported: true, hardware_beta_required: false }],
    cpu: { vendor: 'amd', name: 'AMD Ryzen 9000 Test CPU', tuning_supported: true, hardware_beta_required: false },
  });
  assert.equal(q2.needed, false);
  assert.equal(q2.hasSoftGpuTest, false);
  assert.equal(q2.hasSoftCpuTest, false);
});

test('Optimisation : aucune mesure répétée quand la fenêtre est cachée ou sur la page simple', async () => {
  const calls = [];
  const { api, timers, ctx } = loadTuneEnv(async cmd => { calls.push(cmd); return null; });
  ctx.document.hidden = false;
  api.tuneUi.tier = 1;
  api.tuneStartPolling();
  await timers.at(-1)();
  assert.deepEqual(calls, []);
  api.tuneUi.tier = 2;
  ctx.document.hidden = true;
  await timers.at(-1)();
  assert.deepEqual(calls, []);
  ctx.document.hidden = false;
  await timers.at(-1)();
  assert.ok(calls.includes('tune_gpu_metrics'));
});

test('Optimisation : le résultat envoyé ne contient pas l’identifiant propre à la carte', () => {
  const { api } = loadTuneEnv(async () => null);
  const id = 'PCI\\VEN_10DE&DEV_2786&SUBSYS_40961458&REV_A1\\4&1C3D25BB&0&0019';
  const out = JSON.parse(api.tuneScrub(JSON.stringify({ gpus: [{ pnp_id: id, name: 'RTX 4070' }], autre: 'gardé' })));
  assert.equal(out.gpus[0].pnp_id, 'PCI\\VEN_10DE&DEV_2786&SUBSYS_40961458&REV_A1');
  assert.equal(out.gpus[0].name, 'RTX 4070');
  assert.equal(out.autre, 'gardé');
});

// ---------- Modes du PC en un clic (ui/js/tune-modes.js) ----------

const GPU_PRESETS = [['Silence-Éco', -40, -20], ['Équilibré', -60, -15], ['Performance', -60, 0]]
  .map(([label, mv, w]) => ({ label, amd_target: { voltage_offset_mv: mv, power_limit_pct: w }, nvidia_target: { power_limit_pct: 100 + w } }));
function modesEnv({ accepted = true, fan = 'auto', gpu = { voltage_offset_mv: 0, power_limit_pct: 0 }, findings = [] } = {}) {
  const calls = [];
  const env = loadTuneEnv(async (cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'tune_info') return { privileged_ready: true, state: { disclaimer: accepted ? { tier2_gpu_accepted: true, tier2_version: 2 } : {} }, notices: { tier2: { version: 2 }, tier3: { version: 2 } } };
    if (cmd === 'tune_diag') return { report: { score: 80, summary: '', findings }, input: {}, gpus: [{ name: 'Carte', vendor: 'amd', tuning_supported: true, amd_current: gpu }], cpu: {}, gpu_presets: GPU_PRESETS };
    return { ok: true, message: 'ok', verified: true };
  }, {
    sensLast: { fan: true, hw: [] }, fcAdlxOn: () => true, fcOutputs: () => [{}, {}], fcUsed: () => true, fcGlobalActive: () => fan,
    FC_PRESETS: ['Silencieux', 'Équilibré', 'Performance'].map(name => ({ name })), fcApplyGlobal: async p => { calls.push(['ventilateurs', p?.name || 'auto']); }, showTab() {},
  });
  return { ...env, calls, modes: env.ctx.__modes };
}

test('Modes : chaque mode vise un profil de ventilateurs et un préréglage de carte graphique qui existent', () => {
  const { modes } = modesEnv();
  const fans = fs.readFileSync('ui/js/fancontrol.js', 'utf8'), gpu = fs.readFileSync('src-tauri/crates/tune-core/src/profiles.rs', 'utf8');
  for (const m of modes.PC_MODES) {
    if (m.fan) assert.ok(fans.includes(`{ name: '${m.fan}', pts:`), m.fan);
    if (m.gpu) assert.ok(gpu.includes(`label: "${m.gpu}"`), m.gpu);
  }
});

test('Modes : le mode affiché est lu sur le matériel, jamais supposé', async () => {
  const active = async o => { const e = modesEnv(o); await e.api.tuneLoadAll(false); return e.modes.modeActive(e.modes.modeParts()); };
  assert.equal(await active(), 'factory');
  assert.equal(await active({ fan: 'Performance', gpu: { voltage_offset_mv: -60, power_limit_pct: 0 } }), 'perf');
  assert.equal(await active({ fan: 'Silencieux' }), 'quiet', 'carte graphique revenue à l’usine après un redémarrage');
  assert.equal(await active({ fan: 'Silencieux', gpu: { voltage_offset_mv: -60, power_limit_pct: 0 } }), null, 'mélange : réglage personnalisé');
  assert.equal(await active({ fan: null }), null);
});

test('Modes : sans avertissement accepté, la carte graphique n’est jamais touchée', async () => {
  for (const accepted of [false, true]) {
    const e = modesEnv({ accepted });
    await e.api.tuneLoadAll(false);
    await e.modes.modeApply(e.modes.PC_MODES.find(m => m.id === 'quiet'));
    assert.deepEqual(e.calls.filter(c => c[0] === 'ventilateurs'), [['ventilateurs', 'Silencieux']]);
    assert.equal(e.calls.some(c => c[0] === 'tune_apply_gpu'), accepted);
  }
});

test('Tout améliorer : seulement les réglages de Windows annulables, jamais les guides du BIOS', async () => {
  const f = (action_id, severity = 'warn') => ({ id: action_id, severity, title: action_id, detail: '', action_id });
  const e = modesEnv({ findings: [f('fix_usb_epm_off'), f('guide_bios_ram'), f('fix_mouse_accel_off', 'ok')] });
  await e.api.tuneLoadAll(false);
  await e.modes.tuneBoost();
  assert.deepEqual(e.calls.filter(c => c[0] === 'tune_fix_action').map(c => c[1].action), ['fix_usb_epm_off']);
});
