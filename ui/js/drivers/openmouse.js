// PeriphHub — souris de dizaines de marques via les protocoles d'OpenMouse
// (@openmouse/protocol, AGPL-3.0-or-later, importé dans ui/vendor/openmouse).
// Pulsar, Lamzu, WLMouse, Endgame Gear, Finalmouse, ATK, VGN, MCHOSE, Ninjutso, G-Wolves,
// VAXEE, Glorious, HyperX, Corsair, SteelSeries, ASUS, Cooler Master, Redragon, AJAZZ AJ200 AI,
// Redgear X13 Pro…
//
// Module ES (le seul de l'interface) : il expose window.omApi, qu'utilisent devices.js
// (la page Scyrox laisse ces souris à OpenMouse) et shell.js (enregistrement du pilote).
// PeriphHub n'appelle que la lecture de l'état et les réglages courants : jamais de
// mise à jour de firmware, de remise à zéro d'usine ni d'appairage.
import { createSupportedClient, clientSupportScore, deviceBrand } from '../../vendor/openmouse/drivers/registry.js';
import { RoccatHidClient } from '../../vendor/openmouse/drivers/roccat/hid.js';
import { AulaSc380ProHidClient } from '../../vendor/openmouse/drivers/aula/hid.js';
import * as kbReg from '../../vendor/openmouse-kb/drivers/registry.js';
import { LamzuAtlantisHidClient } from '../../vendor/openmouse/drivers/lamzu-atlantis/hid.js';
import { extraKeyboardMatch, extraKeyboardConnect } from './openmouse-keyboards.js';

const OM_VIDS = new Set([
  0x03EB, 0x03F0, 0x0483, 0x045E, 0x046D, 0x04D9, 0x04F3, 0x093A, 0x0951, 0x0B05, 0x0BDA,
  0x1038, 0x1532, 0x1915, 0x1A2C, 0x1B1C, 0x1CAA, 0x1D57, 0x2023, 0x22D4, 0x24AE, 0x2516,
  0x258A, 0x25A7, 0x260D, 0x2FE3, 0x3057, 0x3151, 0x31E3, 0x320F, 0x33E4, 0x3367, 0x3434,
  0x3554, 0x361D, 0x362D, 0x391D, 0x36A7, 0x3710, 0x372E, 0x373B, 0x373E, 0x3770, 0x3794, 0x37B0,
  0x3837, 0x3879, 0xA8A4, 0xA8A5,
  // Modèles déclarés un par un dans data/devices.json (la passerelle n'ouvre que leur collection de
  // configuration, voir src-tauri/src/hid.rs) : Redgear X13 Pro (1B80:B412, rapport de fonction 3),
  // AJAZZ AJ200 / AJ200P AI (363C, collection 0xFFA0/2, rapports 0x0A / 0x0B de 127 octets)
  0x1B80, 0x363C,
]);
// Appareils qui ont leur page dédiée (js/devices.js), vérifiée sur le matériel
const OM_SKIP = new Set(['3554:F5F7', '3554:F5F6', '373B:1194', '1532:0565', '1532:056E', '048D:5702']);
const omHex = n => n.toString(16).toUpperCase().padStart(4, '0');
const omId = d => omHex(d.vendorId) + ':' + omHex(d.productId);

// En l’absence de conteneur, ne pas réunir des chemins qui peuvent appartenir à deux appareils.
const omUnit = d => d.info?.unit ? 'unit:' + d.info.unit : 'path:' + (d.info?.path || '');
const omSessionId = d => window.__TAURI__ ? omId(d) + ':' + omUnit(d) : omId(d);
const omPeers = (d, group) => group.filter(other =>
  omId(d) === omId(other) && (!window.__TAURI__ || omUnit(d) === omUnit(other)));

// Clavier : son interface principale (le plus petit numéro, l'interface « boot ») porte un clavier
// et pas de souris. Beaucoup de claviers exposent aussi une souris (macros) sur une autre interface.
// Un clavier sans rapport de sortie (pas de voyants Verr. Maj / Verr. Num) ne compte pas : c'est celui
// qu'une souris ou son dongle expose pour ses touches macro, parfois sur MI_00 (dongles 373B, VXE…).
const omHasLeds = d => !d.parsed?.length || typeof hidAllCollections !== 'function' || hidAllCollections(d.parsed).some(c => c.outputReports?.length);
function omIsKeyboard(group) {
  const ifs = group.filter(d => Number.isInteger(d.info?.interface) && d.info.interface >= 0);
  if (!ifs.length) return false;
  const first = Math.min(...ifs.map(d => d.info.interface));
  const top = ifs.filter(d => d.info.interface === first)
    .map(d => [d.info.usage_page ?? d.collections?.[0]?.usagePage, d.info.usage ?? d.collections?.[0]?.usage, d]);
  return top.some(([p, u, d]) => p === 1 && u === 6 && omHasLeds(d)) && !top.some(([p, u]) => p === 1 && u === 2);
}
// 0x3151 est l'identifiant d'un fabricant (MicLink/mlzn) partagé par des souris Fantech et GearHub
// ET par des dizaines de claviers (Akko, MonsGeek, Attack Shark X68HE…) qui ont la même interface
// 0xFFFF/0x02. Les pilotes de souris d'OpenMouse sur ce VID prendraient le clavier pour une souris et
// lui enverraient des commandes de DPI et de fréquence (diagnostic #15, X68HE 3151:502D) : refusé.
const OM_ODM_MICE = 0x3151;
const omScanKind = d => (typeof report !== 'undefined' && report?.devices || [])
  .find(r => (r.vid + ':' + r.pid).toUpperCase() === omId(d))?.kind;
// Souris dont OpenMouse a lu des données incohérentes : même identifiant USB qu'un autre modèle, autre
// organisation de la mémoire (diagnostic #15 : « ATTACK SHARK Mouse » sur 3554:F517, l'identifiant du
// dongle Scyrox V8S ; « corrupt DPI stage from address 6912 »). Plus réclamée par OpenMouse jusqu'au
// prochain lancement : la page CompX de PeriphHub (js/devices.js) la reprend.
const omMismatch = new Set();
const OM_MISMATCH = /corrupt|checksum|unexpected|malformed/i;
// Type de l'appareil physique : celui de l'analyse (devices.rs, qui voit toutes les interfaces, y compris
// celles que Windows se réserve) quand il est net, sinon les collections visibles ici et le nom.
function omKind(d, group) {
  const scan = omScanKind(d);
  if (scan === 'souris' || scan === 'clavier') return scan;
  return (group && omIsKeyboard(group)) || /keyboard|clavier/i.test(d.productName || '') ? 'clavier' : 'souris';
}
const omKeyboardOnOdm = (d, group) => d.vendorId === OM_ODM_MICE
  && (omScanKind(d) === 'clavier' || (omScanKind(d) !== 'souris' && group ? omIsKeyboard(group) : false));

// ---------- Interface USB complète, comme WebHID la présente dans Chrome ----------
// Sous Windows, chaque « collection » d'une interface est un périphérique à part pour hidapi ;
// Chrome les réunit en un seul HIDDevice et envoie chaque rapport à la bonne collection.

class OmHIDDevice extends EventTarget {
  constructor(members, featureLength) {
    super();
    this.members = members;
    this.featureLength = featureLength;
    const m0 = members[0];
    this.vendorId = m0.vendorId;
    this.productId = m0.productId;
    this.productName = m0.productName;
    this.info = m0.info;
    this.collections = members.flatMap(m => m.parsed?.length ? m.parsed : m.collections);
    this._relay = e => this.dispatchEvent(Object.assign(new Event('inputreport'),
      { device: this, reportId: e.reportId, data: e.data }));
  }
  get opened() { return this.members.some(m => m.opened); }
  async open() {
    let ok = 0, err = null;
    for (const m of this.members) {
      try {
        await m.open();
        m.removeEventListener('inputreport', this._relay);
        m.addEventListener('inputreport', this._relay);
        ok++;
      } catch (e) { err = e; }
    }
    if (!ok) throw err || new Error('ouverture impossible');
  }
  async close() {
    for (const m of this.members) {
      m.removeEventListener('inputreport', this._relay);
      await m.close().catch(() => {});
    }
  }
  owner(kind, id) {
    const has = m => hidAllCollections(m.parsed || m.collections).some(c => c[kind].some(r => r.reportId === id));
    return this.members.find(m => m.opened && has(m)) || this.members.find(has)
      || this.members.find(m => m.opened) || this.members[0];
  }
  sendReport(id, data) { return this.owner('outputReports', id).sendReport(id, data); }
  sendFeatureReport(id, data) { return this.owner('featureReports', id).sendFeatureReport(id, data); }
  // Comme Chrome sous Windows : l'ID du rapport est le 1er octet de la réponse (rapports numérotés)
  async receiveFeatureReport(id) {
    const m = this.owner('featureReports', id);
    const len = this.featureLength || hidReportBytes(m.parsed || [], 'featureReports', id) || 64;
    const v = await m.receiveFeatureReport(id, len);
    const body = new Uint8Array(v.buffer, v.byteOffset, v.byteLength);
    if (!id) return new DataView(body.slice().buffer);
    const out = new Uint8Array(body.length + 1);
    out[0] = id;
    out.set(body, 1);
    return new DataView(out.buffer);
  }
}

const omComposite = new Map(); // « vid:pid:appareil:interface » + chemins → même objet d'un passage à l'autre

function omInterfaces(devices) {
  if (!window.__TAURI__) return devices; // vrai WebHID (navigateur) : déjà regroupé
  const byIf = new Map();
  for (const d of devices) {
    const k = omId(d) + ':' + omUnit(d) + ':' + (d.info?.interface ?? -1);
    if (!byIf.has(k)) byIf.set(k, []);
    byIf.get(k).push(d);
  }
  return [...byIf].map(([k, members]) => {
    const cached = omComposite.get(k);
    if (cached?.members.length === members.length && members.every(m => cached.members.includes(m))) return cached;
    const composite = new OmHIDDevice(members);
    omComposite.set(k, composite);
    return composite;
  });
}

// Interfaces qu'OpenMouse sait piloter, de la plus probable à la moins probable.
// Certains pilotes (Rival 3…) acceptent toutes les interfaces du modèle et ne savent qu'à l'usage
// laquelle répond : à score égal, on essaie d'abord celles des constructeurs (page ≥ 0xFF00),
// puis les numéros d'interface les plus hauts (l'interface 0 est presque toujours la souris elle-même).
function omCandidates(devices) {
  const vendorPage = c => (c.collections || []).some(x => x.usagePage >= 0xFF00) ? 1 : 0;
  const list = [];
  for (const c of omInterfaces(devices)) {
    let s = 0;
    try { s = clientSupportScore(c); } catch {}
    if (s > 0) list.push({ c, s, v: vendorPage(c), i: c.info?.interface ?? -1 });
  }
  return list.sort((a, b) => b.s - a.s || b.v - a.v || b.i - a.i).map(x => x.c);
}
const omBest = devices => omCandidates(devices)[0] || null;

// ---------- Réglages ----------

const OM_LOD = { Low: 'Basse', Medium: 'Moyenne', High: 'Haute' };
const omSleep = s => s >= 60 ? (s % 60 ? (s / 60).toFixed(1) : s / 60) + ' min' : s + ' s';
const omNear = (list, v) => list.reduce((a, b) => Math.abs(b - v) < Math.abs(a - v) ? b : a, list[0]);
// Lecture synchrone d'une option du client. Certains pilotes (Logitech) la donnent en asynchrone et
// interrogent la souris : ignoré ici (et son éventuel échec aussi, sinon « promesse rejetée non gérée »).
const omCall = (client, name, ...args) => {
  const v = typeof client[name] === 'function' ? client[name](...args) : undefined;
  if (v && typeof v.then === 'function') { v.then(null, () => {}); return undefined; }
  return v;
};

function omMap(inst, st) {
  const c = inst.client, ui = st.ui || {};
  inst.status = st;
  inst.name = [deviceBrandSafe(c), st.name].filter(Boolean).join(' ').replace(/^(\S+) \1 /, '$1 ') || inst.name;
  const s = inst.state = {};
  const caps = inst.caps = {};
  if (st.batteryPercent != null) s.battery = { level: Math.round(st.batteryPercent), charging: /^Charging/.test(st.batteryState) };
  if (st.dpi && typeof c.setDpi === 'function') {
    s.dpi = st.dpi;
    const opts = (omCall(c, 'getDpiOptions') || []).filter(Number.isFinite).sort((a, b) => a - b);
    const ed = ui.dpiStageEditor;
    const min = ed?.minDpi ?? opts[0] ?? 100, max = ed?.maxDpi ?? opts[opts.length - 1] ?? 26000;
    const step = ed?.stepDpi ?? (opts.length > 1 ? Math.max(1, opts[1] - opts[0]) : 50);
    caps.dpi = { min, max, step, presets: [400, 800, 1600, 3200, 6400].filter(p => p >= min && p <= max), options: opts };
    if (ui.family === 'redgear-x13') caps.dpi = { options: opts, discrete: true };
  }
  if (st.pollingRateHz && typeof c.setPollingRate === 'function' && !ui.pollingReadOnly) {
    s.rate = st.pollingRateHz;
    caps.rate = (omCall(c, 'getSupportedPollingRates') || st.supportedPollingRates || [125, 250, 500, 1000]).slice().sort((a, b) => a - b);
  }
  if (st.liftOffDistance && typeof c.setLiftOffDistance === 'function') {
    s.lod = st.liftOffDistance;
    caps.lod = st.supportedLiftOffDistances || ['Low', 'Medium', 'High'].filter(v => !(ui.hideLodLow && v === 'Low'));
  }
  const flag = (cap, key, method, hidden) => {
    if (st[key] != null && typeof c[method] === 'function' && !hidden) { s[cap] = !!st[key]; caps[cap] = true; }
  };
  flag('motionSync', 'motionSync', 'setMotionSync', ui.hideProcessingCard || ui.hideMotionSync);
  flag('angleSnapping', 'angleSnapping', 'setAngleSnapping', ui.hideProcessingCard || ui.hideAngleSnapping);
  flag('ripple', 'rippleControl', 'setRippleControl', ui.hideProcessingCard || ui.hideRippleControl);
  flag('performance', 'performanceMode', 'setPerformanceMode', false);
  if (st.debounceMs != null && typeof c.setDebounceTime === 'function') {
    const opts = omCall(c, 'getDebounceOptions');
    const maxMs = omCall(c, 'getDebounceMaxMs');
    if (opts?.length || maxMs) { s.debounce = st.debounceMs; caps.debounce = { options: opts || null, max: maxMs || Math.max(...opts) }; }
  }
  if (st.sleepTimeout != null && typeof c.setSleepTimeout === 'function' && !ui.hideSleepCard) {
    const opts = omCall(c, 'getSleepOptions');
    if (opts?.length) { s.sleep = st.sleepTimeout; caps.sleep = opts; }
  }
  if (ui.family === 'steelseries-rival3') {
    s.light = inst.r3light;
    caps.light = { effects: R3_FX, labels: R3_LABELS, color: true, brightness: true };
  }
  // Souris qui ne savent pas dire leurs réglages (Rival 3…) : on ne fait pas semblant de les avoir lus
  inst.note = ui.valuesVerified === false
    ? 'Cette souris ne sait pas indiquer ses réglages actuels : les valeurs affichées sont les dernières envoyées par PeriphHub, ou celles par défaut. '
      + 'Choisir un DPI ici remplace les paliers du bouton DPI de la souris par cette seule valeur.'
    : ui.family === 'ajazz-aj200p'
      ? 'Restaurez les réglages sauvegardés avant de modifier un autre profil, palier DPI ou mode de liaison.'
      : undefined;
  inst.meta = [st.connectionType === 'Wireless' ? 'Sans fil' : st.connectionType === 'Wired' ? 'Filaire' : null,
    st.firmware?.length ? 'firmware ' + st.firmware.join(' / ') : null].filter(Boolean).join(' · ');
}

// ---------- Éclairage du SteelSeries Rival 3 (1re génération : 1038:1824, 1038:184C) ----------
// Protocole de rivalcfg (devices/rival3.py, WTFPL), recoupé par OpenRGB (SteelSeriesRivalController) ;
// OpenMouse le documente dans vendor/openmouse/steelseries/rival3.js sans l'utiliser.
//   05 00 <zone 1-4, 0 = toutes> R G B <luminosité 0x00-0x64>   couleur (1-3 : bande haut → bas, 4 : logo)
//   06 00 <effet>                                               effet calculé par la souris
// La souris ne sait pas dire son éclairage : PeriphHub ne l'enregistre pas dans sa mémoire (pas de 09 00)
// et le renvoie à chaque branchement (drvReapply). Un réglage du DPI, lui, enregistre tout ce qui est affiché.
const R3_FX = ['mouse', 'static', 'zones', 'breathing', 'spectrum', 'off'];
const R3_LABELS = { mouse: 'Celui de la souris', zones: 'Par zone', breathing: 'Respiration', spectrum: 'Cycle de couleurs' };
const R3_EFFECT = { static: 0x04, zones: 0x04, off: 0x04, breathing: 0x02, spectrum: 0x00 };
const R3_ZONES = ['Bande (haut)', 'Bande (milieu)', 'Bande (bas)', 'Logo'];
const r3Rgb = hex => [1, 3, 5].map(i => parseInt(String(hex || '#ffffff').slice(i, i + 2), 16) || 0);

async function r3SetLight(inst, v) {
  if (!v || !R3_FX.includes(v.effect)) throw new Error('effet inconnu');
  const l = inst.r3light;
  if (v.effect === 'mouse') {
    if (l.effect !== 'mouse') toast('Débranchez et rebranchez la souris pour retrouver son éclairage.', 'ok');
    Object.assign(l, v, { brightness: null });
    return;
  }
  const next = { ...l, ...v, brightness: Math.max(0, Math.min(100, Math.round(Number(v.brightness ?? 100)))) };
  if (!Array.isArray(next.zones) || next.zones.length !== 4) next.zones = Array(4).fill(next.color || '#ffffff');
  const c = inst.client;
  const send = bytes => c.write(new Uint8Array(bytes));
  await c.run(async () => {
    await c.open();
    await send([0x06, 0x00, R3_EFFECT[next.effect]]);
    await c.delay(50);
    for (let z = 1; z <= 4; z++) {
      const rgb = next.effect === 'off' ? [0, 0, 0] : r3Rgb(next.effect === 'zones' ? next.zones[z - 1] : next.color);
      await send([0x05, 0x00, z, ...rgb, next.brightness]);
      await c.delay(50);
    }
  });
  Object.assign(l, next);
}

function r3Rows(inst) {
  const l = inst.state.light;
  if (l?.effect === 'breathing') return [field('Couleur',
    h('div', { class: 'row-inline' }, SWATCHES.map(col => h('button', { class: 'swatch' + (col === l.color ? ' on' : ''), style: `background:${col}`, title: col,
      onclick: () => drvSet(inst, 'Couleur', 'light', { ...l, color: col }) })),
    h('input', { type: 'color', value: l.color || '#ffffff', onchange: e => drvSet(inst, 'Couleur', 'light', { ...l, color: e.target.value }) })))];
  if (!l || l.effect !== 'zones') return [];
  return [field('Zones',
    h('div', { class: 'row-inline' }, l.zones.map((col, i) => h('input', { type: 'color', value: col, title: R3_ZONES[i],
      onchange: e => drvSet(inst, R3_ZONES[i], 'light', { ...l, zones: l.zones.map((x, j) => j === i ? e.target.value : x) }) }))),
    h('div', { class: 'muted small' }, R3_ZONES.join(' · ')))];
}

function deviceBrandSafe(client) {
  try { return deviceBrand(client); } catch { return ''; }
}

const OM_SETTERS = {
  dpi: (c, v, inst, context) => {
    const dpi = inst.caps.dpi;
    if (dpi.discrete) {
      if (!dpi.options.includes(v)) throw new Error('Valeur de DPI non prise en charge.');
      return c.setDpi(v);
    }
    return c.setDpi(dpi.options?.length > 1 && dpi.options.length < 200 ? omNear(dpi.options, v) : v, context);
  },
  rate: (c, v, _inst, context) => c.setPollingRate(v, context),
  lod: (c, v, _inst, context) => c.setLiftOffDistance(v, context),
  motionSync: (c, v, _inst, context) => c.setMotionSync(v, context),
  angleSnapping: (c, v, _inst, context) => c.setAngleSnapping(v, context),
  ripple: (c, v) => c.setRippleControl(v),
  performance: (c, v, _inst, context) => c.setPerformanceMode(v, context),
  debounce: (c, v, _inst, context) => c.setDebounceTime(v, context),
  sleep: (c, v, _inst, context) => c.setSleepTimeout(v, context),
};

function ajazzContext(status) {
  return { profile: status.activeProfile, stage: status.activeDpiStage, wireless: status.connectionType === 'Wireless' };
}

function ajazzValue(inst, cap) {
  if (cap === 'dpi') return [inst.status.dpi, inst.status.dpiY];
  if (cap === 'sleep') return [inst.status.sleepTimeout, inst.status.deepSleepTimeout];
  return inst.state[cap];
}

function ajazzCheckContext(actual, expected) {
  if (!expected || Object.keys(actual).some(k => actual[k] !== expected[k])) {
    throw new Error('Retrouvez le profil, le palier DPI et le mode de liaison d’origine sur la souris.');
  }
}

function ajazzRestoreHooks(inst, client) {
  inst.reapply = inst.refresh;
  inst.noSelfTest = true;
  if (inst.dev.info?.unit) inst.originId = inst.key + ':' + inst.dev.info.unit;
  inst.prepareOrigin = async (origin, cap) => {
    const shown = ajazzContext(inst.status);
    await inst.refresh();
    const context = ajazzContext(inst.status);
    ajazzCheckContext(context, shown);
    if (origin) ajazzCheckContext(context, origin.context);
    const changes = { ...origin?.changes };
    if (!Object.hasOwn(changes, cap)) changes[cap] = ajazzValue(inst, cap);
    return { date: origin?.date ?? Date.now(), context, changes };
  };
  inst.restoreOrigin = async ({ context, changes }) => {
    await inst.refresh();
    ajazzCheckContext(ajazzContext(inst.status), context);
    for (const [cap, original] of Object.entries(changes)) {
      if (JSON.stringify(ajazzValue(inst, cap)) === JSON.stringify(original)) continue;
      if (cap === 'dpi') await client.setDpiStageAxes(context.stage, ...original, context);
      else if (cap === 'sleep') await client.restoreSleepTimeouts(...original, context);
      else await inst.set(cap, original, context);
    }
  };
}

function omErrorText(error) {
  const raw = error?.message || String(error);
  if (raw.startsWith('Retrouvez le profil') || raw === 'Valeur de DPI non prise en charge.'
    || raw === 'Impossible de sauvegarder les réglages d’origine.') return raw;
  if (/profile .*chang|settings context changed/i.test(raw)) return 'Le profil, le palier DPI ou la liaison a changé. Actualisez la fiche.';
  if (/read.back (?:mismatch|differed)/i.test(raw)) return 'La souris n’a pas conservé le réglage après vérification.';
  if (/timed? out|time.?out/i.test(raw)) return 'Délai dépassé pendant la lecture de la souris.';
  return 'Le réglage a échoué. Les détails sont disponibles dans le diagnostic.';
}

function omRows(inst) {
  const s = inst.state, c = inst.caps, rows = [];
  if (c.lod) rows.push(field('Distance de décollage (LOD)',
    liftPicker(c.lod.map(v => ({ v, label: OM_LOD[v] || v })), s.lod, v => drvSet(inst, 'Distance de décollage', 'lod', v)),
    h('div', { class: 'muted small' }, 'Hauteur à partir de laquelle le capteur arrête de suivre quand on soulève la souris.')));
  const t = [];
  if (c.motionSync) t.push(toggle('Motion Sync', s.motionSync, on => drvSet(inst, 'Motion Sync', 'motionSync', on), false,
    'Aligne les mesures du capteur sur l’envoi au PC : mouvement plus régulier, très léger délai en plus.'));
  if (c.angleSnapping) t.push(toggle('Correction d’angle', s.angleSnapping, on => drvSet(inst, 'Correction d’angle', 'angleSnapping', on), false,
    'Redresse les lignes presque droites. À couper pour viser.'));
  if (c.ripple) t.push(toggle('Lissage (ripple control)', s.ripple, on => drvSet(inst, 'Lissage', 'ripple', on), false,
    'Atténue les petites variations du capteur à haut DPI.'));
  if (c.performance) t.push(toggle('Mode performance', s.performance, on => drvSet(inst, 'Mode performance', 'performance', on), false,
    'Capteur toujours à pleine vitesse (la batterie s’use plus vite).'));
  if (t.length) rows.push(field('Capteur', h('div', { class: 'toggles' }, t)));
  if (c.debounce) rows.push(field('Anti-rebond des clics',
    c.debounce.options?.length && c.debounce.options.length <= 10
      ? segmented(c.debounce.options.map(v => ({ v, label: v + ' ms' })), s.debounce, v => drvSet(inst, 'Anti-rebond', 'debounce', v))
      : slider(0, c.debounce.max, 1, s.debounce, ' ms', v => drvSet(inst, 'Anti-rebond', 'debounce', v)),
    h('div', { class: 'muted small' }, 'Délai qui évite les doubles clics involontaires. Plus bas = plus réactif.')));
  if (c.sleep) rows.push(field('Mise en veille',
    (c.sleep.length <= 8 ? track : segmented)(c.sleep.map(v => ({ v, label: omSleep(v) })), s.sleep, v => drvSet(inst, 'Mise en veille', 'sleep', v))));
  return rows;
}

async function omConnect(group) {
  if (omKeyboardOnOdm(group[0], group)) throw new Error('clavier : les protocoles de souris ne s’appliquent pas');
  const cands = omCandidates(group);
  if (!cands.length) throw new Error('modèle non reconnu par OpenMouse');
  // Souris sans fil endormie : on lui laisse quelques secondes pour répondre (3 tours)
  let err = null;
  for (let round = 0; round < 3; round++) {
    for (const dev of cands) {
      try { return await omTry(dev, group); } catch (e) { err = e; }
    }
    await new Promise(r => setTimeout(r, 1000));
  }
  if (OM_MISMATCH.test(err?.message || '')) {
    omMismatch.add(omSessionId(group[0]));
    // Page CompX de PeriphHub (souris 0x3554) : elle n'attendait que ce refus
    if (group[0].vendorId === 0x3554 && typeof autoConnect === 'function') setTimeout(() => autoConnect(), 0);
  }
  throw err;
}

async function omTry(dev, group) {
  const client = createSupportedClient(dev);
  if (!client) throw new Error('modèle non reconnu par OpenMouse');
  try { await client.open(); } catch (e) { await client.close?.().catch(() => {}); throw e; }
  const inst = {
    key: 'om-' + omHex(dev.vendorId) + omHex(dev.productId),
    name: dev.productName || 'Souris',
    kind: omKind(dev, group),
    dev: group[0], devs: group, client, state: {}, caps: {},
    restoreCaps: Object.keys(OM_SETTERS).filter(k => !['dpi', 'rate'].includes(k)),
    source: 'Protocole d’OpenMouse (projet libre, AGPL-3.0), pas encore confirmé sur ce modèle dans PeriphHub. ' +
      'Les réglages sont écrits dans la souris ; ceux d’origine sont gardés avant la première modification.',
  };
  inst.refresh = async () => {
    const status = await client.readStatus();
    if (status.ui?.family === 'redgear-x13' && !status.ui.settingsReady) {
      throw new Error(client.lastError || 'État de la souris indisponible.');
    }
    omMap(inst, status);
  };
  inst.refreshBattery = inst.refresh;
  inst.r3light = { effect: 'mouse', color: '#ffffff', brightness: null, zones: Array(4).fill('#ffffff') };
  inst.set = async (cap, v, context) => {
    if (cap === 'light' && inst.caps.light) return r3SetLight(inst, v);
    const f = OM_SETTERS[cap];
    if (!f) throw new Error('réglage inconnu : ' + cap);
    await f(client, v, inst, context);
  };
  inst.rows = () => [...r3Rows(inst), ...omRows(inst)];
  try { await inst.refresh(); } catch (e) { await client.close?.().catch(() => {}); throw e; }
  if (inst.status.ui?.family === 'ajazz-aj200p') ajazzRestoreHooks(inst, client);
  if (inst.status.ui?.family === 'redgear-x13') inst.reapply = inst.refresh;
  if (inst.reapply) inst.settingError = omErrorText;
  // Éclairage du Rival 3 : rien n'est gardé par la souris, on renvoie le choix (le reste est dans sa mémoire)
  const want = inst.caps.light && lsGet(wantKey(inst))?.light;
  if (want && want.effect !== 'mouse') {
    try { await r3SetLight(inst, want); omMap(inst, await client.readStatus()); } catch (e) { drvFail(inst, 'light', e, 'réapplication'); }
  }
  return [inst];
}

// ---------- Claviers (@openmouse/keyboard-protocol) ----------
// Réglages globaux seulement (pas touche par touche) : Wooting (actuation, rapid trigger),
// SteelSeries Apex (actuation), Razer et Logitech (fréquence, luminosité, rapid trigger).
// Keychron à effet Hall : point d'activation et rapid trigger communs à toutes les touches, seulement
// quand toutes les touches ont déjà le même réglage (sinon on n'écrase pas un réglage touche par touche :
// le clavier retombe sur le pilote VIA, éclairage seul).
// Wuque, Kochi et Arbiter ont des réglages dédiés dans openmouse-keyboards.js.
const KB_FAMILIES = new Set(['Wooting', 'SteelSeries', 'Razer', 'Logitech', 'Keychron']);
const KB_FIRST = new Set(['Wooting', 'SteelSeries']); // aucun autre pilote dans PeriphHub
const WOOT_ZERO = 16384, WOOT_PER_MM = 4096;

function kbFind(group) {
  for (const c of omInterfaces(group)) {
    try {
      const drv = kbReg.DEVICE_DRIVERS.find(d => d.supports(c));
      if (drv && KB_FAMILIES.has(drv.brand)) return { dev: c, brand: drv.brand, drv };
    } catch {}
  }
  return null;
}

function kbMap(inst, st) {
  const s = inst.state = {}, caps = inst.caps = {};
  inst.status = st;
  inst.name = [inst.brand, st.name].filter(Boolean).join(' ').replace(/^(\S+) \1 /, '$1 ');
  // Wooting à puce AVR (anciens modèles) : la bibliothèque ne sait pas encore y écrire
  if (inst.brand === 'Wooting' && inst.client.multiReport?.() !== false) {
    const a = st.analogProfile?.actuationMm;
    if (Number.isFinite(a)) { s.actuation = Math.round(a * 10) / 10; caps.actuation = { min: 0.1, max: 4, step: 0.1 }; }
    const rt = st.rapidTrigger;
    if (rt?.enabled != null) {
      s.rt = !!rt.enabled; caps.rt = true;
      const raw = rt.pressSensitivityRaw;
      if (Number.isFinite(raw) && raw >= WOOT_ZERO) {
        s.rtSens = Math.round((raw - WOOT_ZERO) / WOOT_PER_MM * 10) / 10;
        caps.rtSens = { min: 0.1, max: 2, step: 0.1 };
      }
    }
  } else if (inst.brand === 'SteelSeries') {
    const keys = (st.steelseries?.profile?.keys || []).filter(k => Number.isFinite(k.tenthsMm));
    if (keys.length) {
      const count = new Map();
      for (const k of keys) count.set(k.tenthsMm, (count.get(k.tenthsMm) || 0) + 1);
      s.actuation = [...count].sort((a, b) => b[1] - a[1])[0][0] / 10;
      caps.actuation = { min: 0.1, max: 4, step: 0.1 };
      inst.usages = keys.map(k => k.usage);
    }
  } else if (inst.brand === 'Keychron') {
    const t = kcUniform(st.keychronProfile);
    const kc = st.keychron || {};
    inst.kc = null;
    if (t && kc.unit > 0) {
      const mm = x => Math.round(x * kc.unit * 100) / 100;
      const step = kc.unit >= 0.1 ? 0.1 : 0.05;
      inst.kc = { unit: kc.unit, step };
      s.actuation = mm(t.distance);
      caps.actuation = { min: kc.travel?.min ?? 0.1, max: kc.travel?.max ?? 3.3, step };
      s.rt = t.mode === KC_QUICK; caps.rt = true;
      s.rtSens = mm(t.advancePress);
      caps.rtSens = { min: 0.1, max: 2, step };
    }
  } else if (inst.brand === 'Razer') {
    const r = st.razer;
    if (r?.pollingRateHz) {
      s.rate = r.pollingRateHz;
      caps.rate = r.pollingStyle === 'extended' ? [125, 250, 500, 1000, 2000, 4000, 8000] : [125, 500, 1000];
    }
    if (r?.brightness != null) { s.brightness = r.brightness; caps.brightness = { min: 0, max: 255 }; }
  } else if (inst.brand === 'Logitech') {
    const l = st.logitech;
    if (l?.pollingRateHz && l.supportedPollingRates?.length) { s.rate = l.pollingRateHz; caps.rate = l.supportedPollingRates.slice().sort((a, b) => a - b); }
    if (l?.brightness) { s.brightness = l.brightness.value; caps.brightness = { min: l.brightness.min, max: l.brightness.max }; }
    if (l?.analog?.rapidTrigger != null) { s.rt = !!l.analog.rapidTrigger; caps.rt = true; }
    if (l?.battery?.percent != null) s.battery = { level: l.battery.percent, charging: /^charging/.test(l.battery.status || '') };
  }
  inst.meta = [st.connectionType === 'Wireless' ? 'Sans fil' : st.connectionType === 'Wired' ? 'Filaire' : null,
    st.firmwareVersion ? 'firmware ' + st.firmwareVersion : null].filter(Boolean).join(' · ');
}

// ----- Keychron : modes de course du Launcher (Static 1, QuickTrigger 2), en pas de `unit` mm
const KC_STATIC = 1, KC_QUICK = 2, KC_ALL_KEYS = 1;

// Réglage commun à toutes les touches, ou null si une touche a son propre réglage
// (une touche en mode 0 suit le réglage global du profil).
function kcUniform(p) {
  if (!p?.global) return null;
  let ref = null;
  for (const row of p.keys) for (const k of row) {
    const e = k.mode === 0 ? p.global : k;
    const t = { mode: e.mode, distance: e.distance, advancePress: e.advancePress, advanceRelease: e.advanceRelease };
    if (!ref) ref = t;
    else if (t.mode !== ref.mode || t.distance !== ref.distance || t.advancePress !== ref.advancePress
      || t.advanceRelease !== ref.advanceRelease) return null;
  }
  // Seuls les deux modes connus ; relâchement = appui (le seul cas qu'on sait remettre à l'identique)
  if (!ref || (ref.mode !== KC_STATIC && ref.mode !== KC_QUICK) || ref.advancePress !== ref.advanceRelease || ref.distance < 1) return null;
  if (ref.mode === KC_QUICK && ref.advancePress < 1) return null;
  return ref;
}

// Écrit le réglage complet (mode, activation, sensibilité) sur toutes les touches puis l'enregistre,
// comme le Launcher. Les valeurs non modifiées viennent de l'état courant.
async function kcWrite(inst, cap, v) {
  const c = inst.caps[cap];
  if (!inst.kc || !c) throw new Error('réglage inconnu : ' + cap);
  // rtSens à 0 : valeur d'origine possible en mode fixe (sensibilité inutilisée), remise telle quelle
  const zeroOk = cap === 'rtSens' && v === 0 && !inst.state.rt;
  if (cap !== 'rt' && !zeroOk && !(Number.isFinite(v) && v >= c.min && v <= c.max)) throw new Error('valeur hors limites');
  const s = { ...inst.state, [cap]: cap === 'rt' ? !!v : v };
  const steps = mm => Math.max(1, Math.round(mm / inst.kc.unit));
  const sens = s.rtSens > 0 ? steps(s.rtSens) : s.rt ? steps(0.3) : 0;
  await inst.client.setTravel({
    workMode: s.rt ? KC_QUICK : KC_STATIC, press: steps(s.actuation),
    sensitivePress: sens, sensitiveRelease: sens, keyMode: KC_ALL_KEYS,
  });
  await inst.client.saveProfile();
  Object.assign(inst.state, s); // la restauration enchaîne plusieurs réglages sans relire entre deux
}

const KB_SETTERS = {
  rate: (c, v) => c.setPollingRate(v),
  brightness: (c, v) => c.setBrightness(Math.round(v)),
  actuation: (c, v, inst) => inst.brand === 'Wooting'
    ? c.writeActuationDefault(v, true)
    : c.setActuation(inst.usages, Math.round(v * 10)),
  rt: (c, v, inst) => inst.brand === 'Wooting'
    ? c.writeRapidTriggerDefault(v, inst.state.rtSens ?? 0.5, true)
    : c.setAnalogRapidTrigger(v),
  rtSens: (c, v, inst) => c.writeRapidTriggerDefault(inst.state.rt ?? true, v, true),
};

function kbRows(inst) {
  const s = inst.state, c = inst.caps, rows = [];
  if (c.actuation) rows.push(field('Point d’activation (toutes les touches)',
    slider(c.actuation.min, c.actuation.max, c.actuation.step, s.actuation, ' mm', v => drvSet(inst, 'Point d’activation', 'actuation', v)),
    h('div', { class: 'muted small' }, 'Profondeur à laquelle une touche est prise en compte. Plus haut = plus réactif, plus bas = moins de fautes de frappe.')));
  if (c.rt) rows.push(field('Rapid trigger', h('div', { class: 'toggles' },
    toggle('Rapid trigger (toutes les touches)', s.rt, on => drvSet(inst, 'Rapid trigger', 'rt', on), false,
      'La touche se relâche dès qu’elle remonte un peu, sans attendre le point d’activation : contre-strafes plus rapides.'))));
  if (c.rtSens && s.rt) rows.push(field('Sensibilité du rapid trigger',
    slider(c.rtSens.min, c.rtSens.max, c.rtSens.step, s.rtSens, ' mm', v => drvSet(inst, 'Sensibilité du rapid trigger', 'rtSens', v)),
    h('div', { class: 'muted small' }, 'Distance de remontée qui relâche la touche. Plus petit = plus réactif.')));
  if (c.brightness) rows.push(field('Luminosité',
    slider(c.brightness.min, c.brightness.max, 1, s.brightness, '', v => drvSet(inst, 'Luminosité', 'brightness', v))));
  return rows;
}

async function kbConnect(group) {
  const found = kbFind(group);
  if (!found) throw new Error('clavier non reconnu par OpenMouse');
  const client = found.drv.create(found.dev);
  if (!client) throw new Error('clavier non reconnu par OpenMouse');
  await client.open();
  const inst = {
    key: 'omk-' + omHex(found.dev.vendorId) + omHex(found.dev.productId),
    name: found.dev.productName || 'Clavier', brand: found.brand, kind: 'clavier',
    dev: group[0], devs: group, client, state: {}, caps: {},
    restoreCaps: ['brightness', 'actuation', 'rt', 'rtSens'],
    source: 'Protocole d’OpenMouse (projet libre, AGPL-3.0), pas encore confirmé sur ce modèle dans PeriphHub. ' +
      'Les réglages sont écrits dans le clavier ; ceux d’origine sont gardés avant la première modification.',
  };
  inst.refresh = async () => {
    const st = await client.readStatus();
    if (found.brand === 'Keychron') st.keychronProfile = await client.readProfile();
    kbMap(inst, st);
  };
  inst.set = async (cap, v) => {
    if (found.brand === 'Keychron') return kcWrite(inst, cap, v);
    const f = KB_SETTERS[cap];
    if (!f) throw new Error('réglage inconnu : ' + cap);
    await f(client, v, inst);
  };
  inst.rows = () => kbRows(inst);
  try { await inst.refresh(); } catch (e) { await client.close?.().catch(() => {}); throw e; }
  if (!Object.keys(inst.caps).length) { await client.close?.().catch(() => {}); throw new Error('aucun réglage lisible'); }
  return [inst];
}

// first = true : Wooting / SteelSeries ; false : Razer / Logitech (en secours)
const kbMatch = first => d => {
  if (OM_SKIP.has(omId(d)) || ![0x31E3, 0x03EB, 0x1038, 0x1532, 0x046D].includes(d.vendorId)) return false;
  try {
    const found = kbFind([d]);
    return !!found && KB_FIRST.has(found.brand) === first;
  } catch { return false; }
};

const kcMatch = d => {
  if (d.vendorId !== 0x3434 || OM_SKIP.has(omId(d))) return false;
  try { return kbFind([d])?.brand === 'Keychron'; } catch { return false; }
};

// Sonde du diagnostic (voir js/drivers/probes.js) : souris CompX (Scyrox, Lamzu, Pulsar, Attack Shark,
// VGN…). Lit toute la mémoire de réglages par la commande de lecture 0x08 (celle du logiciel du
// fabricant), 10 octets à la fois : de quoi retrouver où un modèle inconnu range ses paliers DPI, sa
// fréquence, ses boutons. Aucune écriture. Arrêt à la première erreur (fin de mémoire, souris endormie).
const COMPX_VIDS = new Set([0x3554, 0x373E, 0x3710, 0x391D]);
const COMPX_FLASH_END = 0x2000;
const compxIface = group => omInterfaces(group).find(d => COMPX_VIDS.has(d.vendorId)
  && (() => { try { return LamzuAtlantisHidClient.hasConfigCollection(d); } catch { return false; } })());
export async function compxDump(dev, { end = COMPX_FLASH_END, budgetMs = 9000 } = {}) {
  const client = new LamzuAtlantisHidClient(dev, {});
  const bytes = [];
  let stop = '';
  const t0 = performance.now();
  try {
    await client.open();
    await client.transaction(async () => {
      for (let a = 0; a < end; a += 10) {
        if (performance.now() - t0 > budgetMs) { stop = 'temps écoulé'; break; }
        try { bytes.push(...await client.readRaw(a, Math.min(10, end - a))); }
        catch (e) {
          stop = String(e?.message || e).slice(0, 120);
          // Fin de mémoire au milieu du bloc : les derniers octets un par un
          if (!/no answer|closed/.test(stop)) for (let b = a; b < Math.min(a + 10, end); b++) {
            try { bytes.push(...await client.readRaw(b, 1)); } catch { break; }
          }
          break;
        }
      }
    });
  } finally {
    await client.close().catch(() => {});
  }
  return { bytes: Uint8Array.from(bytes), stop };
}
(globalThis.DIAG_PROBES ||= []).push({
  id: 'compx',
  label: 'mémoire de réglages CompX (commande 0x08)',
  match: group => !!compxIface(group),
  async run(group) {
    const { bytes, stop } = await compxDump(compxIface(group));
    const lines = [`flash 0000-${(bytes.length - 1).toString(16).toUpperCase().padStart(4, '0')} (${bytes.length} o)${stop ? ' · arrêt : ' + stop : ''}`];
    return bytes.length ? lines.concat(diagHexDump(bytes)) : lines;
  },
});

// Les deux familles sont interrogées sur leur seule collection de configuration.
const OM_READERS = new Map([
  ['1E7D:2C8E', { Client: RoccatHidClient, page: 0xFF00, usage: 1, iface: 2 }],
  ['1E7D:2C92', { Client: RoccatHidClient, page: 0xFF00, usage: 1, iface: 1 }],
  ['258A:0138', { Client: AulaSc380ProHidClient, page: 0xFF02, usage: 2, featureLength: 519 }],
]);

function omReader(d) {
  const spec = OM_READERS.get(omId(d));
  if (!spec) return null;
  const cols = d.parsed?.length ? d.parsed : d.collections;
  if (window.__TAURI__ && (!d.parsed?.length
    || d.info.usage_page !== spec.page || d.info.usage !== spec.usage
    || (spec.iface != null && d.info.interface !== spec.iface))) return null;
  const collection = cols.some(c => c.usagePage === spec.page && c.usage === spec.usage);
  return collection && spec.Client.isSupported({ vendorId: d.vendorId, productId: d.productId, collections: cols })
    ? spec : null;
}

const omReadOnly = {
  id: 'openmouse-readonly',
  isolatePhysical: true,
  priority: 16,
  match: d => !!omReader(d),
  async connect(d) {
    const spec = omReader(d);
    if (!spec) throw new Error('Collection de configuration non reconnue');
    const dev = window.__TAURI__ ? new OmHIDDevice([d], spec.featureLength) : d;
    const client = new spec.Client(dev);
    const inst = {
      key: 'om-read-' + omId(d).replace(':', '').toLowerCase(),
      kind: 'souris', dev: d, state: {}, caps: {}, noOrigin: true,
      meta: 'Lecture seule',
      source: 'PeriphHub lit les informations de la souris. Les réglages se font dans son logiciel habituel.',
      refresh: async () => {
        const status = await client.readStatus();
        inst.name = status.name;
        inst.state = {
          dpi: status.dpi || null, stages: status.dpiStages, stagesY: status.dpiStagesY,
          rate: status.pollingRateHz || null,
          battery: status.batteryPercent == null ? null : { level: status.batteryPercent, charging: false },
        };
      },
      rows: () => {
        const { dpi, stages, stagesY, rate } = inst.state;
        return [
          dpi ? field('Sensibilité (DPI)', String(dpi)) : null,
          stages?.length ? field('Paliers de sensibilité (DPI)', stages.map((x, i) => {
            const y = stagesY?.[i];
            return y != null && x !== y ? x + ' × ' + y : String(x);
          }).join(' · ')) : null,
          rate ? field('Fréquence d’interrogation', rate + ' Hz') : null,
          !dpi && !stages?.length && !rate ? h('p', { class: 'muted' }, 'Réveillez la souris pour lire ses réglages.') : null,
        ];
      },
      release: () => { void client.close().catch(() => {}); },
    };
    inst.refreshBattery = inst.refresh;
    try {
      await inst.refresh();
    } catch (error) {
      await client.close().catch(() => {});
      throw error;
    }
    return [inst];
  },
};

window.omApi = {
  readOnlyDriver: omReadOnly,
  kind: omKind,
  vids: OM_VIDS,
  // La page Scyrox (CompX) laisse à OpenMouse les souris qu'il reconnaît
  claims(dev, all) {
    if (!OM_VIDS.has(dev.vendorId) || OM_SKIP.has(omId(dev)) || OM_READERS.has(omId(dev))) return false;
    const peers = omPeers(dev, all);
    if (omKeyboardOnOdm(dev, peers) || omMismatch.has(omSessionId(dev))) return false;
    try { return !!omBest(peers); } catch { return false; }
  },
  driver: {
    id: 'openmouse',
    priority: 10,
    // Seulement les modèles qu'OpenMouse connaît : sinon il réclame tout appareil de la marque (casque
    // Arctis Nova…), échoue, et l'appareil est marqué « muet » puis réessayé toutes les quelques minutes
    match: d => {
      if (!OM_VIDS.has(d.vendorId) || OM_SKIP.has(omId(d)) || OM_READERS.has(omId(d))
        || omKeyboardOnOdm(d) || omMismatch.has(omSessionId(d))) return false;
      try { return clientSupportScore(window.__TAURI__ ? new OmHIDDevice([d]) : d) > 0; } catch { return false; }
    },
    isolatePhysical: true,
    connect: (dev, group) => omConnect(omPeers(dev, group)),
  },
  keyboardDrivers: [
    { id: 'openmouse-kb-extra', priority: 25, match: extraKeyboardMatch, isolatePhysical: true,
      connect: (dev, group) => extraKeyboardConnect(omPeers(dev, group)) },
    // Wooting, SteelSeries Apex : passent avant tout le reste
    { id: 'openmouse-kb', priority: 15, match: kbMatch(true), isolatePhysical: true, connect: (dev, group) => kbConnect(omPeers(dev, group)) },
    // Keychron à effet Hall : avant le pilote VIA (priorité 20), qui reprend la main si on ne peut rien régler
    { id: 'openmouse-kb-keychron', priority: 25, match: kcMatch, isolatePhysical: true, connect: (dev, group) => kbConnect(omPeers(dev, group)) },
    // Razer, Logitech : nos pilotes d'abord ; OpenMouse en secours (claviers analogiques…)
    { id: 'openmouse-kb2', priority: -5, match: kbMatch(false), isolatePhysical: true, connect: (dev, group) => kbConnect(omPeers(dev, group)) },
  ],
};
