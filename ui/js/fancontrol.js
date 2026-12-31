// PeriphHub — ventilateurs, sous les capteurs de la page Températures : automatique (carte mère, carte
// graphique, profil ASUS), vitesse fixe ou courbe selon une température.
//
// Deux moteurs complémentaires travaillent ensemble, sans jamais se marcher dessus :
//   1. Le service PeriphHubSensors (sensors/PeriphHubSensors.cs) pilote les ventilateurs de la carte mère
//      (CPU, boîtier, pompes via SuperIO/PawnIO), des cartes NVIDIA/Intel, et des portables ASUS (ATK).
//      Il garde les réglages, démarre avec Windows et réapplique après veille.
//   2. Le pilote natif AMD ADLX (src-tauri/src/gpu_fans.rs) pilote les ventilateurs des cartes graphiques
//      AMD dédiées (RDNA 2/3/4, dont RX 9070 XT) : vraie courbe matérielle 5 points, Zero RPM, vitesse
//      fixe vérifiée par relecture et remise usine des ventilateurs seuls (sans toucher à l'undervolt).
//
// #fanCtl n'est reconstruit que si les réglages changent (sinon les valeurs sont mises à jour sur place) :
// un point de courbe en cours de déplacement ou un curseur pris au clavier ne sont pas perdus à chaque relevé.

let fcSig = '';            // signature de la dernière construction
let fcDragging = false;    // point de courbe tenu à la souris
const fcDraft = new Map(); // courbes en cours de modification (id → { t, p })
let gpuFanLast = null;     // dernier état ADLX (gpu_fans_state)
let fcGlobalBusy = false;
let fcGlobalWant = null;    // profil global en cours d'application (« auto » ou nom)

const FC_PRESETS = [
  { name: 'Silencieux', pts: [[40, 25], [60, 40], [75, 70], [85, 100]] },
  { name: 'Équilibré', pts: [[35, 30], [55, 50], [70, 75], [80, 100]] },
  { name: 'Performance', pts: [[30, 45], [50, 65], [65, 90], [75, 100]] },
];
const FC_MODES = [{ v: 'auto', label: 'Automatique' }, { v: 'fixed', label: 'Vitesse fixe' }, { v: 'curve', label: 'Courbe' }];
const FC_ASUS = [{ v: 2, label: 'Silencieux' }, { v: 0, label: 'Équilibré' }, { v: 1, label: 'Turbo' }];
const FC_MIX_ID = 'mix/cpu-gpu';

const fcPerso = () => typeof renderFans === 'function';
const fcAdlxOn = () => !!gpuFanLast?.available;

// Section affichée (les vitesses des cartes de capteurs y sont alors en double)
const fcShown = hw => !fcPerso() && (
  (fcAdlxOn() && hw.k === 'GpuAmd' && !sensIgpu(hw))
  || (!!sensLast?.fan && (hw.k === 'AsusAtk' || hw.s.some(s => s.k === 'Control' && s.ctl)))
);

// Ventilateur du processeur ou pompe : jamais sous le minimum du service (même règle que Fans.Critical)
const fcCritical = o => /cpu|pump|aio|opt/i.test(o.raw || '') || /cpu|pump|aio|opt/i.test(o.ctl?.n || '');

// Composant en deux mots (« Sondes de la carte mère » → « Carte mère »)
const fcKind = hw => /^Gpu/.test(hw.k) ? 'Carte graphique' : ['SuperIO', 'Motherboard', 'EmbeddedController'].includes(hw.k) ? 'Carte mère' : SENS_KIND[hw.k] || hw.k;

async function gpuFanRefresh() {
  if (!NATIVE) return null;
  try {
    gpuFanLast = await nativeInvoke('gpu_fans_state');
  } catch (e) {
    console.warn('[PeriphHub] gpu_fans_state', e);
  }
  return gpuFanLast;
}

// Sorties pilotables d'après le relevé capteurs + ADLX natif
function fcOutputs(v) {
  const out = [];
  const adlx = fcAdlxOn();
  for (const hw of v?.hw || []) {
    if (hw.k === 'AsusAtk') continue;
    // GPU AMD dédié : piloté nativement par ADLX (bien plus fiable que l'ADL de LibreHardwareMonitor, surtout RDNA 4)
    if (adlx && hw.k === 'GpuAmd' && !sensIgpu(hw)) continue;
    for (const s of hw.s) {
      if (s.k !== 'Control' || !s.ctl || !s.id) continue;
      const fan = hw.s.find(x => x.k === 'Fan' && x.i === s.i);
      const raw = fan?.n || s.n;
      const isCpu = /cpu|pump|aio|opt/i.test(raw);
      const isGpu = /^Gpu/.test(hw.k);
      const role = isGpu ? 'Carte graphique · ' + hw.n
        : isCpu ? 'Processeur · ' + fcKind(hw)
        : 'Boîtier · ' + fcKind(hw);
      out.push({ id: s.id, hw, ctl: s, fan, raw, name: fan ? sensName(fan) : sensName(s), role, gpu: isGpu, cpu: isCpu });
    }
  }
  if (adlx) {
    const g = gpuFanLast;
    out.push({
      id: 'adlx/gpu',
      adlx: true,
      gpu: true,
      raw: 'GPU Fan',
      name: 'Ventilateur GPU',
      role: 'Carte graphique · ' + g.name + ' (ADLX)',
      minPct: g.speedRange?.min ?? 15,
      maxPct: g.speedRange?.max ?? 100,
      minTemp: g.tempRange?.min ?? 25,
      maxTemp: g.tempRange?.max ?? 100,
      ptCount: g.states?.length || 5,
      fan: { v: g.rpm },
      adlxData: g,
    });
  }
  const ah = (v?.hw || []).find(x => x.k === 'AsusAtk');
  for (const f of v?.fan?.asus?.fans || [])
    out.push({ id: f.id, asus: true, raw: f.id === 'asus/cpu' ? 'cpu' : '', name: f.n, role: 'Portable ASUS',
      fan: ah?.s.find(x => x.id === f.id), def: f.def, gpu: f.id === 'asus/gpu' });
  return out;
}

// Sondes proposées pour une courbe : combinée CPU+GPU, processeur, cartes graphiques, sondes de la carte mère
function fcSources(v) {
  const list = [];
  let hasCpu = false, hasGpu = false;
  for (const hw of v?.hw || []) {
    if (hw.k === 'AsusAtk' || hw.k === 'Storage' || sensIgpu(hw)) continue;
    const main = sensMain(hw);
    if (hw.k === 'Cpu' && main) hasCpu = true;
    if (/^Gpu/.test(hw.k) && main) hasGpu = true;
    for (const s of hw.s.filter(sensTempOk)) {
      if (!s.id || (hw.k === 'Cpu' && s !== main && !/Max|Average/i.test(s.n))) continue;
      const kind = fcKind(hw), name = sensName(s);
      list.push({ id: s.id, hw, s, main: s === main, label: name === kind ? kind : `${kind} · ${name}` });
    }
  }
  if (hasCpu && hasGpu) {
    list.unshift({ id: FC_MIX_ID, mix: true, label: 'Max Processeur / Carte graphique' });
  }
  return list;
}

function fcDefaultSrc(v, o) {
  const src = fcSources(v);
  if (o.gpu) return src.find(x => x.hw === o.hw && x.main) || src[0] || null;
  if (fcCritical(o)) return src.find(x => x.hw?.k === 'Cpu' && x.main) || src[0] || null;
  // Ventilateurs du boîtier : suivent le composant le plus chaud (CPU ou GPU) par défaut
  return src.find(x => x.id === FC_MIX_ID) || src.find(x => x.hw?.k === 'Cpu' && x.main) || src[0] || null;
}

// Température qui pilote la courbe
function fcTemp(v, o, cfg) {
  if (o.adlx) {
    return o.adlxData?.tempHotspot ?? o.adlxData?.tempCore ?? null;
  }
  if (o.asus) {
    const hw = (v?.hw || []).find(x => (o.gpu ? /^Gpu/.test(x.k) && !sensIgpu(x) : x.k === 'Cpu'));
    return hw ? sensMain(hw)?.v ?? null : null;
  }
  const id = cfg.src || fcDefaultSrc(v, o)?.id;
  if (id === FC_MIX_ID) {
    if (v?.fan?.mixTemp != null) return v.fan.mixTemp;
    let best = null;
    for (const hw of v?.hw || []) {
      if ((hw.k === 'Cpu' || (/^Gpu/.test(hw.k) && !sensIgpu(hw)))) {
        const t = sensMain(hw)?.v;
        if (t != null) best = best == null ? t : Math.max(best, t);
      }
    }
    return best;
  }
  for (const hw of v?.hw || []) for (const s of hw.s) if (s.id === id) return sensTempOk(s) ? s.v : null;
  return null;
}

function fcCfg(v, o) {
  if (o.adlx) {
    const g = o.adlxData;
    const c = g?.cfg || { mode: 'auto', pct: 50, zeroRpm: true, t: [], p: [] };
    if (c.mode === 'curve' && (!c.t?.length || !c.p?.length) && g?.states?.length) {
      return { ...c, t: g.states.map(x => x.t), p: g.states.map(x => x.p) };
    }
    return c;
  }
  return (v?.fan?.cfg || []).find(c => c.id === o.id) || { id: o.id, mode: 'auto' };
}

const fcMin = (v, o) => o.adlx ? (o.minPct ?? 15) : (fcCritical(o) ? v?.fan?.minCpu ?? 20 : 0);

// Vitesse demandée en ce moment (%) : consigne du service / ADLX, sinon ce que la puce annonce
const fcDuty = (v, o) => o.adlx
  ? (o.adlxData?.duty ?? null)
  : (v?.fan?.out?.[o.id] ?? (o.ctl?.v != null ? o.ctl.v : null));

// Ventilateur GPU ou ASUS : toujours visible même à 0 tr/min (mode Zero RPM normal au repos)
const fcUsed = (v, o) => o.asus || o.adlx || o.gpu || (o.fan?.v ?? 0) > 0 || fcCfg(v, o).mode !== 'auto';

// Points d'un préréglage adaptés au nombre de points exigé par le matériel (5 pour ADLX, 8 pour ASUS)
function fcPoints(o, pts) {
  const srcT = pts.map(p => p[0]), srcP = pts.map(p => p[1]);
  if (o.adlx) {
    const n = o.ptCount || 5;
    const tLo = Math.max(o.minTemp ?? 25, srcT[0]);
    const tHi = Math.min(o.maxTemp ?? 100, srcT[srcT.length - 1]);
    const minP = o.minPct ?? 15, maxP = o.maxPct ?? 100;
    const t = [], p = [];
    for (let i = 0; i < n; i++) {
      const ti = Math.round(tLo + (tHi - tLo) * i / (n - 1));
      t.push(i > 0 && ti <= t[i - 1] ? t[i - 1] + 1 : ti);
      const pi = Math.max(minP, Math.min(maxP, Math.round(fcAt(srcT, srcP, ti))));
      p.push(i > 0 && pi < p[i - 1] ? p[i - 1] : pi);
    }
    return { t, p };
  }
  if (!o.asus) return { t: srcT, p: srcP };
  const t = o.def?.t?.length === 8 ? o.def.t.slice() : [30, 40, 50, 60, 70, 80, 90, 100];
  return { t, p: t.map(x => Math.round(fcAt(srcT, srcP, x))) };
}

function fcAt(t, p, x) {
  if (x <= t[0]) return p[0];
  for (let i = 1; i < t.length; i++) if (x <= t[i]) return p[i - 1] + (p[i] - p[i - 1]) * (x - t[i - 1]) / (t[i] - t[i - 1]);
  return p[p.length - 1];
}

async function fcSend(cmd, quiet = false) {
  try {
    const r = await nativeInvoke('sensors_fan', { cmd });
    if (sensLast && r?.fan) sensLast.fan = r.fan;
    if (!quiet) toast(cmd.cmd === 'reset' ? 'Ventilateurs carte mère remis en automatique'
      : cmd.cmd === 'test' ? 'Test du ventilateur lancé (4 s)' : 'Réglage appliqué ✔', 'ok');
    return true;
  } catch (e) {
    toast('Ventilateurs : ' + (e?.message || e), 'err');
    return false;
  } finally {
    fcSig = '';
    fcRender(sensLast);
    if (typeof sensorsPoll === 'function' && !$('temps')?.hidden) { clearTimeout(sensTimer); sensTimer = setTimeout(sensorsPoll, 800); }
  }
}

async function fcAdlxSend(cfg, quiet = false) {
  try {
    gpuFanLast = await nativeInvoke('gpu_fans_set', { cfg });
    if (!quiet) toast(cfg.mode === 'auto' ? 'GPU : courbe d’origine rétablie ✔' : 'Ventilateur GPU appliqué et vérifié ✔', 'ok');
    return true;
  } catch (e) {
    toast('Ventilateur GPU : ' + (e?.message || e), 'err');
    return false;
  } finally {
    fcSig = '';
    fcRender(sensLast);
    if (typeof sensorsPoll === 'function' && !$('temps')?.hidden) { clearTimeout(sensTimer); sensTimer = setTimeout(sensorsPoll, 800); }
  }
}

async function fcTestFan(o) {
  if (o.adlx) {
    try {
      gpuFanLast = await nativeInvoke('gpu_fans_test', { pct: 75, sec: 4 });
      toast('Test GPU (75 % pendant 4 s) — écoutez et observez les tr/min', 'ok');
    } catch (e) {
      toast('Test GPU : ' + (e?.message || e), 'err');
    } finally {
      fcSig = '';
      fcRender(sensLast);
      if (typeof sensorsPoll === 'function' && !$('temps')?.hidden) { clearTimeout(sensTimer); sensTimer = setTimeout(sensorsPoll, 800); }
    }
    return;
  }
  return fcSend({ cmd: 'test', id: o.id, pct: 80, sec: 4 });
}

function fcSet(v, o, patch, quiet = false) {
  if (o.adlx) {
    const cur = fcCfg(v, o);
    const next = {
      mode: cur.mode || 'auto',
      pct: cur.pct ?? 50,
      zeroRpm: cur.zeroRpm ?? true,
      t: cur.t || [],
      p: cur.p || [],
      ...patch,
    };
    return fcAdlxSend(next, quiet);
  }
  const cfg = fcCfg(v, o);
  const src = cfg.src || (o.asus ? null : fcDefaultSrc(v, o)?.id || null);
  const cmd = { cmd: 'fan', id: o.id, mode: cfg.mode, pct: cfg.pct ?? 50, src, t: cfg.t || [], p: cfg.p || [], ...patch };
  // Portable ASUS : garde-fous appliqués ici aussi, pour voir la courbe vraiment appliquée
  if (cmd.mode === 'curve') cmd.p = fcGuard(o, cmd.t, cmd.p);
  return fcSend(cmd, quiet);
}

function fcPickMode(v, o, mode) {
  if (mode === 'auto') return fcSet(v, o, { mode });
  const min = fcMin(v, o);
  if (mode === 'fixed') {
    const curDuty = Math.round(fcDuty(v, o) ?? 50);
    return fcSet(v, o, { mode, pct: Math.max(min, Math.min(100, curDuty || 50)), ...(o.adlx ? { zeroRpm: false } : {}) });
  }
  if (o.adlx) {
    const def = o.adlxData?.defaultStates;
    const q = def?.length ? { t: def.map(x => x.t), p: def.map(x => x.p) } : fcPoints(o, FC_PRESETS[1].pts);
    return fcSet(v, o, { mode, t: q.t, p: q.p, zeroRpm: o.adlxData?.zeroRpm ?? true });
  }
  const c = o.asus && o.def?.t?.length === 8 ? o.def : fcPoints(o, FC_PRESETS[1].pts);
  return fcSet(v, o, { mode, t: c.t, p: c.p.map(p => Math.max(min, p)) });
}

// Garde-fous du portable ASUS (les mêmes que le service, Fans.AsusCurve)
const fcGuard = (o, t, p) => !o.asus ? p : p.map((x, i) => Math.max(x, t[i] >= 80 ? 50 : 0, i === p.length - 1 ? 80 : 0));

// La courbe en place est-elle celle-ci ? (minimum de sécurité compris, à 1 près : arrondis du matériel)
function fcSame(v, o, cfg, q) {
  if (cfg.mode !== 'curve' || cfg.t?.length !== q.t.length || cfg.p?.length !== q.t.length) return false;
  const min = fcMin(v, o), want = fcGuard(o, q.t, q.p);
  return q.t.every((t, i) => Math.abs(t - cfg.t[i]) <= 1 && Math.abs(Math.max(min, want[i]) - Math.max(min, cfg.p[i])) <= 1);
}
const fcPresetOf = (v, o, cfg) => FC_PRESETS.find(pr => fcSame(v, o, cfg, fcPoints(o, pr.pts))) || null;

const fcManual = v => (v?.fan?.cfg || []).length > 0 || (v?.fan?.asus?.mode ?? -1) >= 0
  || (fcAdlxOn() && (gpuFanLast.cfg?.mode || 'auto') !== 'auto');

// Profil global en place, lu sur les réglages réels : « auto », le nom du profil que suivent TOUS les
// ventilateurs, ou null (réglages différents d'un ventilateur à l'autre)
function fcGlobalActive(v) {
  if (fcGlobalWant) return fcGlobalWant;
  if (!fcManual(v)) return 'auto';
  const names = new Set(fcOutputs(v).filter(o => fcUsed(v, o)).map(o => fcPresetOf(v, o, fcCfg(v, o))?.name || null));
  return names.size === 1 ? [...names][0] : null;
}

// Profil global en 1 clic sur tous les ventilateurs actifs (CPU + boîtier + GPU)
async function fcApplyGlobal(preset) {
  if (fcGlobalBusy) return;
  fcGlobalBusy = true;
  fcGlobalWant = preset?.name || 'auto';
  let ok = true; // un refus a déjà son message d'erreur : pas de « appliqué » en plus
  fcSig = '';
  fcRender(sensLast);
  try {
    const v = sensLast;
    const outs = fcOutputs(v).filter(o => fcUsed(v, o));
    if (!preset) {
      if (v?.fan) ok = await fcSend({ cmd: 'reset' }, true) && ok;
      if (fcAdlxOn()) ok = await fcAdlxSend({ mode: 'auto', pct: 50, zeroRpm: true, t: [], p: [] }, true) && ok;
      if (ok) toast('Tous les ventilateurs (CPU, boîtier, GPU) sont repassés en automatique ✔', 'ok');
    } else {
      for (const o of outs) {
        const q = fcPoints(o, preset.pts);
        const min = fcMin(v, o);
        const p = q.p.map(x => Math.max(min, x));
        if (o.adlx) {
          ok = await fcSet(v, o, { mode: 'curve', t: q.t, p, zeroRpm: preset.name === 'Silencieux' }, true) && ok;
        } else {
          const src = fcDefaultSrc(v, o)?.id || null;
          ok = await fcSet(v, o, { mode: 'curve', src, t: q.t, p }, true) && ok;
        }
      }
      if (ok) toast(`Profil « ${preset.name} » appliqué à tous les ventilateurs (${outs.length}) ✔`, 'ok');
    }
  } finally {
    fcGlobalBusy = false;
    fcGlobalWant = null;
    fcSig = '';
    fcRender(sensLast);
  }
}

// ---------- Éditeur de courbe (souris : glisser les points ; clavier : flèches) ----------

const FC_T0 = 20, FC_T1 = 110, FC_W = 340, FC_H = 170, FC_L = 34, FC_B = 22;
const fcX = t => FC_L + (t - FC_T0) / (FC_T1 - FC_T0) * (FC_W - FC_L - 10);
const fcY = p => FC_H - FC_B - p / 100 * (FC_H - FC_B - 10);
const svgEl = (tag, a = {}) => { const e = document.createElementNS('http://www.w3.org/2000/svg', tag); for (const k in a) e.setAttribute(k, a[k]); return e; };

function fcCurve(v, o, cfg) {
  const c = fcDraft.get(o.id) || { t: cfg.t.slice(), p: cfg.p.slice() };
  const svg = svgEl('svg', { viewBox: `0 0 ${FC_W} ${FC_H}`, class: 'fccurve', 'data-fc': 'svg:' + o.id, role: 'group',
    'aria-label': 'Courbe : température → vitesse. Flèches gauche et droite : température du point ; haut et bas : vitesse.' });
  for (const t of [20, 40, 60, 80, 100]) {
    svg.append(svgEl('line', { x1: fcX(t), x2: fcX(t), y1: 10, y2: FC_H - FC_B, class: 'grid' }));
    const lbl = svgEl('text', { x: fcX(t), y: FC_H - 6, class: 'ax', 'text-anchor': 'middle' });
    lbl.textContent = t + '°';
    svg.append(lbl);
  }
  for (const p of [0, 50, 100]) {
    svg.append(svgEl('line', { x1: FC_L, x2: FC_W - 10, y1: fcY(p), y2: fcY(p), class: 'grid' }));
    const lbl = svgEl('text', { x: FC_L - 6, y: fcY(p) + 4, class: 'ax', 'text-anchor': 'end' });
    lbl.textContent = p + '%';
    svg.append(lbl);
  }
  const now = svgEl('line', { y1: 10, y2: FC_H - FC_B, class: 'now', 'data-fc': 'now:' + o.id });
  svg.append(now);
  const line = svgEl('polyline', { class: 'line' });
  svg.append(line);
  const tip = h('div', { class: 'muted small fctip', 'aria-live': 'polite' }, '');
  const dots = c.t.map((_, i) => {
    const d = svgEl('circle', { r: 6, class: 'pt', tabindex: 0, role: 'slider', 'aria-label': `Point ${i + 1}` });
    svg.append(d);
    return d;
  });
  const draw = () => {
    line.setAttribute('points', [[FC_T0, c.p[0]], ...c.t.map((t, i) => [t, c.p[i]]), [FC_T1, c.p[c.p.length - 1]]].map(([t, p]) => `${fcX(t)},${fcY(p)}`).join(' '));
    dots.forEach((d, i) => {
      d.setAttribute('cx', fcX(c.t[i]));
      d.setAttribute('cy', fcY(c.p[i]));
      d.setAttribute('aria-valuetext', `${c.t[i]} °C, ${c.p[i]} %`);
    });
    fcNow(v, o, cfg, now);
  };
  const min = fcMin(v, o);
  const tMinBound = o.adlx ? (o.minTemp ?? 25) : 0;
  const tMaxBound = o.adlx ? (o.maxTemp ?? 100) : FC_T1;
  const move = (i, t, p) => {
    const lo = i ? c.t[i - 1] + 1 : tMinBound, hi = i < c.t.length - 1 ? c.t[i + 1] - 1 : tMaxBound;
    c.t[i] = Math.max(lo, Math.min(hi, Math.round(t)));
    c.p[i] = Math.max(min, Math.min(100, Math.round(p)));
    // Toujours croissante : les voisins suivent le point déplacé
    for (let j = i + 1; j < c.p.length; j++) c.p[j] = Math.max(c.p[j], c.p[i]);
    for (let j = i - 1; j >= 0; j--) c.p[j] = Math.min(c.p[j], c.p[i]);
    fcDraft.set(o.id, c);
    tip.textContent = `Point ${i + 1} : ${c.t[i]} °C → ${c.p[i]} %`;
    draw();
  };
  let timer = 0;
  const commit = () => { clearTimeout(timer); fcDraft.delete(o.id); return fcSet(v, o, { mode: 'curve', t: c.t, p: c.p }); };
  dots.forEach((d, i) => {
    d.addEventListener('pointerdown', e => {
      e.preventDefault();
      d.setPointerCapture(e.pointerId);
      fcDragging = true;
      d.focus();
    });
    d.addEventListener('pointermove', e => {
      if (!d.hasPointerCapture(e.pointerId)) return;
      const pt = new DOMPoint(e.clientX, e.clientY).matrixTransform(svg.getScreenCTM().inverse());
      move(i, FC_T0 + (pt.x - FC_L) / (FC_W - FC_L - 10) * (FC_T1 - FC_T0), (FC_H - FC_B - pt.y) / (FC_H - FC_B - 10) * 100);
    });
    const end = e => {
      if (!d.hasPointerCapture(e.pointerId)) return;
      d.releasePointerCapture(e.pointerId);
      fcDragging = false;
      if (fcDraft.has(o.id)) commit();
    };
    d.addEventListener('pointerup', end);
    d.addEventListener('pointercancel', end);
    d.addEventListener('keydown', e => {
      const k = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 5], ArrowDown: [0, -5] }[e.key];
      if (!k) return;
      e.preventDefault();
      move(i, c.t[i] + k[0], c.p[i] + k[1]);
      clearTimeout(timer);
      timer = setTimeout(commit, 800);
    });
  });
  draw();
  const edit = (o.asus || o.adlx) ? null : h('div', { class: 'row-inline' },
    h('button', { class: 'ghost', disabled: c.t.length >= 8, title: 'Ajoute un point au milieu du plus grand écart', onclick: () => {
      let k = 1;
      for (let i = 1; i < c.t.length; i++) if (c.t[i] - c.t[i - 1] > c.t[k] - c.t[k - 1]) k = i;
      if (c.t[k] - c.t[k - 1] < 2) return;
      const t = Math.round((c.t[k] + c.t[k - 1]) / 2);
      c.t.splice(k, 0, t);
      c.p.splice(k, 0, Math.round(fcAt(cfg.t, cfg.p, t)));
      return commit();
    } }, '+ point'),
    h('button', { class: 'ghost', disabled: c.t.length <= 2, onclick: () => { c.t.splice(-2, 1); c.p.splice(-2, 1); return commit(); } }, '− point'));
  return h('div', { class: 'fcedit' }, svg, tip, edit);
}

function fcNow(v, o, cfg, line) {
  const t = fcTemp(v, o, cfg);
  line.style.display = t == null ? 'none' : '';
  if (t != null) { line.setAttribute('x1', fcX(Math.max(FC_T0, Math.min(FC_T1, t)))); line.setAttribute('x2', fcX(Math.max(FC_T0, Math.min(FC_T1, t)))); }
}

function fcStatusText(v, o, cfg, duty) {
  const testingMs = o.adlx ? (o.adlxData?.testingMs || 0) : (v?.fan?.test?.[o.id] || 0);
  if (testingMs > 0) return `Test ${Math.ceil(testingMs / 1000)} s…`;
  if (o.adlx) {
    if (o.adlxData?.zeroRpm && (o.fan?.v ?? 0) === 0 && cfg.mode !== 'fixed') return 'Zero RPM (arrêté)';
    if (cfg.mode === 'auto') return duty != null ? `${Math.round(duty)} % · Auto` : 'Auto';
    return (duty != null ? `${Math.round(duty)} %` : '') + (o.adlxData?.verified ? ' · ADLX ✓' : '');
  }
  if (cfg.mode === 'auto') return duty != null ? `${Math.round(duty)} % · BIOS` : 'Auto (BIOS)';
  return duty != null ? `${Math.round(duty)} % · Actif ✓` : 'Actif';
}

// ---------- Cartes ----------

function fcCard(v, o) {
  const cfg = fcCfg(v, o);
  const duty = fcDuty(v, o);
  const min = fcMin(v, o);
  const t = fcTemp(v, o, cfg);
  const preset = fcPresetOf(v, o, cfg);
  const def = o.adlx ? (o.adlxData?.defaultStates?.length ? { t: o.adlxData.defaultStates.map(x => x.t), p: o.adlxData.defaultStates.map(x => x.p) } : null)
    : o.asus && o.def?.t?.length === 8 ? o.def : null;
  const atDef = !preset && !!def && fcSame(v, o, cfg, def);
  const srcs = (o.asus || o.adlx) ? [] : fcSources(v);
  const src = cfg.src || fcDefaultSrc(v, o)?.id;
  const testingMs = o.adlx ? (o.adlxData?.testingMs || 0) : (v?.fan?.test?.[o.id] || 0);
  const canTest = !o.asus;
  const barPct = duty != null ? Math.max(duty > 0 ? 2 : 0, Math.min(100, duty)) : 0;

  return h('div', { class: 'card scard fccard' + (fcUsed(v, o) ? '' : ' idle') },
    h('div', { class: 'shead' },
      h('div', {}, h('div', { class: 'muted small' }, o.role), h('strong', { title: o.raw }, o.name)),
      h('div', { class: 'sside' },
        h('div', { class: 'sbig' }, h('span', { 'data-fc': 'rpm:' + o.id }, o.fan?.v != null ? Math.round(o.fan.v).toLocaleString(LOCALE) : '—'), h('small', { class: 'unit' }, ' tr/min')),
        h('div', { class: 'spow', 'data-fc': 'duty:' + o.id }, fcStatusText(v, o, cfg, duty)))),
    h('div', { class: 'pwbar', title: 'Vitesse demandée' }, h('i', { 'data-fc': 'bar:' + o.id, style: `width:${barPct}%` })),
    segmented(FC_MODES, cfg.mode, m => fcPickMode(v, o, m)),
    cfg.mode === 'auto' ? h('div', { class: 'muted small' },
      o.asus ? 'Suit le profil ASUS choisi plus haut.'
      : o.adlx ? `Suit la courbe d’origine AMD (${o.adlxData?.zeroRpm ? 'Zero RPM actif' : 'ventilation continue'}).`
      : o.gpu ? 'Suit la courbe de la carte graphique.'
      : 'Suit la courbe de la carte mère (réglée dans le BIOS).') : null,
    cfg.mode === 'fixed' ? h('div', { class: 'lvl' }, h('span', { class: 'muted' }, 'Vitesse'),
      slider(min, 100, o.adlx ? 1 : 5, Math.max(min, cfg.pct ?? 50), ' %', p => fcSet(v, o, { mode: 'fixed', pct: p, ...(o.adlx ? { zeroRpm: false } : {}) }))) : null,
    cfg.mode === 'curve' ? h('div', { class: 'curvebox' },
      h('div', { class: 'seg fanpre', role: 'group' }, FC_PRESETS.map(pr => h('button', { class: preset === pr ? 'on' : '', 'aria-pressed': String(preset === pr),
        onclick: () => { const q = fcPoints(o, pr.pts); return fcSet(v, o, { mode: 'curve', t: q.t, p: q.p }); } }, pr.name)),
        def ? h('button', { class: atDef ? 'on' : '', 'aria-pressed': String(atDef), onclick: () => fcSet(v, o, { mode: 'curve', t: def.t,
          p: o.adlx ? def.p : def.p.map(p => Math.max(min, p)), ...(o.adlx ? { zeroRpm: o.adlxData.defaultZeroRpm } : {}) }) }, 'D’origine') : null,
        !preset && !atDef ? h('span', { class: 'segnote' }, 'Personnalisé') : null),
      o.adlx ? h('div', { class: 'muted small', 'data-fc': 'gputemp:' + o.id },
        `Courbe matérielle AMD (${o.ptCount} pts)` + (o.adlxData?.tempCore != null ? ` · Puce ${fmtT(o.adlxData.tempCore)}` : '')
        + (o.adlxData?.tempHotspot != null ? ` · Point chaud ${fmtT(o.adlxData.tempHotspot)}` : ''))
      : o.asus ? h('div', { class: 'muted small' }, (o.gpu ? 'Selon la température de la carte graphique' : 'Selon la température du processeur')
        + (t != null ? ` (${fmtT(t)} en ce moment)` : '') + ', lue par le portable lui-même.')
      : h('label', { class: 'row-inline small' }, h('span', { class: 'muted' }, 'Selon'),
        h('select', { onchange: e => fcSet(v, o, { mode: 'curve', src: e.target.value }) },
          srcs.map(x => h('option', { value: x.id, selected: x.id === src }, x.label))),
        h('span', { class: 'muted', 'data-fc': 'temp:' + o.id }, t != null ? fmtT(t) : '')),
      o.adlx && o.adlxData?.zeroRpmSupported ? toggle('Zero RPM (arrêt complet à basse température)', !!cfg.zeroRpm, on => fcSet(v, o, { mode: 'curve', zeroRpm: on })) : null,
      fcCurve(v, o, cfg)) : null,
    h('div', { class: 'fcfoot row-inline' },
      canTest ? h('button', { class: 'mini ghost', disabled: testingMs > 0, title: 'Accélère ce ventilateur pendant 4 secondes pour vérifier qu’il répond et l’identifier dans le boîtier',
        onclick: () => fcTestFan(o) }, testingMs > 0 ? `Test ${Math.ceil(testingMs / 1000)} s…` : `Tester (${o.adlx ? 75 : 80} % · 4 s)`) : null,
      cfg.mode !== 'auto' && min ? h('span', { class: 'muted small' }, o.adlx ? `Min. matériel ${min} %` : `Min. sécurité ${min} %`) : null),
    o.asus && cfg.mode !== 'auto' ? h('div', { class: 'muted small' }, 'Garde-fous du portable : au moins 50 % dès 80 °C, et 80 % au dernier point.') : null);
}

function fcSection(v) {
  const f = v?.fan;
  const g = fcAdlxOn() ? gpuFanLast : null;
  const head = note => h('div', { class: 'bhead fchead' }, h('h3', {}, 'Ventilateurs'), note ? h('span', { class: 'muted small' }, note) : null);
  const outs = fcOutputs(v);
  if (!f && !g) return [head(''), h('div', { class: 'card warn' }, 'Pour régler les ventilateurs, le module capteurs doit être mis à jour. ',
    h('button', { disabled: sensBusy, onclick: () => sensAdmin('install') }, winOk('Mettre à jour (une validation Windows)')))];
  if (!outs.length) return [head(''), h('div', { class: 'card scard' },
    h('strong', {}, 'PeriphHub ne peut pas encore régler les ventilateurs de ce PC'),
    h('p', { class: 'muted' }, 'Sur ce PC, aucune sortie de ventilateur n’est accessible : beaucoup de portables les confient à une puce du constructeur, '
      + 'et certaines cartes mères ne publient pas leurs commandes. Envoyez le diagnostic : il dit au développeur quelles puces ont été trouvées pour ajouter ce PC.'),
    h('div', {}, h('button', { disabled: diagBusy, onclick: sendPcDiag }, 'Envoyer le diagnostic du PC')))];

  const used = outs.filter(o => fcUsed(v, o)), idle = outs.filter(o => !fcUsed(v, o));
  const manual = fcManual(v);
  const parts = [head(`100 % automatiquement au-delà de ${f?.hot?.cpu ?? 90} °C (CPU) ou ${f?.hot?.gpu ?? 85} °C (GPU)`)];

  if (v?.installed && !f) {
    parts.push(h('div', { class: 'card warn' }, 'Ventilateurs carte mère (CPU/boîtier) : le service des capteurs doit être mis à jour. ',
      h('button', { disabled: sensBusy, onclick: () => sensAdmin('install') }, winOk('Mettre à jour'))));
  }
  if (f?.panic || g?.panic) parts.push(h('div', { class: 'card err' }, 'Sécurité : le processeur ou la carte graphique est trop chaud, les ventilateurs pilotés tournent à 100 %.'));
  if (f?.error) parts.push(h('div', { class: 'card err' }, 'Carte mère — commande refusée : ' + f.error));
  if (g?.error) parts.push(h('div', { class: 'card err' }, 'GPU ADLX — erreur : ' + g.error));

  // Profil global rapide (CPU + boîtier + GPU en 1 clic)
  if (used.length >= 2) {
    const active = fcGlobalActive(v);
    const pick = (name, label, preset) => h('button', { class: active === name ? 'on' : '', 'aria-pressed': String(active === name), disabled: fcGlobalBusy,
      onclick: () => active !== name && fcApplyGlobal(preset) }, label);
    parts.push(h('div', { class: 'card fcbar' },
      h('div', { class: 'fcbar-l' }, h('div', { class: 'row-inline' }, h('strong', {}, 'Profil global'),
        active ? h('span', { class: 'chip ok' }, active === 'auto' ? 'Actif : Tout Auto' : `Actif : ${active}`) : h('span', { class: 'chip unk' }, 'Personnalisé')),
        h('span', { class: 'muted small' }, `Applique d’un coup aux ${used.length} ventilateurs actifs (CPU, boîtier, GPU)`)),
      h('div', { class: 'seg', role: 'group', 'aria-label': 'Profil global' },
        ...FC_PRESETS.map(pr => pick(pr.name, pr.name, pr)), pick('auto', 'Tout Auto', null))));
  }

  if (f?.asus) parts.push(h('div', { class: 'card scard' },
    h('div', { class: 'shead' }, h('div', {}, h('div', { class: 'muted small' }, 'Portable ASUS'), h('strong', {}, 'Profil'))),
    segmented(FC_ASUS, f.asus.mode, m => fcSend({ cmd: 'asus_mode', v: m })),
    h('div', { class: 'muted small' }, 'Comme dans Armoury Crate : le profil règle aussi la puissance du processeur et de la carte graphique. '
      + (f.asus.curves ? 'Chaque ventilateur peut ensuite suivre sa propre courbe.' : 'Ce modèle n’accepte pas de courbes personnalisées : seuls les profils.'))));

  const cards = (f?.asus && !f.asus.curves ? [] : used).map(o => fcCard(v, o));
  if (cards.length) parts.push(h('div', { class: 'sgrid' }, cards));
  if (idle.length) parts.push(h('details', { class: 'fanidle' },
    h('summary', { class: 'muted small' }, `${idle.length} sortie${idle.length > 1 ? 's' : ''} sans ventilateur détecté (${idle.map(o => o.name).join(', ')})`),
    h('div', { class: 'sgrid' }, idle.map(o => fcCard(v, o)))));

  parts.push(h('div', { class: 'muted small sfoot' },
    manual ? 'Réglages actifs, persistants après redémarrage et réappliqués automatiquement en sortie de veille. '
      : 'La carte mère et la carte graphique gardent la main tant que vous ne changez rien. ',
    manual ? h('button', { class: 'ghost', onclick: () => fcApplyGlobal(null) }, 'Tout remettre en automatique') : null));
  return parts;
}

// Appelé à chaque relevé (renderSensors, js/sensors.js)
function fcRender(v) {
  const box = $('fanCtl');
  if (!box) return;
  const ready = (v?.installed && v?.ready) || fcAdlxOn();
  if (fcPerso() || !NATIVE || !ready) { if (box.firstChild) box.replaceChildren(); fcSig = ''; return; }
  const outs = fcOutputs(v);
  const g = fcAdlxOn() ? gpuFanLast : null;
  const sig = JSON.stringify([
    !!v?.fan, outs.map(o => [o.id, fcUsed(v, o)]), v?.fan?.cfg, v?.fan?.asus?.mode, v?.fan?.asus?.curves,
    v?.fan?.panic, v?.fan?.error, Object.keys(v?.fan?.test || {}),
    g ? [g.cfg, g.zeroRpmSupported, g.panic, g.error, g.testingMs > 0] : null,
    diagBusy, sensBusy, fcGlobalBusy, fcSources(v).map(s => s.id),
  ]);
  if (sig !== fcSig && !fcDragging) {
    // Saisie en cours dans la section (curseur tenu, point pris au clavier, liste ouverte) : elle reste, on attend
    const active = document.activeElement;
    const focus = box.contains(active) && active !== document.body && /^(INPUT|SELECT)$/.test(active.tagName);
    if (!focus || !fcSig) {
      fcSig = sig;
      box.replaceChildren(...fcSection(v));
      return;
    }
  }
  // Mise à jour sur place (zéro clignotement, garde le focus)
  const set = (k, txt) => { const e = box.querySelector(`[data-fc="${CSS.escape(k)}"]`); if (e && e.textContent !== txt) e.textContent = txt; };
  for (const o of outs) {
    const cfg = fcCfg(v, o);
    const duty = fcDuty(v, o);
    set('rpm:' + o.id, o.fan?.v != null ? Math.round(o.fan.v).toLocaleString(LOCALE) : '—');
    set('duty:' + o.id, fcStatusText(v, o, cfg, duty));
    const bar = box.querySelector(`[data-fc="${CSS.escape('bar:' + o.id)}"]`);
    if (bar && duty != null) bar.style.width = Math.max(duty > 0 ? 2 : 0, Math.min(100, duty)) + '%';
    const t = fcTemp(v, o, cfg);
    set('temp:' + o.id, t != null ? fmtT(t) : '');
    if (o.adlx) {
      set('gputemp:' + o.id, `Courbe matérielle AMD (${o.ptCount} pts)`
        + (o.adlxData?.tempCore != null ? ` · Puce ${fmtT(o.adlxData.tempCore)}` : '')
        + (o.adlxData?.tempHotspot != null ? ` · Point chaud ${fmtT(o.adlxData.tempHotspot)}` : ''));
    }
    const now = box.querySelector(`[data-fc="${CSS.escape('now:' + o.id)}"]`);
    if (now) fcNow(v, o, cfg, now);
  }
}

// Diagnostic : ce qui est pilotable et ce que l'utilisateur a choisi
function fcDiag(v) {
  const lines = [];
  if (!v?.fan && !fcAdlxOn()) return v?.ready ? ['  Ventilateurs : service sans commande (ancienne version)'] : [];
  const f = v?.fan;
  const outs = fcOutputs(v);
  lines.push(`  Ventilateurs pilotables : ${outs.length}${outs.length ? ' · ' + outs.map(o => `${o.asus ? o.id : o.adlx ? o.role : o.raw || o.name}${o.fan?.v != null ? ' ' + Math.round(o.fan.v) + ' tr/min' : ''}`).join(', ') : ''}`
    + (f?.asus ? ` · ASUS ATK (profil ${f.asus.mode}, courbes ${f.asus.curves ? 'oui' : 'non'})` : '')
    + (f ? ` · sécurité ${f.panic ? 'ACTIVE' : 'au repos'} · démarrage avec Windows ${f.boot ? 'oui' : 'non'}` : ''));
  for (const c of f?.cfg || []) lines.push(`    ${c.id} : ${c.mode}${c.mode === 'fixed' ? ' ' + c.pct + ' %' : ''}${c.mode === 'curve' ? ' ' + c.t.map((t, i) => t + '→' + c.p[i]).join(' ') + (c.src ? ' selon ' + c.src : '') : ''}${f.out?.[c.id] != null ? ' · envoyé ' + Math.round(f.out[c.id]) + ' %' : ''}`);
  if (fcAdlxOn()) {
    const g = gpuFanLast;
    lines.push(`    adlx/gpu (${g.name}) : ${g.cfg?.mode || 'auto'} · ${g.rpm ?? '?'} tr/min · Zero RPM ${g.zeroRpm ? 'oui' : 'non'} · vérifié ${g.verified ? 'oui' : 'non'}`);
  }
  if (f?.error) lines.push('    erreur carte mère : ' + f.error);
  if (gpuFanLast?.error) lines.push('    erreur GPU ADLX : ' + gpuFanLast.error);
  return lines;
}
