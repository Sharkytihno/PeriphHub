// PeriphHub — coquille de l'interface : navigation, accueil, allègement, options, notifications.
// Chargé en dernier : utilise mouse, kb, hs, rgb, h, $, setStatus (js/devices.js).

// ---------- Outils ----------

function mo(bytes) {
  const v = (bytes || 0) / 1048576;
  if (v >= 1024) return (v / 1024).toLocaleString(LOCALE, { maximumFractionDigits: 1 }) + (LANG === 'en' ? ' GB' : ' Go');
  return Math.round(v).toLocaleString(LOCALE) + (LANG === 'en' ? ' MB' : ' Mo');
}
const plural = (n, one, many) => `${n} ${n > 1 ? many : one}`;

// Module (data/devices.json) → page de l'interface
const PLUGIN_TAB = { scyrox: 'mouse', 'via-he': 'keyboard', 'razer-audio': 'headset', 'gigabyte-fusion2': 'rgb' };
const PLUGIN_TAB_VALUES = new Set(Object.values(PLUGIN_TAB));
const KIND_TAB = { souris: 'mouse', clavier: 'keyboard', casque: 'headset', rgb: 'rgb' };

function navIcon(tab) {
  return document.querySelector(`nav [data-tab="${tab}"] svg`)?.cloneNode(true);
}
const ICONS = {
  audio: 'M11 5 6 9H3v6h3l5 4zM15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13',
  manette: 'M7 9h10a4 4 0 0 1 4 4v1a3 3 0 0 1-5.4 1.8L14 14h-4l-1.6 1.8A3 3 0 0 1 3 14v-1a4 4 0 0 1 4-4zM8 11v3M6.5 12.5h3M15.5 12h.01M17.5 13.5h.01',
  micro: 'M12 3a3 3 0 0 1 3 3v6a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3zM5 11a7 7 0 0 0 14 0M12 18v3M8 21h8',
  webcam: 'M12 3a7 7 0 1 1 0 14 7 7 0 0 1 0-14zM12 7.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM7 21h10M12 17v4',
  'téléphone': 'M8 2h8a2 2 0 0 1 2 2v16a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2zM11 18h2',
  autre: 'M9 2v6M15 2v6M7 8h10v4a5 5 0 0 1-10 0zM12 17v5',
  chip: 'M6 6h12v12H6zM9 2v4M15 2v4M9 18v4M15 18v4M2 9h4M2 15h4M18 9h4M18 15h4',
  refroidissement: 'M12 12m-2 0a2 2 0 1 0 4 0a2 2 0 1 0-4 0M12 10c0-3 1-6 4-6s3 4 0 6M14 12c3 0 6 1 6 4s-4 3-6 0M12 14c0 3-1 6-4 6s-3-4 0-6M10 12c-3 0-6-1-6-4s4-3 6 0',
};
function kindIcon(kind) {
  const tab = KIND_TAB[kind];
  if (tab) return navIcon(tab);
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('class', 'ic');
  const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  p.setAttribute('d', ICONS[kind] || ICONS.autre);
  svg.append(p);
  return svg;
}

// ---------- Notifications ----------

let lastToast = { text: '', at: 0 };
function toast(text, kind = 'ok') {
  if (text === lastToast.text && Date.now() - lastToast.at < 8000) return;
  lastToast = { text, at: Date.now() };
  const box = $('toasts');
  const out = () => { t.classList.add('out'); setTimeout(() => t.remove(), 300); };
  // Un clic la ferme tout de suite ; une erreur est annoncée sans attendre par les lecteurs d'écran
  const t = h('div', { class: 'toast ' + kind, role: kind === 'err' ? 'alert' : null, onclick: out }, text);
  box.append(t);
  while (box.children.length > 3) box.firstChild.remove();
  setTimeout(out, kind === 'err' ? 6000 : 2600);
}

// ---------- Navigation ----------

let settleTimer = 0;
function showTab(name) {
  if (!$(name) || document.querySelector(`nav [data-tab="${name}"]`)?.hidden) name = 'home';
  // Entrées en cascade à l'ouverture d'une page seulement (pas à chaque actualisation)
  document.body.classList.remove('settled');
  clearTimeout(settleTimer);
  settleTimer = setTimeout(() => document.body.classList.add('settled'), 900);
  const old = document.querySelector('nav button.on'), from = old?.getBoundingClientRect?.();
  for (const b of document.querySelectorAll('nav [data-tab]')) {
    b.classList.toggle('on', b.dataset.tab === name);
    if (b.dataset.tab === name) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
  }
  if (old && old.dataset.tab !== name) liquidMove(document.querySelector(`nav [data-tab="${CSS.escape(name)}"]`), from);
  for (const sec of document.querySelectorAll('main > section')) sec.hidden = sec.id !== name;
  try { localStorage.setItem('tab', name); } catch {}
  if (typeof kbRecord === 'function') { kbRecord(false); msRecord(false); }
  if (name === 'options') {
    renderOptions(); bgLoad();
    // État du service OpenRGB (mémoire et carte mère), relu à l'ouverture des options
    if (typeof openrgbPoll === 'function') openrgbPoll().then(() => { if (!$('options').hidden) renderOptions(); });
  }
  if (name === 'slim') renderSlim();
  // Températures : lecture immédiate puis toutes les 2 s tant que la page reste ouverte (js/sensors.js)
  if (name === 'temps' && typeof sensorsPoll === 'function') sensorsPoll();
  if (name === 'programs' && typeof programsOpen === 'function') programsOpen();
  // Optimisation : diagnostic, GPU, Mode Expert et Watchdog (js/tune.js)
  if (name === 'tune' && typeof tuneOpen === 'function') tuneOpen();
  refreshHome();
}
for (const b of document.querySelectorAll('nav [data-tab]')) b.onclick = () => showTab(b.dataset.tab);

// Fenêtre étroite : la barre latérale ne garde que les icônes. Chaque bouton reçoit alors son nom en
// infobulle (et pour les lecteurs d'écran), sinon deux souris ne se distinguent plus.
const navNarrow = matchMedia('(max-width: 760px)');
function navTitles() {
  for (const b of document.querySelectorAll('nav button:not(.pending)')) {
    const nl = b.querySelector('.nl');
    if (!nl) continue;
    const text = [nl.firstChild?.textContent, nl.querySelector('small')?.textContent].map(t => (t || '').trim()).filter(Boolean).join(' · ');
    if (!navNarrow.matches) { if (b.dataset.navTitle) { b.removeAttribute('title'); delete b.dataset.navTitle; } }
    else if (b.title !== text) { b.title = text; b.dataset.navTitle = '1'; }
  }
}
navNarrow.addEventListener('change', navTitles);

// ---------- Analyse (logiciels constructeurs, appareils branchés) ----------

let report = null;
let journal = [];   // logiciels allégés : actions faites, état d'avant, mémoire avant / après
let scanning = false;

async function rescan() {
  if (!NATIVE || scanning) return;
  scanning = true;
  document.body.classList.add('scanning');
  $('rescan').disabled = true;
  setStatus('slimStatus', 'Analyse…');
  let timeout;
  try {
    // Garde-fou : l'analyse a ses propres délais côté Rust, mais l'écran ne doit jamais tourner à l'infini
    const late = new Promise((_, no) => { timeout = setTimeout(() => no(new Error('l’analyse ne répond pas (plus de 60 s)')), 60000); });
    [report, journal] = await Promise.race([Promise.all([nativeInvoke('scan'), nativeInvoke('slim_journal')]), late]);
    setStatus('slimStatus', '');
    $('copyReport').disabled = false;
  } catch (e) {
    console.error('[PeriphHub]', e);
    setStatus('slimStatus', 'Analyse impossible : ' + e, 'err');
  } finally {
    clearTimeout(timeout);
    scanning = false;
    document.body.classList.remove('scanning');
    $('rescan').disabled = false;
  }
  applyReport();
  // Appareil que seul OpenRGB sait piloter : OpenRGB livré lancé tout de suite (sinon au relevé suivant)
  if (typeof openrgbPoll === 'function') openrgbPoll();
}

// Résultat de l'analyse → barre latérale, page d'allègement, accueil
function applyReport() {
  // Appareils pris en charge détectés : leur page apparaît dans la barre latérale
  for (const d of report?.devices || []) {
    const tab = PLUGIN_TAB[d.plugin];
    if (tab && d.status !== 'unknown') document.querySelector(`nav [data-tab="${tab}"]`).hidden = false;
  }
  if (!$('slim').hidden) renderSlim();
  refreshHome();
}

// Changer de langue recharge l'interface (i18n.js) : l'analyse qui vient d'être faite est gardée
// le temps du rechargement au lieu d'être refaite. sessionStorage disparaît à la fermeture de PeriphHub.
function keepScan() {
  if (!report || scanning) return;
  try { sessionStorage.setItem('scanKept', JSON.stringify({ at: Date.now(), report, journal })); } catch {}
}
function keptScan() {
  let k = null;
  try { k = JSON.parse(sessionStorage.getItem('scanKept')); sessionStorage.removeItem('scanKept'); } catch {}
  return k?.report && Date.now() - k.at < 60000 ? k : null;
}

// Appareils qui ont des réglages (le reste : hubs, puces internes, webcams…)
const interesting = d => d.status !== 'unknown' || ['souris', 'clavier', 'casque', 'manette', 'rgb', 'refroidissement', 'mixte'].includes(d.kind);
// Détectés mais sans page dans PeriphHub
var undetected = () => (report?.devices || []).filter(d => interesting(d) && !(PLUGIN_TAB[d.plugin] && d.status !== 'unknown') && !driverHas(d.vid, d.pid));

// ---------- Accueil ----------

function meter(pct) {
  return h('div', { class: 'meter' + (pct <= 10 ? ' crit' : pct <= 25 ? ' low' : '') }, h('i', { style: `width:${Math.max(2, Math.min(100, pct))}%` }));
}

function tile(tab, name, live, state, stats, extra) {
  return h('button', { class: 'tile' + (live ? ' live' : ''), onclick: () => showTab(tab) },
    h('div', { class: 'thead' }, h('div', { class: 'tico' }, navIcon(tab)),
      h('div', { class: 'tmain' }, h('div', { class: 'tname' }, name), h('div', { class: 'tstate' }, h('span', { class: 'led' }), state))),
    stats?.length ? h('div', { class: 'tstats' }, stats.map(([l, v]) => h('div', { class: 'tstat' }, h('span', {}, l), h('strong', {}, v)))) : null,
    extra || null);
}

function deviceTiles() {
  const title = tab => $(tab + 'Title').textContent;
  const shown = tab => !document.querySelector(`nav [data-tab="${tab}"]`).hidden;
  const waiting = id => $(id).textContent;
  const tiles = [];
  const ms = mouse?.decode?.();
  const bat = mouse?.info?.battery;
  if (mouse || shown('mouse')) tiles.push(tile('mouse', title('mouse'), !!mouse, mouse ? 'Connectée' : waiting('mouseStatus'),
    mouse ? [['Batterie', bat ? bat.level + ' %' + (bat.charging ? ' ⚡' : '') : '—'], ['DPI', ms?.dpis?.[ms.currentDpiStage] ?? '—'],
      ['Fréquence', ms?.reportRate ? ms.reportRate + ' Hz' : '—']] : null,
    bat ? meter(bat.level) : null));
  if (kb || shown('keyboard')) {
    const macros = kb?.macros ? kb.macros.filter(m => m && m.length).length : 0;
    const rt = kb?.rt ? kb.rt.filter(r => r?.on).length : 0;
    tiles.push(tile('keyboard', title('keyboard'), !!kb, kb ? 'Connecté' : waiting('kbStatus'),
      kb ? [['Macros', String(macros)], ['Rapid trigger', rt ? plural(rt, 'touche', 'touches') : 'désactivé']] : null));
  }
  const hb = hs?.state?.battery;
  if (hs || shown('headset')) tiles.push(tile('headset', title('headset'), !!hs, hs ? (hs.state?.charging ? 'Connecté · en charge' : 'Connecté') : waiting('hsStatus'),
    hs ? [['Batterie', hb != null ? hb + ' %' : '—'], ['Retour micro', hs.state?.sidetone ? 'activé' : 'coupé'], ['Firmware', hs.state?.fw || '—']] : null,
    hb != null ? meter(hb) : null));
  if (rgb || shown('rgb')) tiles.push(tile('rgb', title('rgb'), !!rgb, rgb ? 'Connecté' : waiting('rgbStatus')));
  return tiles.concat(driverTiles());
}

// Mémoire libérée : mesurée juste avant et juste après chaque allègement
const gained = () => journal.reduce((s, l) => s + Math.max(0, l.before_bytes - l.after_bytes), 0);

// Compteur qui monte jusqu'à la valeur, à l'ouverture de la page seulement
function countUp(el, bytes, force = false) {
  if ((!force && document.body.classList.contains('settled')) || matchMedia('(prefers-reduced-motion: reduce)').matches || !bytes) return el;
  const t0 = performance.now(), dur = 700;
  const step = t => {
    const k = Math.max(0, Math.min(1, (t - t0) / dur));
    el.textContent = mo(bytes * (1 - Math.pow(1 - k, 3)));
    if (k < 1) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
  return el;
}

// Petites icônes au trait (cartes de l'accueil et de l'allègement)
const PICT = {
  search: 'M11 4a7 7 0 1 1 0 14 7 7 0 0 1 0-14zM20 20l-4-4',
  heavy: 'M3 7h18v9H3zM7 16v3M11 16v3M15 16v3M19 16v3M7.5 10.5v2M12 10.5v2M16.5 10.5v2',
  light: 'M20 6 9 17l-5-5',
  pause: 'M8 5v14M16 5v14',
  undo: 'M9 14 4 9l5-5M4 9h11a5 5 0 0 1 0 10h-3',
  apps: 'M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h6v6h-6z',
};
function pict(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  p.setAttribute('d', PICT[name]);
  svg.append(p);
  return svg;
}

// Appareils connectés, pour l'orbite de l'accueil (une bulle chacun, six au plus)
const liveKinds = () => [mouse && 'souris', kb && 'clavier', hs && 'casque', rgb && 'rgb', ...drvDevices().map(i => i.kind)].filter(Boolean).slice(0, 6);
// Le logo au centre, les appareils autour : décor, tout est écrit dans les cartes juste en dessous
function orb() {
  const kinds = liveKinds();
  return h('div', { class: 'orb', 'aria-hidden': 'true' }, h('span', { class: 'orbring' }), document.querySelector('.brand .mark')?.cloneNode(true),
    kinds.map((k, i) => h('span', { class: 'orbdev', style: `--a:${Math.round(-50 + i * 360 / kinds.length)}deg` }, kindIcon(k))));
}

// Accueil : l'état du PC en une phrase, et un seul bouton
function pcCard() {
  const r = report;
  if (!r) return h('div', { class: 'pcard big wait' },
    h('div', { class: 'pctext' }, h('div', { class: 'pctitle' }, NATIVE ? 'Analyse de votre PC…' : 'L’analyse ne fonctionne que dans l’appli PeriphHub.'),
      NATIVE ? h('div', { class: 'pbar-ind' }) : null), orb());
  const running = r.vendors.filter(v => v.bytes > 0);
  const freed = gained() > 0 ? h('div', { class: 'gain' }, `${mo(gained())} libérés grâce à l’allègement`) : null;
  if (!running.length) return h('div', { class: 'pcard big' },
    h('div', { class: 'pctext' }, h('div', { class: 'pctitle' }, 'Votre PC est léger'),
      h('div', { class: 'muted small' }, 'Aucun logiciel de marque ne tourne en fond pour rien.'), freed), orb());
  return h('div', { class: 'pcard big' },
    h('div', { class: 'pctext' },
      h('div', { class: 'pctitle' }, countUp(h('b', {}, mo(r.vendor_bytes)), r.vendor_bytes), ' ', 'de mémoire prise en fond'),
      h('div', { class: 'muted small' }, `Par : ${running.map(v => v.name).join(', ')}`), freed,
      h('button', { class: 'lg', onclick: () => showTab('slim') }, 'Alléger mon PC')), orb());
}

// Allègement expliqué simplement (3 étapes courtes, réversible en 1 clic)
function slimExplain(openByDefault = false) {
  const step = (icon, title, text) => h('div', { class: 'xstep' }, h('div', { class: 'xico' }, pict(icon)), h('strong', {}, title), h('p', {}, text));
  const steps = h('div', { class: 'explain' },
    step('heavy', 'Ferme le superflu', 'Coupe les logiciels de marque qui tournent en fond et consomment de la RAM.'),
    step('pause', 'Garde vos réglages', 'Les réglages enregistrés dans vos appareils continuent de fonctionner normalement.'),
    step('undo', '100 % réversible', 'Rien n’est désinstallé : « Annuler » ou « Ouvrir » remet tout en un clic.'));
  return h('details', { class: 'compact-more slimhelp', open: openByDefault },
    h('summary', {}, h('span', {}, 'Comment fonctionne l’allègement ?'),
      h('span', { class: 'muted small', style: 'font-weight:400' }, 'Sans désinstaller · réversible en 1 clic')),
    steps);
}

function ramHero() {
  const r = report;
  if (!r) return h('div', { class: 'pcard wait' }, h('div', { class: 'pcico' }, pict('search')),
    h('div', { class: 'pctext' }, h('div', { class: 'pctitle' }, NATIVE ? 'Analyse de votre PC…' : 'L’analyse ne fonctionne que dans l’appli PeriphHub.'),
      NATIVE ? h('div', { class: 'pbar-ind' }) : null));
  const running = r.vendors.filter(v => v.bytes > 0);
  const canSlim = slimmable();
  const max = Math.max(r.vendor_bytes, r.periphhub_bytes, 1);
  const bar = (cls, label, bytes) => h('div', { class: 'hbar ' + cls },
    h('div', { class: 'hbl' }, h('span', {}, label), h('strong', {}, mo(bytes))),
    h('div', { class: 'htrack' }, h('i', { style: `width:${Math.max(1.5, bytes / max * 100)}%` })));
  return h('div', { class: 'hero slimhero' },
    h('div', { class: 'hleft' },
      h('div', { class: 'hlabel' }, 'Logiciels de marque en fond'),
      countUp(h('div', { class: 'hvalue' + (r.vendor_bytes ? '' : ' zero') }, mo(r.vendor_bytes)), r.vendor_bytes),
      h('div', { class: 'muted small' }, running.length
        ? `${plural(running.length, 'logiciel ouvert', 'logiciels ouverts')} : ${running.map(v => v.name).join(', ')}.`
        : 'Votre PC est léger : aucun logiciel constructeur ne tourne en fond.'),
      gained() > 0 ? h('div', { class: 'gain' }, `${mo(gained())} libérés grâce à l’allègement`) : null,
      canSlim.length > 1 && !$('slim').hidden ? h('button', { class: 'cta', onclick: slimAll }, `Tout alléger (${canSlim.length})`) : null,
      running.length && $('slim').hidden ? h('button', { class: 'cta', onclick: () => showTab('slim') }, 'Voir comment alléger') : null),
    h('div', { class: 'hright' },
      bar('vendor', 'Logiciels de marque', r.vendor_bytes),
      bar('self', 'PeriphHub', r.periphhub_bytes),
      h('div', { class: 'muted small' }, 'Mémoire privée en cours d’utilisation.')));
}

const STATUS = { supported: 'Pris en charge', experimental: 'Expérimental', partial: 'En partie', planned: 'Bientôt', rgb: 'Éclairage via OpenRGB',
  known: 'Reconnu, pas encore réglable', unknown: 'Pas encore pris en charge' };

// Configurateurs web officiels (seulement ceux dont l'adresse est sûre)
const WEB_TOOL = { '31E3': 'wootility.io', '03EB': 'wootility.io', '3434': 'launcher.keychron.com' };

// Ce que l'utilisateur peut faire pour un appareil que PeriphHub ne règle pas (encore)
function deviceHint(d, text) {
  return [h('div', { class: 'muted small device-message' }, text), deviceTool(d), d.status === 'rgb' ? orgbTool() : '', d.status === 'rgb' && typeof orgbAdminRow === 'function' ? orgbAdminRow() : ''];
}

function deviceTool(d) {
  const web = WEB_TOOL[d.vid] || (d.plugin === 'via' ? 'usevia.app' : '');
  // Phrase à part : chaque nœud texte est traduit séparément
  return web ? h('div', { class: 'muted small' }, `Réglages aussi possibles sur ${web}, le configurateur officiel dans le navigateur.`) : '';
}

// OpenRGB : installé ? lancé avec son serveur ? Bouton pour le lancer comme il faut
function orgbTool() {
  if (!NATIVE) return '';
  const box = h('div', { class: 'muted small' });
  // Dernier état connu (openrgbPoll, js/drivers/openrgb.js) : l'accueil est redessiné souvent, et chaque
  // openrgb_info relit la liste des processus et l'empreinte du service
  const known = typeof orgbSvc !== 'undefined' && orgbSvc ? Promise.resolve(orgbSvc) : nativeInvoke('openrgb_info');
  known.then(st => {
    if (st.server) return box.replaceChildren('OpenRGB est lancé avec son serveur : son éclairage apparaît dans l’onglet Éclairage.');
    if (!st.installed) return box.replaceChildren('OpenRGB (livré avec PeriphHub) est introuvable : réinstallez PeriphHub.');
    if (st.ours) return box.replaceChildren('OpenRGB démarre (détection des appareils, quelques secondes)…');
    const btn = h('button', { class: 'mini', onclick: async () => {
      btn.disabled = true; btn.textContent = 'Lancement…';
      try {
        await nativeInvoke('openrgb_launch');
        try { localStorage.setItem('orgbAuto', 'on'); } catch {} // relancé tout seul les fois suivantes
        await openrgbPoll();
        toast('OpenRGB lancé avec son serveur.', 'ok');
        box.replaceChildren('OpenRGB est lancé avec son serveur : son éclairage apparaît dans l’onglet Éclairage.');
      } catch (e) { toast(String(e.message || e), 'err'); btn.disabled = false; btn.textContent = 'Lancer OpenRGB'; }
    } }, 'Lancer OpenRGB');
    box.replaceChildren(h('span', {}, st.running ? 'OpenRGB est ouvert, mais sans son serveur. ' : st.bundled ? 'OpenRGB (livré avec PeriphHub) est arrêté. ' : 'OpenRGB est installé mais fermé. '), btn);
  }).catch(() => {});
  return box;
}

// Appareil standard : inconnu des catalogues et sans page HID constructeur (≥ 0xFF00, où passent
// presque tous les protocoles de réglage) → Windows le gère seul, rien à corriger côté PeriphHub
function diagStandard(d) { return d.status === 'unknown' && d.vendor_page === false; }

const deviceId = d => (d.vid + ':' + d.pid).toUpperCase();
// Rien tant que d'autres pilotes sont encore à l'essai : « Connexion impossible » s'affichait avant la fin
const lastDeviceError = d => (drvTrying.has(deviceId(d)) ? undefined : drvErrors.get(deviceId(d))?.at(-1));
const awaitingDriver = d => ['experimental', 'supported', 'partial'].includes(d.status);
// « Connexion en cours » : le temps des premiers essais seulement. Sans réponse ni échec (appareil que Windows
// ne laisse pas ouvrir), il rejoint la liste des autres appareils au lieu de tourner sans fin
const joinSince = new Map();
function joiningDriver(d, now = Date.now()) {
  const id = deviceId(d);
  if (!joinSince.has(id)) joinSince.set(id, now);
  return awaitingDriver(d) && !lastDeviceError(d) && (drvTrying.has(id) || now - joinSince.get(id) < 20000);
}

const DEV_ASLEEP = /récepteur trouvé, aucun appareil allumé|\ben veille\b|\basleep\b|out of range|\bis (?:off|sleeping)\b/i;
const DEV_SILENT = /ne répond pas|aucune réponse|délai .*expiré|timeout|timed out|\bno (?:answer|response|reply)\b|did not (?:answer|respond|reply)|not responding/i;

function deviceSummary(d, error) {
  if (diagStandard(d)) return ['Appareil standard', 'Utilisable avec les réglages de Windows.', 'unknown'];
  if (awaitingDriver(d)) {
    if (!error) return ['Connexion en attente', 'PeriphHub essaie de joindre l’appareil.', 'partial'];
    // Les pilotes OpenMouse répondent en anglais (« got no answer — the mouse may be asleep or out of range »)
    if (DEV_ASLEEP.test(error)) {
      return ['Appareil en veille', 'Bougez la souris ou appuyez sur une touche pour le réveiller.', 'experimental'];
    }
    if (/aucun pilote ne correspond à ses interfaces/i.test(error)) {
      return ['Interface non reconnue', 'Essayez le câble USB ou le récepteur fourni avec l’appareil.', 'experimental'];
    }
    if (DEV_SILENT.test(error)) {
      return ['Appareil sans réponse', 'Réveillez ou rebranchez l’appareil, puis cliquez sur Actualiser.', 'experimental'];
    }
    return ['Connexion impossible', 'Fermez le logiciel du fabricant, puis rebranchez l’appareil et cliquez sur Actualiser.', 'experimental'];
  }
  if (d.status === 'rgb') return [STATUS.rgb, 'Ouvrez Éclairage pour régler les couleurs.', 'rgb'];
  if (d.status === 'planned') return [STATUS.planned, 'Utilisez le logiciel du fabricant pour le régler.', 'planned'];
  return [STATUS[d.status] || d.status, 'Utilisez le logiciel du fabricant pour le régler.', 'unknown'];
}

const searchKey = text => text.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

let inventorySignature = '';
function renderInventory(others) {
  const host = $('homeInventory');
  host.hidden = !others.length;
  if (!others.length) { inventorySignature = ''; if (host.firstChild) host.replaceChildren(); return; }

  const signature = JSON.stringify(others.map(d => [d, lastDeviceError(d)]));
  if (signature === inventorySignature) return;
  const previous = $('othersBox');
  const open = previous?.open ?? others.some(d => ['experimental', 'supported', 'partial'].includes(d.status));
  const previousSearch = $('deviceSearch');
  const focusedSearch = !!previousSearch && document.activeElement === previousSearch;
  const search = h('input', { id: 'deviceSearch', type: 'search', placeholder: 'Nom ou fabricant', oninput: filter });
  search.value = previousSearch?.value || '';
  const empty = h('p', { class: 'muted small', role: 'status', hidden: true }, 'Aucun appareil ne correspond à la recherche.');
  const keys = others.map(d => searchKey([d.product, d.catalog_name, d.brand, d.manufacturer,
    d.vid + ':' + d.pid, d.vid + d.pid, d.vid + ' ' + d.pid].filter(Boolean).join(' ')));
  const rows = others.map(d => {
    const id = deviceId(d);
    const name = d.catalog_name || d.product || `Appareil ${id}`;
    const error = lastDeviceError(d);
    const [status, hint, tone] = deviceSummary(d, error);
    return h('article', { class: 'dev', id: 'dev-' + id.replace(':', '') },
      h('div', { class: 'tico', 'aria-hidden': 'true' }, kindIcon(d.kind)),
      h('div', { class: 'dmain' },
        h('div', { class: 'device-heading' }, h('div', { class: 'dname' }, name),
          h('span', { class: 'chip ' + tone }, status)),
        h('div', { class: 'muted small device-meta' }, [d.brand || d.manufacturer || 'Fabricant inconnu',
          tx(KIND_NAME[d.kind] || d.kind), id].join(' · ')),
        d.units > 1 ? h('div', { class: 'muted small' }, `${d.units} exemplaires détectés`) : null,
        ...deviceHint(d, hint),
        error ? h('details', { class: 'device-error' }, h('summary', {}, 'Détails techniques'),
          h('div', { class: 'muted small' }, error)) : null),
      NATIVE ? h('div', { class: 'dside' },
        h('button', { class: 'mini ghost', 'data-device-report': true, onclick: () => diagDialog(id) }, 'Aide')) : null);
  });
  function filter() {
    const query = searchKey(search.value.trim());
    let visible = 0;
    rows.forEach((row, index) => {
      row.hidden = !keys[index].includes(query);
      if (!row.hidden) visible++;
    });
    empty.hidden = visible > 0;
  }
  host.replaceChildren(h('details', { class: 'more', id: 'othersBox', open },
    h('summary', {}, 'Autres appareils détectés', h('span', { class: 'muted small' }, String(others.length))),
    h('label', { class: 'device-search', for: 'deviceSearch' }, 'Rechercher un appareil', search),
    empty, h('div', { class: 'devlist' }, rows)));
  filter();
  inventorySignature = signature;
  if (focusedSearch) search.focus({ preventScroll: true });
}

// Souris, clavier, casque ou manette qu'un pilote de PeriphHub connaît mais qui n'est pas (encore) connecté :
// gardé dans « Mes appareils », point orange, au lieu de disparaître de la barre latérale. Le clic mène à
// sa fiche sur l'accueil (pourquoi, que faire, Signaler). Retiré dès qu'un pilote le prend.
function pendingNav(others) {
  const want = new Map(others
    .filter(d => ['experimental', 'supported', 'partial'].includes(d.status) && ['souris', 'clavier', 'casque', 'manette'].includes(d.kind))
    .map(d => [(d.vid + d.pid).toUpperCase(), d]));
  for (const b of document.querySelectorAll('nav .pending')) if (!want.has(b.dataset.pending)) b.remove();
  for (const [id, d] of want) {
    if (document.querySelector(`nav [data-pending="${id}"]`)) continue;
    const tab = KIND_TAB[d.kind];
    const icon = tab ? document.querySelector(`nav [data-tab="${tab}"] svg`)?.cloneNode(true) : kindIcon(d.kind);
    const name = d.product || d.catalog_name || `${d.vid}:${d.pid}`;
    document.querySelector('nav .nfoot').before(h('button', { class: 'pending', 'data-pending': id, title: name + ' · ' + 'Détecté, pas encore connecté : voir pourquoi',
      onclick: () => {
        showTab('home');
        const details = $('othersBox');
        if (!details) return;
        details.open = true;
        const search = $('deviceSearch');
        search.value = '';
        search.dispatchEvent(new Event('input'));
        const row = $('dev-' + id);
        row?.querySelector('[data-device-report]')?.focus({ preventScroll: true });
        row?.scrollIntoView({ block: 'nearest' });
      } },
      icon || '', h('span', { class: 'nl' }, (KIND_NAME?.[d.kind] || d.kind[0].toUpperCase() + d.kind.slice(1)), h('small', { title: name }, name + ' · détecté')),
      h('span', { class: 'dot warn' })));
  }
}

let homePcSignature;
function renderHomePc() {
  const signature = JSON.stringify([liveKinds(), report && [report.vendor_bytes, report.vendors.filter(v => v.bytes > 0).map(v => v.name), gained()]]);
  if (signature === homePcSignature) return;
  homePcSignature = signature;
  $('homePc').replaceChildren(pcCard());
}

function refreshHome() {
  const sub = (id, t) => { const e = $(id); if (e && e.textContent !== t) e.textContent = t; };
  const ms = mouse?.decode?.();
  const bat = mouse?.info?.battery;
  sub('mouseSub', mouse ? [bat ? bat.level + ' %' : null, ms?.dpis?.[ms.currentDpiStage] ? ms.dpis[ms.currentDpiStage] + ' DPI' : null].filter(Boolean).join(' · ') || 'Connectée' : 'Non connectée');
  sub('kbSub', kb ? 'Connecté' : 'Non connecté');
  const hb = hs?.state?.battery;
  sub('hsSub', hs ? (hb != null ? hb + ' %' + (hs.state.charging ? ' · en charge' : '') : 'Connecté') : 'Non connecté');
  sub('rgbSub', rgb ? 'Connecté' : 'Carte mère');
  const others = undetected();
  pendingNav(others);
  navTitles();
  $('devGroup').hidden = !drvDevices().length && !document.querySelector('nav .pending')
    && ![...document.querySelectorAll('nav [data-tab]')].some(b => PLUGIN_TAB_VALUES.has(b.dataset.tab) && !b.hidden);
  if (NATIVE) {
    const batteries = batteryList();
    bgTipSync(batteries);
    taskbarSync(batteries);
    batAlerts(batteries);
  }
  if (report) {
    sub('slimSub', report.vendor_bytes ? mo(report.vendor_bytes) + ' en fond' : 'Rien à alléger');
    const n = report.vendors.filter(v => v.bytes > 0).length;
    $('slimBadge').hidden = !n;
    $('slimBadge').textContent = n;
  }
  if ($('home').hidden) return;

  const tiles = deviceTiles();
  // Aucun appareil prêt : ceux qu'un pilote est en train de joindre sont annoncés comme tels, pas comme un échec
  const joining = tiles.length ? [] : others.filter(d => joiningDriver(d));
  renderInventory(others.filter(d => !joining.includes(d)));
  const live = [mouse, kb, hs, rgb].filter(Boolean).length + drvDevices().length;
  sub('homeLead', live ? plural(live, 'appareil disponible', 'appareils disponibles') : 'Vos appareils et votre PC, en un coup d’œil.');
  renderHomePc();
  $('homeBody').replaceChildren(...[
    hidBlockedNotice(),
    h('section', { class: 'block' },
      h('div', { class: 'bhead' }, h('h3', {}, 'Mes appareils'),
        tiles.length ? h('span', { class: 'muted small' }, 'Cliquez sur un appareil pour le régler') : null),
      tiles.length ? h('div', { class: 'tiles' }, tiles)
        : h('div', { class: 'empty' }, !report ? loading('Recherche des appareils…')
          : joining.length ? h('div', { class: 'joining' }, h('div', { class: 'spin', 'aria-hidden': 'true' }),
            h('div', {}, h('strong', {}, joining.map(d => d.catalog_name || d.product || 'Appareil').join(', ')),
              h('div', { class: 'muted small' }, 'Connexion en cours… Bougez la souris ou appuyez sur une touche si l’appareil est en veille.')))
          : others.length ? 'Aucun de vos appareils n’est encore réglable ici. Ceux que PeriphHub a trouvés sont juste en dessous.'
          : 'Aucun appareil pris en charge n’est branché. Branchez-en un : il apparaît ici tout seul.')),
    diagAsk(),
    typeof confirmAsk === 'function' ? confirmAsk() : null,
    typeof orgbBoardHint === 'function' ? orgbBoardHint() : null,
  ].filter(Boolean));
  const diagnostics = $('homeDiagnostics');
  diagnostics.hidden = !NATIVE || !report;
  if (diagnostics.hidden) return;
  if (!diagnostics.firstChild) diagnostics.append(h('div', { class: 'homediag' },
      h('span', { class: 'muted small' }, 'Un appareil manque ou ne marche pas ?'),
      h('button', { class: 'mini ghost', 'data-diag-issue': true, onclick: () => diagDialog() }, 'Obtenir de l’aide')));
  const help = diagnostics.querySelector('[data-diag-issue]');
  help.disabled = diagBusy;
  const label = tx(diagBusy ? 'Envoi…' : 'Obtenir de l’aide');
  if (help.textContent !== label) help.textContent = label;
}

// Un périphérique USB bloque Windows : on l'explique au lieu de chercher indéfiniment
navigator.hid?.addEventListener('blocked', () => refreshHome());
function hidBlockedNotice() {
  if (!report?.hid_blocked && !nativeHid.blocked) return null;
  return h('div', { class: 'notice warn' },
    h('strong', {}, 'Un périphérique USB ne répond pas à Windows'),
    h('p', { class: 'muted small' }, 'Windows reste bloqué en interrogeant l’un de vos appareils, donc PeriphHub ne peut pas lister les autres. '
      + 'Débranchez vos appareils un par un (dongles sans fil, manettes, casques, hubs) jusqu’à ce que ce message disparaisse : '
      + 'le dernier débranché est le coupable. Un redémarrage du PC règle souvent le problème.'),
    h('p', { class: 'muted small' }, 'PeriphHub réessaie tout seul toutes les 30 secondes.'));
}

// ---------- Mises à jour (version GitHub ; celle du Store est mise à jour par le Store) ----------
// Une nouvelle version doit être la première chose qu'on voit :
//  - la dernière version trouvée est gardée d'un lancement à l'autre (localStorage « updKnown ») et
//    affichée dès l'ouverture, sans attendre GitHub ; la vérification part tout de suite au lancement ;
//  - bandeau en haut de TOUTES les pages (#updBar) tant qu'elle n'est pas installée ;
//  - fenêtre « Mise à jour disponible » dès qu'une version est trouvée, même si PeriphHub est déjà
//    ouvert, puis à chaque réouverture tant qu'elle n'est pas installée (au plus toutes les 10 min) ;
//    si une autre fenêtre est déjà ouverte, elle attend sa fermeture ;
//  - pastille rouge sur « Accueil », sur l'icône près de l'horloge et dans la barre des tâches ;
//  - fenêtre fermée : notification Windows (une par version), entrée « Installer » dans le menu de
//    l'icône et infobulle. Vérifié toutes les 10 min, et dès qu'on revient sur la fenêtre.

let upd = null; // dernier résultat de update_check (ou version retenue du lancement précédent)
let updBusy = false;
let updTriedAt = 0;     // dernière vérification lancée
let updNextAt = 0;      // prochaine vérification automatique
let updAskedAt = 0;     // dernière fois que la fenêtre de mise à jour a été montrée
let updAskedFor = null; // … et pour quelle version
let updDlg = null;      // fenêtre de mise à jour ouverte
let updWait = 0;        // nouvel essai quand une autre fenêtre occupe l'écran
let updProg = null;     // installation en cours : { text, pct }
const autoUpdate = () => { try { return localStorage.getItem('autoUpdate') !== 'off'; } catch { return true; } };

// « 1.10.0 » est plus récent que « 1.9.2 » (comparaison nombre par nombre)
function verNewer(a, b) {
  const p = v => String(v || '').split(/[.+-]/).slice(0, 3).map(n => parseInt(n, 10) || 0);
  const x = p(a), y = p(b);
  for (let i = 0; i < 3; i++) if (x[i] !== y[i]) return x[i] > y[i];
  return false;
}

function updRemember() {
  try {
    if (upd?.available) localStorage.setItem('updKnown', JSON.stringify({ version: upd.version, notes: String(upd.notes || '').slice(0, 6000) }));
    else if (upd) localStorage.removeItem('updKnown');
  } catch {}
}

// Au lancement : la mise à jour vue la dernière fois s'affiche aussitôt (GitHub confirme ensuite)
async function updRestore() {
  if (!NATIVE || !autoUpdate()) return;
  let k = null;
  try { k = JSON.parse(localStorage.getItem('updKnown') || 'null'); } catch {}
  if (!k?.version) return;
  const cur = await window.__TAURI__.app.getVersion().catch(() => null);
  if (!cur || !verNewer(k.version, cur)) { try { localStorage.removeItem('updKnown'); } catch {} return; }
  if (upd) return; // la vérification a déjà répondu
  upd = { available: true, version: k.version, current: cur, notes: k.notes, remembered: true };
  updShow();
}

async function checkUpdate(manual = false) {
  if (!NATIVE || updBusy || updProg) return;
  updBusy = true;
  updTriedAt = Date.now();
  updNextAt = updTriedAt + 2 * 60000; // sans réponse (hors ligne) : nouvel essai bientôt
  const before = JSON.stringify(upd);
  try {
    upd = await nativeInvoke('update_check');
    updNextAt = Date.now() + (upd.every || 600) * 1000;
    updRemember();
    // Fenêtre fermée (PeriphHub près de l'horloge, démarré avec Windows) : une notification par
    // nouvelle version, sinon personne ne la verrait
    let told = null;
    try { told = localStorage.getItem('updTold'); } catch {}
    if (upd.available && document.hidden && told !== upd.version) {
      try { localStorage.setItem('updTold', upd.version); } catch {}
      nativeInvoke('notify_show', { title: tx(`PeriphHub ${upd.version} est disponible`),
        body: tx('Ouvrez PeriphHub pour l’installer en un clic, vos réglages sont conservés.') }).catch(() => {});
    }
    if (manual && !upd.available) toast(upd.store ? 'Mises à jour assurées par le Microsoft Store' : 'PeriphHub est à jour');
    if (manual && upd.available) updAskedFor = null; // vérification demandée : la fenêtre s'ouvre
  } catch (e) {
    if (manual) toast('Vérification impossible : ' + e, 'err');
  } finally {
    updBusy = false;
  }
  // Rien de nouveau : les pages ne sont pas redessinées sous la souris
  if (manual || JSON.stringify(upd) !== before) updShow();
  else updAsk();
}

const updTick = () => { if (autoUpdate() && Date.now() >= updNextAt) checkUpdate(); };
const updBack = () => { if (autoUpdate() && Date.now() - updTriedAt > 60000) checkUpdate(); };

// Bandeau, accueil, icône, options et (fenêtre visible) la fenêtre de mise à jour
function updShow() {
  updBar();
  refreshHome();
  bgSync(); // menu et infobulle de l'icône
  if (!$('options').hidden) renderOptions();
  updAsk();
}

// Nouvelle version : tout de suite. Déjà montrée (« Plus tard ») : seulement en rouvrant PeriphHub
function updAsk(force = false, reopened = false) {
  if (!upd?.available || document.hidden || updDlg) return;
  if (!force) {
    if (updAskedFor === upd.version && !(reopened && Date.now() - updAskedAt > 10 * 60000)) return;
    clearTimeout(updWait);
    if (document.querySelector('.overlay')) { updWait = setTimeout(() => updAsk(false, reopened), 3000); return; }
  }
  clearTimeout(updWait);
  updAskedAt = Date.now();
  updAskedFor = upd.version;
  updDialog();
}

// Notes de version (CHANGELOG.md) en texte simple : listes « - » → puces, sans les **gras**. Le
// paragraphe « *In English: …* » remplace les notes (en français) quand l'interface est en anglais.
function updNotes(text) {
  const paras = String(text || '').replace(/\r/g, '').split(/\n\s*\n/);
  const en = paras.find(p => /^\s*\*In English:/.test(p));
  if (en && LANG !== 'fr') return [en.replace(/\s+/g, ' ').trim().replace(/^\*In English:\s*/, '').replace(/\*$/, '')];
  const items = [];
  for (const para of paras) {
    if (para === en) continue;
    for (const raw of para.split('\n')) {
      const l = raw.replace(/\*\*([^*]+)\*\*/g, '$1').replace(/`([^`]+)`/g, '$1');
      if (!l.trim() || /^\s*#/.test(l)) continue;
      if (/^\s*[-*] /.test(l)) items.push(l.replace(/^\s*[-*] /, ''));
      else if (items.length && /^\s{2,}/.test(l)) items[items.length - 1] += ' ' + l.trim();
      else items.push(l.trim());
    }
  }
  return items.slice(0, 12);
}

function updDialog() {
  const notes = updNotes(upd.notes);
  const m = modal(h('div', { class: 'upddlg' },
    h('div', { class: 'updhero' }, h('span', { class: 'updicon', 'aria-hidden': 'true' }, svgUpd()),
      h('div', {}, h('h3', {}, 'Une mise à jour est disponible'),
        h('div', { class: 'muted small' }, upd.current ? `PeriphHub ${upd.version} · vous avez la ${upd.current}` : `PeriphHub ${upd.version}`))),
    notes.length ? h('div', { class: 'updnotes' }, h('div', { class: 'lghead' }, 'Nouveautés'), h('ul', {}, notes.map(n => h('li', {}, n)))) : null,
    h('div', { class: 'updprog', id: 'updDlgProg' }, ...updProgEls()),
    h('p', { class: 'muted small' }, 'Installation en un clic, vos réglages sont conservés. PeriphHub se ferme quelques secondes puis redémarre tout seul.'),
    h('div', { class: 'row-inline dlgact' },
      h('button', { class: 'ghost', id: 'updLater', disabled: !!updProg, onclick: () => m.close() }, 'Plus tard'),
      h('button', { class: 'updgo', 'data-busy': 'updinstall', onclick: () => installUpdate() }, 'Mettre à jour maintenant'))));
  updDlg = m;
  // Fermeture (Plus tard, Échap, clic à côté) : la fenêtre se libère pour la prochaine ouverture
  const watch = new MutationObserver(() => { if (!m.box.isConnected) { watch.disconnect(); if (updDlg === m) updDlg = null; } });
  watch.observe(document.body, { childList: true });
  m.box.querySelector('.updgo')?.focus();
}

function svgUpd() {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  const p = document.createElementNS(ns, 'path');
  p.setAttribute('d', 'M12 3v12M7 10l5 5 5-5M5 21h14');
  svg.append(p);
  return svg;
}

// Progression : dans le bandeau et dans la fenêtre de mise à jour
function updProgress(text, pct) {
  updProg = { text, pct };
  updBar();
  const box = $('updDlgProg');
  if (box) box.replaceChildren(...updProgEls());
  const later = $('updLater');
  if (later) later.disabled = true;
  // lancée depuis le menu de l'icône, sans clic sur le bouton : il tourne quand même
  for (const b of document.querySelectorAll('.updgo')) busyMark(b, true);
}
function updProgEls() {
  if (!updProg) return [];
  return [h('div', { class: 'updptext' }, h('span', { class: 'spin sm', 'aria-hidden': 'true' }), updProg.text),
    h('div', { class: 'updpbar' + (updProg.pct == null ? ' ind' : ''), role: 'progressbar', 'aria-valuemin': '0', 'aria-valuemax': '100',
      'aria-valuenow': updProg.pct == null ? null : String(updProg.pct) }, h('i', { style: updProg.pct == null ? null : `width:${updProg.pct}%` }))];
}

async function installUpdate() {
  if (updProg) return;
  updProgress('Téléchargement…', 0);
  let stop = null;
  try {
    stop = await window.__TAURI__.event.listen('update-progress', ({ payload: p }) => {
      if (p.installing) updProgress('Installation… PeriphHub va redémarrer', null);
      else if (p.total) {
        const pct = Math.min(100, Math.round(p.done * 100 / p.total));
        updProgress(`Téléchargement… ${pct} %`, pct);
      }
    });
  } catch { /* sans progression */ }
  try {
    // PeriphHub se ferme : l'installeur attend sa fermeture, installe et le relance
    await nativeInvoke('update_install');
  } catch (e) {
    updProg = null;
    toast('Mise à jour impossible : ' + e, 'err');
    const box = $('updDlgProg');
    if (box) box.replaceChildren(h('div', { class: 'small err' }, 'Mise à jour impossible : ' + e));
    const later = $('updLater');
    if (later) later.disabled = false;
    for (const b of document.querySelectorAll('.updgo')) busyMark(b, false);
    updBar();
    // « aucune mise à jour » : la version retenue n'existe plus, GitHub a le dernier mot
    checkUpdate();
  } finally {
    stop?.();
  }
}

// Bandeau en haut de chaque page
function updBar() {
  let bar = $('updBar');
  if (!bar) {
    bar = h('div', { id: 'updBar', class: 'updbar', role: 'region', 'aria-label': 'Mise à jour', hidden: true });
    document.querySelector('main')?.prepend(bar);
  }
  $('homeBadge').hidden = !upd?.available;
  if (!upd?.available) { bar.hidden = true; bar.replaceChildren(); return; }
  bar.hidden = false;
  bar.replaceChildren(...[
    h('span', { class: 'updicon', 'aria-hidden': 'true' }, svgUpd()),
    h('div', { class: 'updtxt' },
      h('strong', {}, `PeriphHub ${upd.version} est disponible`),
      updProg ? h('div', { class: 'updprog' }, ...updProgEls())
        : h('span', { class: 'muted small' }, 'Installez-la maintenant : un clic, vos réglages sont conservés.')),
    updProg ? null : h('div', { class: 'row-inline' },
      updNotes(upd.notes).length ? h('button', { class: 'ghost', onclick: () => updAsk(true) }, 'Nouveautés') : null,
      h('button', { 'data-busy': 'updinstall', onclick: () => installUpdate() }, 'Mettre à jour'))].filter(Boolean));
}

if (NATIVE) {
  // Clic sur « Installer PeriphHub x.y.z » dans le menu de l'icône (background.rs)
  window.__TAURI__.event.listen('update-install', () => {
    if (!upd?.available) return checkUpdate(true);
    if (!updDlg) updAsk(true);
    installUpdate();
  }).catch(() => {});
  // Fenêtre rouverte depuis l'icône : la mise à jour en attente est proposée tout de suite, et
  // GitHub est consulté de nouveau si la dernière vérification date de plus d'une minute
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) return;
    updAsk(false, true);
    // Windows recrée le bouton de la barre des tâches à la réouverture : sa pastille est reposée
    if (upd?.available) setTimeout(bgSync, 800);
    updBack();
  });
  // Fenêtre restée ouverte derrière les autres : y revenir suffit
  window.addEventListener('focus', updBack);
}
if (NATIVE && autoUpdate()) {
  updRestore();
  // Tout de suite, sans attendre les appareils
  setTimeout(() => checkUpdate(), 0);
}
if (NATIVE) setInterval(updTick, 60000);

// ---------- Arrière-plan : zone de notification, démarrage avec Windows (background.rs) ----------
// Fenêtre fermée, PeriphHub reste près de l'horloge et renvoie leurs réglages aux appareils qui les
// oublient (casque rallumé, appareil rebranché, sortie de veille) : c'est ce qui permet de fermer
// pour de bon les logiciels constructeurs.

const bgKeep = () => { try { return localStorage.getItem('bgKeep') !== 'off'; } catch { return true; } };
const bgAnswered = () => { try { return localStorage.getItem('bgKeep') != null; } catch { return true; } };
let bgInfo = null; // { hidden_start, autostart : 'on' | 'off' | 'bloqué', store }
let bgBusy = false;

// ---------- Batteries : relevé et mémoire ----------
// Toutes les batteries sont relues chaque minute, fenêtre ouverte ou non (barre des tâches, infobulle,
// alertes), puis aussitôt après un branchement ou une sortie de veille de l'ordinateur.
// Un appareil qui ne répond plus (en veille, éteint, hors de portée du récepteur) garde sa dernière
// valeur, grisée (« stale »), pendant 30 minutes ; elle survit à un redémarrage de PeriphHub.
const BAT_EVERY = 60000;
const BAT_KEEP = 30 * 60000;
const BAT_TIMEOUT = 8000;
const batFail = new Set(); // clés dont le dernier relevé a échoué : valeur affichée grisée
var batMemo = (() => { try { return JSON.parse(localStorage.getItem('batMemo') || '{}') || {}; } catch { return {}; } })();

// Batteries connues : souris et casque historiques, puis les pages des pilotes (Bluetooth compris),
// puis les dernières valeurs des appareils partis depuis moins de 30 minutes
function batteryList() {
  const out = [], now = Date.now();
  const add = (key, name, b, kind) => {
    if (b?.level == null) return;
    out.push({ key, name, kind, level: b.level, charging: !!b.charging, label: b.label, stale: !!b.stale || batFail.has(key) });
  };
  if (mouse) add('mouse', $('mouseTitle')?.textContent || tx('Souris'), mouse.info?.battery, 'souris');
  if (hs?.state?.battery != null) add('headset', $('headsetTitle')?.textContent || tx('Casque'), { level: hs.state.battery, charging: hs.state.charging }, 'casque');
  for (const i of drvDevices()) add(i.key, tx(i.name), i.state.battery, i.kind === 'autre' && i.key.startsWith('drv-bt-') ? 'bluetooth' : i.kind);
  // Même appareil vu par deux chemins (Bluetooth et pilote de la marque) : une seule ligne, celle du pilote
  const same = typeof btSame === 'function' ? btSame : (a, b) => a === b;
  const list = out.filter((b, i) => !(b.key.startsWith('drv-bt-')
    && out.some((o, j) => j !== i && !o.key.startsWith('drv-bt-') && same(o.name, b.name))));
  let dirty = false;
  for (const b of list) {
    if (b.stale) continue;
    const m = batMemo[b.key];
    if (!m || m.level !== b.level || m.charging !== b.charging || m.name !== b.name || now - m.at > 300000) {
      batMemo[b.key] = { name: b.name, kind: b.kind, level: b.level, charging: b.charging, label: b.label || null, at: now };
      dirty = true;
    }
  }
  for (const [key, m] of Object.entries(batMemo)) {
    if (!m || typeof m.level !== 'number' || now - m.at > BAT_KEEP) { delete batMemo[key]; dirty = true; continue; }
    if (list.some(b => b.key === key || same(b.name, m.name))) continue;
    list.push({ key, name: m.name, kind: m.kind, level: m.level, charging: false, label: m.label || undefined, stale: true });
  }
  if (dirty) try { localStorage.setItem('batMemo', JSON.stringify(batMemo)); } catch {}
  return list;
}

// Relevé de toutes les batteries, une seule fois à la fois ; chaque appareil a 8 s pour répondre
let batPolling = null;
function batteryPoll() {
  batPolling ||= (async () => {
    const jobs = [];
    const limit = p => Promise.race([p, new Promise((_, no) => setTimeout(() => no(new Error('délai dépassé')), BAT_TIMEOUT))]);
    const track = (key, run) => jobs.push(limit(Promise.resolve().then(run)).then(() => batFail.delete(key), () => batFail.add(key)));
    // Souris principale : lue seulement à la connexion jusqu'ici ; en veille, elle ne répond plus
    if (mouse) track('mouse', async () => {
      if (!await mouse.isOnline()) throw new Error('en veille');
      await mouse.refreshBattery();
    });
    if (hs?.refreshBattery) track('headset', async () => {
      await hs.refreshBattery();
      if (typeof renderHsMeta === 'function') renderHsMeta();
    });
    for (const inst of drvLive.values()) {
      if (!inst.refreshBattery || inst.off) continue;
      // Seuls les appareils qui ont déjà donné une batterie sont grisés en cas d'échec
      const run = () => inst.refreshBattery().then(() => drvRender(inst));
      if (inst.state?.battery) track(inst.key, run);
      else jobs.push(limit(run()).catch(() => {}));
    }
    // Bluetooth et manettes : relus par media.js toutes les 10 s fenêtre ouverte, ici sinon
    if (typeof btPoll === 'function') jobs.push(btPoll().catch(() => {}));
    if (typeof hidBatPoll === 'function') jobs.push(hidBatPoll().catch(() => {}));
    if (document.hidden && typeof padPoll === 'function') jobs.push(padPoll().catch(() => {}));
    await Promise.allSettled(jobs);
    refreshHome();
  })().finally(() => { batPolling = null; });
  return batPolling;
}
setInterval(batteryPoll, BAT_EVERY);
setTimeout(batteryPoll, 15000); // premier relevé une fois les appareils ouverts
// Branchement d'un appareil, ordinateur sorti de veille : relevé dès que les pilotes l'ont rouvert
navigator.hid?.addEventListener('connect', () => setTimeout(batteryPoll, 4000));
if (typeof nativeHid !== 'undefined') nativeHid.events.addEventListener('resume', () => setTimeout(batteryPoll, 8000));

// Infobulle de l'icône : mise à jour disponible, puis batterie de chaque appareil (une ligne chacun)

function bgTip(batteries = batteryList()) {
  const lines = [upd?.available ? tx(`PeriphHub ${upd.version} est disponible`) : 'PeriphHub'];
  for (const b of batteries) {
    const n = b.name.length > 26 ? b.name.slice(0, 25) + '…' : b.name;
    lines.push((b.label ? `${n} : ${tx(b.label).toLowerCase()}` : `${n} : ${b.level} %${b.charging ? ' ⚡' : ''}`)
      + (b.stale ? ` (${tx('en veille')})` : ''));
  }
  // Limite de Windows : 127 caractères
  let tip = '';
  for (const l of lines) if ((tip ? tip.length + 1 : 0) + l.length <= 120) tip += (tip ? '\n' : '') + l;
  return tip;
}

let bgTipLast = '';
function bgSync(tip) {
  if (!NATIVE) return;
  bgTipLast = typeof tip === 'string' ? tip : bgTip();
  nativeInvoke('bg_set', {
    keep: bgKeep(), ask: !bgAnswered(),
    open: tx('Ouvrir PeriphHub'), quit: tx('Quitter PeriphHub'),
    tooltip: bgTipLast,
    update: upd?.available ? tx(`Installer PeriphHub ${upd.version}`) : '',
  }).catch(e => console.warn('[PeriphHub] arrière-plan', e));
}
// Appelé à chaque actualisation de l'accueil : l'infobulle suit les batteries
function bgTipSync(batteries) {
  const tip = bgTip(batteries);
  if (tip !== bgTipLast) bgSync(tip);
}

// ---------- Batteries dans la barre des tâches ----------
// Widget natif à gauche de la zone de notification (src-tauri/src/taskbar.rs) : « 🖱 93 %  🎧 30 % ».
// Barre verticale ou introuvable : une icône de notification par appareil, comme le mode « Icônes ».
const tbMode = () => { try { return localStorage.getItem('taskbarMode') || 'taskbar'; } catch { return 'taskbar'; } };
const tbPlate = () => { try { return localStorage.getItem('taskbarPlate') === 'on'; } catch { return false; } };
function tbHidden() { try { return new Set(JSON.parse(localStorage.getItem('taskbarHidden') || '[]')); } catch { return new Set(); } }
function tbSetHidden(key, hide) {
  const s = tbHidden();
  hide ? s.add(key) : s.delete(key);
  try { localStorage.setItem('taskbarHidden', JSON.stringify([...s])); } catch {}
  taskbarSync();
}
// Mesures du PC (taskbar.rs + usage.rs) : aucune par défaut, l'utilisateur choisit lesquelles
const TB_STATS = [
  { key: 'cpu', label: 'CPU', name: 'Processeur' },
  { key: 'gpu', label: 'GPU', name: 'Carte graphique' },
  { key: 'ram', label: 'RAM', name: 'Mémoire (RAM)' },
];
function tbStats() { try { return new Set(JSON.parse(localStorage.getItem('taskbarStats') || '[]')); } catch { return new Set(); } }
function tbSetStat(key, on) {
  const s = tbStats();
  on ? s.add(key) : s.delete(key);
  try { localStorage.setItem('taskbarStats', JSON.stringify([...s])); } catch {}
  taskbarSync();
}
let tbLast = '';
let tbShown = null; // ce que le natif affiche : taskbar, tray, off, vertical, none
function taskbarSync(batteries) {
  if (!NATIVE) return;
  const hidden = tbHidden();
  const items = batteries || batteryList();
  const stats = tbStats();
  const cfg = {
    mode: tbMode(), plate: tbPlate(),
    items: items.filter(b => !hidden.has(b.key)).map(b => ({
      key: b.key, name: b.name, kind: b.kind || 'autre', level: b.level ?? -1, charging: b.charging, dim: b.stale,
      text: b.label ? tx(b.label) : null,
    })),
    tip: bgTip(items).split('\n').slice(1).join('\n') || tx('Aucune batterie connue pour le moment'),
    menu: [tx('Ouvrir PeriphHub'), tx('Actualiser les batteries'), tx('Ne plus afficher dans la barre des tâches')],
    stats: TB_STATS.filter(s => stats.has(s.key)).map(s => ({ key: s.key, label: s.label, name: tx(s.name) })),
  };
  const sig = JSON.stringify(cfg);
  if (sig === tbLast) return;
  tbLast = sig;
  nativeInvoke('taskbar_set', { cfg }).then(st => {
    if (st?.shown !== tbShown) { tbShown = st?.shown; if (!$('options').hidden) renderOptions(); }
  }, e => console.warn('[PeriphHub] barre des tâches', e));
}
const batteryRefreshAll = () => batteryPoll();
if (NATIVE) {
  // Menu du clic droit sur le widget (taskbar.rs)
  window.__TAURI__.event.listen('battery-refresh', () => batteryRefreshAll()).catch(() => {});
  window.__TAURI__.event.listen('taskbar-hide', () => {
    try { localStorage.setItem('taskbarMode', 'off'); } catch {}
    taskbarSync();
    if (!$('options').hidden) renderOptions();
  }).catch(() => {});
  // État réel (barre verticale…) relu à l'ouverture des réglages
  window.addEventListener('focus', () => {
    if ($('options').hidden) return;
    nativeInvoke('taskbar_state').then(st => { if (st?.shown !== tbShown) { tbShown = st?.shown; renderOptions(); } }, () => {});
  });
}

function taskbarField() {
  const mode = tbMode();
  const why = {
    vertical: 'La barre des tâches est verticale : les batteries s’affichent en icônes de notification à la place.',
    none: 'La barre des tâches est introuvable : les batteries s’affichent en icônes de notification à la place.',
  }[tbShown];
  const list = batteryList();
  const hidden = tbHidden();
  const stats = tbStats();
  return field('Batteries dans la barre des tâches',
    h('div', { class: 'muted small' }, 'Le niveau de chaque appareil sans fil, toujours visible à côté de l’horloge. '
      + 'Rouge à 15 % ou moins, éclair quand il charge. Clic : ouvrir PeriphHub ; clic droit : actualiser ou masquer.'),
    segmented([{ v: 'taskbar', label: 'Barre des tâches' }, { v: 'tray', label: 'Icônes de notification' }, { v: 'off', label: 'Ne pas afficher' }], mode, v => {
      try { localStorage.setItem('taskbarMode', v); } catch {}
      taskbarSync();
      renderOptions();
    }),
    mode === 'taskbar' && why ? h('p', { class: 'warnline' }, why) : null,
    mode === 'tray' ? h('div', { class: 'muted small' }, 'Windows 11 range les nouvelles icônes sous la flèche ^ : faites-les glisser sur la barre, '
      + 'ou activez-les dans Paramètres > Personnalisation > Barre des tâches > Autres icônes de la barre d’état système.') : null,
    mode === 'taskbar' ? toggle('Fond derrière le texte', tbPlate(), on => {
      try { localStorage.setItem('taskbarPlate', on ? 'on' : 'off'); } catch {}
      taskbarSync();
    }, false, 'Pour les barres des tâches rendues transparentes (Windhawk, TranslucentTB…)') : null,
    mode !== 'off' && list.length ? h('div', { class: 'toggles' }, ...list.map(b => toggle(b.name, !hidden.has(b.key), on => tbSetHidden(b.key, !on)))) : null,
    mode !== 'off' ? h('div', { class: 'muted small' }, 'Utilisation du PC, relevée toutes les 2 secondes, comme dans le Gestionnaire des tâches. Rouge à 90 % ou plus.') : null,
    mode !== 'off' ? h('div', { class: 'toggles' }, ...TB_STATS.map(s => toggle(s.name, stats.has(s.key), on => tbSetStat(s.key, on)))) : null);
}

// ---------- Batterie faible ----------
// Notification de Windows à 15 % ou moins (hors charge), une fois par appareil jusqu'à ce que la
// batterie remonte à 30 % ou se recharge : l'alerte qui faisait garder les logiciels constructeurs.
// Batteries relues toutes les 2 min (10 min fenêtre fermée) : core.js, puis refreshHome → batAlerts.
var batWarned = new Set();
var notifState = null; // 'on' | 'off-app' | 'off-user' | 'off-policy' | 'off' | 'unknown' (notify_state)
var notifAt = 0;
function batAlertOn() { try { return localStorage.getItem('batAlert') !== 'off'; } catch { return true; } }
function batAlertText(b) {
  return b.name + (LANG === 'fr' ? ' : ' : ': ') + (b.label ? tx(b.label).toLowerCase() : tx(`plus que ${b.level} %`));
}
function batAlerts(batteries) {
  if (!NATIVE) return;
  for (const b of batteries || batteryList()) {
    if (b.stale) continue; // valeur ancienne (appareil en veille ou parti) : pas d'alerte
    if (b.charging || b.level >= 30) { batWarned.delete(b.key); continue; }
    if (b.level < 1 || b.level > 15 || batWarned.has(b.key)) continue; // 0 % : souvent « inconnu »
    batWarned.add(b.key);
    if (batAlertOn()) nativeInvoke('notify_show', { title: tx('Batterie faible'), body: batAlertText(b) })
      .catch(e => console.warn('[PeriphHub] notification', e));
  }
}
// Windows peut ignorer les notifications sans erreur (coupées dans ses Paramètres) : on le dit
function notifCheck() {
  if (!NATIVE || Date.now() - notifAt < 5000) return;
  notifAt = Date.now();
  nativeInvoke('notify_state').then(st => {
    if (st === notifState) return;
    notifState = st;
    if (!$('options').hidden) renderOptions();
  }, () => {});
}
window.addEventListener('focus', () => { if (!$('options').hidden) notifCheck(); });

function batAlertField() {
  notifCheck();
  const why = {
    'off-user': 'Les notifications sont désactivées dans Windows : Paramètres > Système > Notifications.',
    'off-app': 'Les notifications de PeriphHub sont désactivées : Paramètres > Système > Notifications, puis PeriphHub.',
    'off-policy': 'Les notifications sont bloquées par une stratégie de cet ordinateur (entreprise, école).',
    off: 'Windows n’affiche pas les notifications de PeriphHub.',
    unknown: 'Notifications indisponibles sans installation (version portable) : installez PeriphHub pour les recevoir.',
  }[notifState];
  const on = batAlertOn();
  return field('Batterie faible',
    h('div', { class: 'muted small' }, 'Notification de Windows quand une batterie descend à 15 %, une fois jusqu’à la prochaine recharge'),
    segmented([{ v: 'on', label: 'Prévenir' }, { v: 'off', label: 'Ne pas prévenir' }], on ? 'on' : 'off', v => {
      try { localStorage.setItem('batAlert', v); } catch {}
      renderOptions();
    }),
    on && why ? h('p', { class: 'warnline' }, why) : null,
    on && notifState === 'on' ? h('div', { class: 'row-inline' }, h('button', { class: 'mini ghost',
      onclick: () => nativeInvoke('notify_show', { title: tx('Batterie faible'), body: tx('Essai : voici à quoi ressemble l’alerte') })
        .catch(e => toast(String(e?.message || e), 'err')) }, 'Essayer')) : null);
}

function bgSetKeep(on) {
  try { localStorage.setItem('bgKeep', on ? 'on' : 'off'); } catch {}
  bgSync();
}

async function bgLoad() {
  if (!NATIVE) return;
  try { bgInfo = await nativeInvoke('bg_state'); } catch (e) { bgInfo = { error: String(e?.message || e) }; }
  if (!$('options').hidden) renderOptions();
}

async function bgAutostart(on) {
  if (bgBusy) return;
  bgBusy = true;
  renderOptions();
  try {
    const r = await nativeInvoke('autostart_set', { on });
    bgInfo = { ...bgInfo, autostart: r };
    if (on && r === 'on') toast('PeriphHub démarrera avec Windows, fenêtre fermée');
  } catch (e) {
    toast('Réglage impossible : ' + (e?.message || e), 'err');
    await bgLoad();
  } finally {
    bgBusy = false;
    if (!$('options').hidden) renderOptions();
  }
}

function bgField() {
  const st = bgInfo?.autostart;
  return field('Arrière-plan',
    h('div', { class: 'muted small' }, 'Quand on ferme la fenêtre'),
    segmented([{ v: 'on', label: 'Rester près de l’horloge' }, { v: 'off', label: 'Quitter PeriphHub' }], bgKeep() ? 'on' : 'off',
      v => { bgSetKeep(v === 'on'); renderOptions(); }),
    h('div', { class: 'muted small' }, 'Démarrer avec Windows'),
    bgInfo && !bgInfo.error
      ? segmented([{ v: 'on', label: 'Oui, fenêtre fermée' }, { v: 'off', label: 'Non' }], st === 'on' ? 'on' : 'off', v => bgAutostart(v === 'on'))
      : bgInfo?.error ? h('div', { class: 'muted small' }, 'Indisponible : ' + bgInfo.error) : loading('Lecture…', 'small'),
    st === 'bloqué' ? h('p', { class: 'warnline' }, bgInfo.store
      ? 'Windows empêche PeriphHub de démarrer avec lui : réactivez-le dans Paramètres > Applications > Démarrage.'
      : 'Désactivé dans le Gestionnaire des tâches (Applications de démarrage) : choisissez « Oui » pour le réactiver.') : null,
    h('div', { class: 'muted small' }, 'En arrière-plan, PeriphHub renvoie vos réglages aux appareils qui les oublient : casque rallumé, appareil rebranché, sortie de veille. '
      + 'Sa fenêtre fermée, il se met en veille et consomme peu de mémoire. « Quitter PeriphHub » dans le menu de son icône (clic droit) le ferme vraiment.'));
}

// Première fermeture de la fenêtre : on demande, sinon PeriphHub semble refuser de se fermer
if (NATIVE) window.__TAURI__.event.listen('close-ask', () => {
  const pick = keep => {
    bgSetKeep(keep);
    m.close();
    nativeInvoke(keep ? 'bg_hide' : 'bg_quit').catch(() => {});
  };
  const m = modal(
    h('header', { class: 'dhead' }, h('h3', {}, 'Garder PeriphHub en arrière-plan ?'),
      h('button', { class: 'x', title: 'Fermer', 'aria-label': 'Fermer', onclick: () => m.close() }, '×')),
    h('p', {}, 'Fenêtre fermée, PeriphHub peut rester dans la zone de notification, près de l’horloge (sous la flèche ^ si son icône n’y est pas).'),
    h('p', { class: 'muted small' }, 'Il renvoie alors vos réglages aux appareils qui les oublient : casque rallumé, appareil rebranché, sortie de veille. '
      + 'Il se met en veille et consomme peu de mémoire. Modifiable à tout moment dans les Options.'),
    h('footer', { class: 'dfoot' }, h('span'),
      h('div', { class: 'row-inline' },
        h('button', { class: 'ghost', onclick: () => pick(false) }, 'Quitter complètement'),
        h('button', { onclick: () => pick(true) }, 'Garder en arrière-plan'))));
}).catch(() => {});

// ---------- Allègement ----------

const AUTO_LABEL = { run: 'Lancement au démarrage', dossier: 'Dossier Démarrage', service: 'Service Windows', 'tâche': 'Tâche planifiée' };

function vendorCard(v) {
  const nProc = v.processes.reduce((s, p) => s + p.count, 0);
  const active = activeStartup(v);
  const log = journal.find(l => l.vendor === v.id);
  const isClean = !v.bytes && !active;
  const facts = [nProc ? plural(nProc, 'processus', 'processus') : 'fermé'];
  if (active) facts.push(plural(active, 'démarrage auto', 'démarrages auto'));
  if (v.devices) facts.push(plural(v.devices, `appareil ${v.brand}`, `appareils ${v.brand}`));
  const keeps = LANG === 'en' && v.keeps_en || v.keeps;
  const loses = LANG === 'en' && v.loses_en || v.loses;

  return h('article', { class: 'vcard' + (isClean ? ' idle compact' : '') },
    h('div', { class: 'vhead' },
      h('div', {}, h('div', { class: 'vname' }, v.name,
        v.verified ? null : h('span', { class: 'chip unknown' }, 'à confirmer'),
        log ? h('span', { class: 'chip supported' }, 'Allégé') : null),
        h('div', { class: 'muted small' }, facts.join(' · '))),
      h('div', { class: 'vram' }, v.bytes ? mo(v.bytes) : active ? 'Auto' : '0 Mo')),
    vendorActions(v),
    !isClean && (keeps || loses) ? h('details', { class: 'vtech' },
      h('summary', {}, 'Ce que vous gardez et perdez'),
      h('div', { class: 'vnotes' },
        keeps ? h('div', { class: 'vnote ok' }, h('b', {}, '✓'), h('span', {}, keeps)) : null,
        loses ? h('div', { class: 'vnote bad' }, h('b', {}, '×'), h('span', {}, loses)) : null)) : null,
    v.processes.length || v.startup.length ? h('details', { class: 'vtech' },
      h('summary', {}, 'Détails techniques'),
      h('ul', {},
        v.processes.map(p => h('li', {}, `${p.name} ×${p.count} — ${mo(p.bytes)}`)),
        v.startup.map(s => h('li', {}, `${AUTO_LABEL[s.kind] || s.kind} : ${s.name}${s.mode ? ` (${s.mode})` : ''}`)))) : null);
}

const fmtDate = s => new Date(s * 1000).toLocaleDateString(LOCALE, { day: 'numeric', month: 'long' });

function vendorActions(v) {
  const log = journal.find(l => l.vendor === v.id);
  const active = activeStartup(v);
  if (log) {
    const freed = Math.max(0, log.before_bytes - log.after_bytes);
    return h('div', { class: 'vact' },
      freed ? h('div', { class: 'muted small' }, `Allégé le ${fmtDate(log.date)} · ${mo(freed)} libérés`) : null,
      h('div', { class: 'row-inline' },
        v.bytes ? h('button', { class: 'mini ghost', onclick: () => slimRun('slim_close', v, 'Fermeture') }, 'Refermer')
          : log.launch ? h('button', { class: 'mini ghost', onclick: () => slimRun('slim_open', v, 'Ouverture') }, 'Ouvrir') : null,
        active ? h('button', { class: 'mini ghost', onclick: () => slimWizard(v) }, 'Alléger encore') : null,
        h('button', { class: 'mini ghost', onclick: () => slimRun('slim_undo', v, 'Annulation') }, 'Annuler')));
  }
  if (!v.bytes && !active) return h('div', { class: 'vact' }, h('span', { class: 'muted small' }, 'Inactif · rien à faire.'));
  return h('div', { class: 'vact' }, h('button', { class: slimmable().length > 1 ? 'ghost' : '', onclick: () => slimWizard(v) }, 'Alléger'));
}

// Ouvrir, refermer, annuler : résultat en notification puis nouvelle analyse
async function slimRun(cmd, v, label) {
  setStatus('slimStatus', label + ' de ' + v.name + '…');
  try {
    const r = await nativeInvoke(cmd, { vendor: v.id });
    if (r.cancelled) toast('Validation Windows refusée : ce qui en avait besoin n’a pas été modifié', 'err');
    else if (cmd === 'slim_undo') toast(r.failed?.length ? `Remis en partie : ${r.failed.join(', ')} à réessayer` : `${v.name} : tout est revenu comme avant`, r.failed?.length ? 'err' : 'ok');
    else if (cmd === 'slim_open') toast(`${v.name} est ouvert. Refermez-le ici une fois le réglage fait.`);
    else toast(`${v.name} refermé · ${mo(Math.max(0, r.before_bytes - r.after_bytes))} libérés`);
  } catch (e) {
    console.error('[PeriphHub]', e);
    toast(label + ' impossible : ' + e, 'err');
  }
  setStatus('slimStatus', '');
  rescan();
}

// ----- Parcours d'allègement (fenêtre en étapes) -----

const ITEM_LABEL = {
  run: n => `Ne plus lancer « ${n} » avec Windows`,
  dossier: n => `Retirer « ${n} » du démarrage de Windows`,
  service: n => `Service « ${n} » : démarrage à la demande au lieu d’automatique`,
  'tâche': n => `Désactiver la tâche planifiée « ${n} »`,
};

function brandDevices(v) {
  const ids = v.device_ids || [];
  return (report?.devices || []).filter(d => ids.includes(d.vid + ':' + d.pid));
}

let modalSeq = 0;
function modal(...kids) {
  const before = document.activeElement; // retrouve le focus à la fermeture (clavier, lecteur d'écran)
  const box = h('div', { class: 'dialog', role: 'dialog', 'aria-modal': 'true', tabindex: '-1' }, ...kids);
  const ov = h('div', { class: 'overlay' }, box);
  // Le contenu change en cours de route (préparation → étapes → résultat) : le titre annoncé suit
  const relabel = () => {
    const t = box.querySelector('h3');
    if (!t) return box.removeAttribute('aria-labelledby');
    if (!t.id) t.id = 'dlgTitle' + ++modalSeq;
    box.setAttribute('aria-labelledby', t.id);
  };
  const watch = new MutationObserver(relabel);
  const close = () => {
    if (!ov.isConnected) return;
    watch.disconnect();
    ov.remove();
    document.removeEventListener('keydown', key, true);
    if (before?.isConnected) before.focus?.();
  };
  const busy = () => ov.querySelector('.spin, .wbusy');
  const focusable = () => [...box.querySelectorAll('button, input, select, textarea, summary, a[href]')]
    .filter(e => !e.disabled && e.getClientRects().length);
  const key = e => {
    if (ov.nextElementSibling?.classList.contains('overlay')) return; // une autre fenêtre est ouverte par-dessus
    if (e.key === 'Escape') { if (!busy()) close(); return; }
    if (e.key !== 'Tab') return;
    // Tab ne sort pas de la fenêtre : la page derrière n'est pas utilisable tant qu'elle est ouverte
    const f = focusable(), at = document.activeElement;
    if (!f.length) { e.preventDefault(); box.focus(); }
    else if (!box.contains(at) || at === box) { e.preventDefault(); (e.shiftKey ? f[f.length - 1] : f[0]).focus(); }
    else if (e.shiftKey && at === f[0]) { e.preventDefault(); f[f.length - 1].focus(); }
    else if (!e.shiftKey && at === f[f.length - 1]) { e.preventDefault(); f[0].focus(); }
  };
  ov.addEventListener('click', e => { if (e.target === ov && !busy()) close(); });
  document.addEventListener('keydown', key, true);
  document.body.append(ov);
  relabel();
  watch.observe(box, { childList: true });
  box.focus();
  return { close, box };
}

function svgCheck() {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 84 84');
  const c = document.createElementNS(ns, 'circle');
  c.setAttribute('cx', '42'); c.setAttribute('cy', '42'); c.setAttribute('r', '36');
  const p = document.createElementNS(ns, 'path');
  p.setAttribute('d', 'M27 43l10 10 20-22');
  svg.append(c, p);
  return svg;
}

async function slimWizard(v) {
  const m = modal(h('div', { class: 'wbusy' }, h('div', { class: 'muted' }, 'Préparation…'), h('div', { class: 'pbar-ind' })));
  let plan;
  try {
    plan = await nativeInvoke('slim_plan', { vendor: v.id });
  } catch (e) {
    m.close();
    return toast('Préparation impossible : ' + e, 'err');
  }
  const picked = new Set(plan.items.filter(i => !i.blocked).map(i => i.id));
  let close = plan.running > 0;
  const devs = brandDevices(v);
  const step = (n, title, ...body) => h('section', { class: 'wstep' }, h('div', { class: 'wnum' }, String(n)),
    h('div', { class: 'wbody' }, h('h4', {}, title), ...body));
  const check = (on, label, hint, onChange, disabled = false) => h('label', { class: 'wcheck' },
    h('input', { type: 'checkbox', checked: on, disabled, onchange: e => onChange(e.target.checked) }),
    h('span', {}, label, hint ? h('small', {}, hint) : null));

  const go = async () => {
    // Progression par étapes pendant que Windows travaille, puis 100 % à la réponse
    const phases = [close ? `Fermeture de ${plan.name}…` : null, picked.size ? 'Retrait du démarrage de Windows…' : null, 'Mesure de la mémoire libérée…'].filter(Boolean);
    const bar = h('i', { style: 'width:4%' });
    const prog = h('div', { class: 'prog' }, bar);
    const phase = h('div', { class: 'wphase' }, phases[0]);
    const admin = !plan.store && (plan.items.some(i => i.admin && picked.has(i.id)) || close);
    m.box.replaceChildren(h('div', { class: 'wbusy' }, h('div', {}, 'Allègement de ' + plan.name), prog, phase,
      admin ? h('div', { class: 'muted small' }, 'Si Windows demande une validation, cliquez sur « Oui ».') : null));
    let k = 0;
    const tick = setInterval(() => {
      k++;
      bar.style.width = Math.min(90, 4 + k * 14) + '%';
      const p = phases[Math.min(phases.length - 1, Math.floor(k / 2))];
      if (phase.textContent !== p) phase.textContent = p;
    }, 700);
    requestAnimationFrame(() => { bar.style.width = '18%'; });
    let r;
    try {
      r = await nativeInvoke('slim_apply', { vendor: v.id, ids: [...picked], close });
    } catch (e) {
      clearInterval(tick);
      console.error('[PeriphHub]', e);
      m.close();
      return toast('Allègement impossible : ' + e, 'err');
    }
    clearInterval(tick);
    bar.style.width = '100%';
    prog.classList.add('done');
    phase.textContent = 'Terminé';
    await new Promise(res => setTimeout(res, 550));
    const freed = Math.max(0, (r.before_bytes || 0) - (r.after_bytes || 0));
    // Coche dessinée et petits confettis (couleurs de l'interface), puis compteur de mémoire libérée
    const colors = ['var(--ok)', 'var(--accent)', 'var(--cost)', 'var(--warn)'];
    const bits = Array.from({ length: 14 }, (_, i) => {
      const a = i / 14 * Math.PI * 2, d = 60 + (i % 3) * 18;
      return h('i', { style: `background:${colors[i % 4]};--x:${Math.round(Math.cos(a) * d)}px;--y:${Math.round(Math.sin(a) * d)}px;--rot:${i * 47}deg` });
    });
    const big = h('div', { class: 'big' }, freed ? mo(freed) : plural(r.done || 0, 'changement', 'changements'));
    m.box.replaceChildren(h('div', { class: 'wdone' },
      h('div', { class: 'check' }, svgCheck(), ...bits),
      freed ? countUp(big, freed, true) : big,
      h('div', { class: 'wsub' }, freed ? 'de mémoire libérée. Votre PC est plus léger !' : `${plan.name} ne démarrera plus avec Windows.`),
      r.cancelled ? h('p', { class: 'warnline' }, 'Validation Windows refusée : seules les modifications possibles sans elle ont été faites.') : null,
      r.failed?.length ? h('p', { class: 'warnline' }, 'Pas modifié : ' + r.failed.join(', ')) : null,
      h('p', { class: 'muted small' }, `Besoin de ${plan.name} pour un réglage ? « Ouvrir pour un réglage » sur sa carte, puis « Refermer ».`),
      h('button', { class: 'lg', onclick: m.close }, 'Terminer')));
    rescan();
  };

  const draw = () => {
    const admin = !plan.store && (plan.items.some(i => i.admin && picked.has(i.id)) || close);
    const n = picked.size + (close ? 1 : 0);
    const wasOpen = m.box.querySelector('details.more')?.open;
    m.box.replaceChildren(
      h('header', { class: 'dhead' }, h('h3', {}, 'Alléger ' + plan.name),
        h('button', { class: 'x', title: 'Fermer', 'aria-label': 'Fermer', onclick: m.close }, '×')),
      h('div', { class: 'stack' },
        h('p', { class: 'wlead' }, plan.running
          ? `PeriphHub va fermer ${plan.name} et l’empêcher de se relancer avec Windows.`
          : `PeriphHub va empêcher ${plan.name} de se lancer avec Windows.`),
        v.keeps ? h('div', { class: 'vkeep' }, h('strong', {}, 'Continue sans lui'), h('span', {}, LANG === 'en' && v.keeps_en || v.keeps)) : null,
        v.loses ? h('div', { class: 'vlose' }, h('strong', {}, 'S’arrête sans lui'), h('span', {}, LANG === 'en' && v.loses_en || v.loses)) : null,
        devs.length ? h('ul', { class: 'wdevs' }, devs.map(d => h('li', {},
          h('span', { class: 'chip ' + d.status }, d.status === 'supported' ? 'Réglable dans PeriphHub' : 'Pas encore dans PeriphHub'), ' ',
          d.product || d.vid + ':' + d.pid))) : null,
        devs.some(d => d.status !== 'supported') ? h('p', { class: 'muted small' },
          `Pour les appareils pas encore réglables ici, gardez ${plan.name} installé : vous l’ouvrirez à la demande depuis cette page, le temps d’un réglage.`) : null,
        !plan.items.length && !plan.running ? h('p', { class: 'muted' }, 'Rien à faire : ce logiciel ne tourne pas et ne démarre plus avec Windows.') : null,
        plan.items.length || plan.running ? h('details', { class: 'more', open: !!wasOpen },
          h('summary', {}, 'Voir le détail', h('span', { class: 'muted small' }, plural(n, 'changement choisi', 'changements choisis'))),
          h('div', { class: 'stack tight' },
            plan.items.map(i => check(picked.has(i.id), ITEM_LABEL[i.kind]?.(i.name) || i.name,
              i.blocked ? 'version GitHub uniquement' : i.admin ? 'validation Windows' : '',
              on => { if (on) picked.add(i.id); else picked.delete(i.id); draw(); }, i.blocked)),
            plan.running ? check(close, `Fermer ${plan.name} maintenant`, `${plural(plan.running, 'processus', 'processus')} · ${mo(plan.bytes)}`,
              on => { close = on; draw(); }) : null)) : null,
        h('p', { class: 'muted small' }, 'Rien n’est supprimé ni désinstallé. « Annuler l’allègement » remet tout comme avant.')),
      h('footer', { class: 'dfoot' },
        admin ? h('span', { class: 'muted small' }, 'Windows vous demandera une validation.') : h('span'),
        h('div', { class: 'row-inline' },
          h('button', { class: 'ghost', onclick: m.close }, 'Annuler'),
          h('button', { class: 'lg', disabled: !picked.size && !close, onclick: go }, 'Alléger'))));
  };
  draw();
}

// ----- « Tout alléger » : tous les logiciels de marque d'un coup, une seule validation Windows -----

const activeStartup = v => v.startup.filter(s => s.mode === 'actif' || s.mode === 'auto').length;
const slimmable = () => (report?.vendors || []).filter(v => v.bytes || activeStartup(v));

function slimAll() {
  const list = slimmable();
  if (!list.length) return;
  const picked = new Set(list.map(v => v.id));
  const m = modal();
  const total = () => list.filter(v => picked.has(v.id)).reduce((s, v) => s + (v.bytes || 0), 0);

  const go = async () => {
    const ids = [...picked];
    const bar = h('i', { style: 'width:4%' });
    const prog = h('div', { class: 'prog' }, bar);
    m.box.replaceChildren(h('div', { class: 'wbusy' }, h('div', {}, 'Allègement de ' + plural(ids.length, 'logiciel', 'logiciels')), prog,
      h('div', { class: 'wphase' }, 'Fermeture et retrait du démarrage de Windows…'),
      h('div', { class: 'muted small' }, 'Si Windows demande une validation, cliquez sur « Oui ».')));
    let k = 0;
    const tick = setInterval(() => { k++; bar.style.width = Math.min(90, 4 + k * 8) + '%'; }, 700);
    requestAnimationFrame(() => { bar.style.width = '12%'; });
    let r;
    try {
      r = await nativeInvoke('slim_apply_all', { vendors: ids });
    } catch (e) {
      clearInterval(tick);
      console.error('[PeriphHub]', e);
      m.close();
      rescan();
      return toast('Allègement impossible : ' + e, 'err');
    }
    clearInterval(tick);
    bar.style.width = '100%';
    prog.classList.add('done');
    await new Promise(res => setTimeout(res, 550));
    const results = r.results || [];
    const freed = results.reduce((s, x) => s + Math.max(0, (x.before_bytes || 0) - (x.after_bytes || 0)), 0);
    const failed = results.flatMap(x => (x.failed || []).map(f => `${x.name} (${f})`));
    const big = h('div', { class: 'big' }, freed ? mo(freed) : plural(results.length, 'logiciel allégé', 'logiciels allégés'));
    m.box.replaceChildren(h('div', { class: 'wdone' },
      h('div', { class: 'check' }, svgCheck()),
      freed ? countUp(big, freed, true) : big,
      h('div', { class: 'wsub' }, freed ? 'de mémoire libérée. Votre PC est plus léger !' : 'Ces logiciels ne démarreront plus avec Windows.'),
      r.cancelled ? h('p', { class: 'warnline' }, 'Validation Windows refusée : seules les modifications possibles sans elle ont été faites.') : null,
      failed.length ? h('p', { class: 'warnline' }, 'Pas modifié : ' + failed.join(', ')) : null,
      h('p', { class: 'muted small' }, 'Besoin d’un logiciel pour un réglage ? « Ouvrir pour un réglage » sur sa carte, puis « Refermer ».'),
      h('button', { class: 'lg', onclick: m.close }, 'Terminer')));
    rescan();
  };

  const draw = () => {
    m.box.replaceChildren(
      h('header', { class: 'dhead' }, h('h3', {}, 'Tout alléger'),
        h('button', { class: 'x', title: 'Fermer', 'aria-label': 'Fermer', onclick: m.close }, '×')),
      h('div', { class: 'stack' },
        h('p', { class: 'wlead' }, 'PeriphHub va fermer les logiciels cochés et les empêcher de se relancer avec Windows.'),
        h('div', { class: 'stack tight' }, list.map(v => {
          const unsupported = brandDevices(v).some(d => d.status !== 'supported');
          return h('label', { class: 'wcheck' },
            h('input', { type: 'checkbox', checked: picked.has(v.id), onchange: e => { if (e.target.checked) picked.add(v.id); else picked.delete(v.id); draw(); } }),
            h('span', {}, v.name + (v.bytes ? ' · ' + mo(v.bytes) : ''),
              v.loses ? h('small', {}, 'S’arrête sans lui : ' + (LANG === 'en' && v.loses_en || v.loses)) : null,
              unsupported ? h('small', {}, 'Un appareil branché n’est pas encore réglable dans PeriphHub : gardez ce logiciel installé pour l’ouvrir à la demande.') : null));
        })),
        h('p', { class: 'muted small' }, 'Rien n’est supprimé ni désinstallé. « Annuler l’allègement » sur chaque carte remet tout comme avant.')),
      h('footer', { class: 'dfoot' },
        h('span', { class: 'muted small' }, total() ? mo(total()) + ' à libérer' : 'Windows vous demandera peut-être une validation.'),
        h('div', { class: 'row-inline' },
          h('button', { class: 'ghost', onclick: m.close }, 'Annuler'),
          h('button', { class: 'lg', disabled: !picked.size, onclick: go }, 'Tout alléger'))));
  };
  draw();
}

function renderSlim() {
  const box = $('slimBody');
  if (!report) return box.replaceChildren(h('div', { class: 'empty' }, NATIVE ? 'Analyse en cours…' : 'L’analyse ne fonctionne que dans l’appli PeriphHub.'));
  const activeList = report.vendors.filter(v => v.bytes > 0 || activeStartup(v) > 0);
  const cleanList = report.vendors.filter(v => !v.bytes && !activeStartup(v));
  const parts = [ramHero()];

  if (activeList.length) {
    parts.push(h('section', { class: 'block' },
      h('div', { class: 'bhead' },
        h('h3', {}, `À alléger (${activeList.length})`),
        h('span', { class: 'muted small' }, 'Ferme en fond sans désinstaller ; vos réglages embarqués restent actifs.')),
      h('div', { class: 'vcards' }, activeList.map(vendorCard))));
  }

  if (cleanList.length) {
    const cleanCards = h('div', { class: 'vcards' }, cleanList.map(vendorCard));
    if (activeList.length) {
      parts.push(h('details', { class: 'compact-more' },
        h('summary', {}, `${cleanList.length} logiciel${cleanList.length > 1 ? 's' : ''} déjà allégé${cleanList.length > 1 ? 's' : ''} ou inactif${cleanList.length > 1 ? 's' : ''}`),
        cleanCards));
    } else {
      parts.push(h('section', { class: 'block' },
        h('div', { class: 'bhead' }, h('h3', {}, 'Logiciels détectés (déjà propres)')),
        cleanCards));
    }
  }

  if (!report.vendors.length) {
    parts.push(h('div', { class: 'empty' }, 'Aucun logiciel constructeur connu sur ce PC. Le vôtre manque ? Copiez le rapport et ouvrez un ticket sur GitHub.'));
  }

  parts.push(slimExplain());
  box.replaceChildren(...parts);
}

$('copyReport').onclick = async () => {
  if (!report) return;
  try {
    let diag = '';
    try { diag = await fullDiag() + '\n\n'; } catch (e) { diag = 'Diagnostic indisponible : ' + (e.message || e) + '\n\n'; }
    await navigator.clipboard.writeText(diag + JSON.stringify(report, null, 2));
    toast('Rapport copié : collez-le dans un message (Discord…) ou un ticket GitHub');
  } catch {
    toast('Copie impossible', 'err');
  }
};
$('rescan').onclick = rescan;

// ---------- Options (3 onglets nets : Général, Barre des tâches & Alertes, Avancé & À propos) ----------

let optTab = 'general';
// Ambiances de l'interface (couleurs dans ui/glass.css) : nom et deux couleurs de la pastille
const AMBIANCE_NAMES = [['orbit', 'Orbite', '#2f86ff', '#ff9b7d'], ['ember', 'Braise', '#ffc070', '#e8503c'], ['ocean', 'Océan', '#7fe0ff', '#2a6cf0'],
  ['forest', 'Forêt', '#b6f0a8', '#139a78'], ['night', 'Nuit', '#e6e8f0', '#5a5e70']];
function setOptTab(t) {
  optTab = t;
  renderOptions();
}

function renderOptions() {
  const tabs = [
    { id: 'general', label: 'Général' },
    ...(NATIVE ? [{ id: 'tray', label: 'Barre des tâches & Alertes' }] : []),
    { id: 'advanced', label: 'Avancé & À propos' },
  ];
  if (!tabs.some(t => t.id === optTab)) optTab = 'general';
  const tabBox = $('optTabs');
  if (tabBox) {
    tabBox.replaceChildren(h('div', { class: 'subtabs', role: 'tablist' }, ...tabs.map(t => h('button', {
      class: optTab === t.id ? 'on' : '',
      role: 'tab',
      'aria-selected': String(optTab === t.id),
      onclick: () => setOptTab(t.id),
    }, t.label))));
  }

  let fields = [];
  if (optTab === 'general') {
    fields = [
      field('Apparence',
        segmented([{ v: 'system', label: 'Comme Windows' }, { v: 'light', label: 'Clair' }, { v: 'dark', label: 'Sombre' }], themeChoice(),
          v => { setTheme(v); renderOptions(); })),
      field('Ambiance', h('div', { class: 'ambs' }, AMBIANCE_NAMES.map(([v, label, a, b]) => h('button', {
        class: 'amb' + (ambianceChoice() === v ? ' on' : ''), 'aria-pressed': String(ambianceChoice() === v), onclick: () => { setAmbiance(v); renderOptions(); },
      }, h('i', { style: `background:linear-gradient(135deg, ${a}, ${b})` }), label)))),
      field('Langue',
        segmented(Object.entries(LANGS).map(([v, label]) => ({ v, label })), LANG, v => { if (v !== LANG) { keepScan(); setLang(v); } })),
      NATIVE ? bgField() : null,
      NATIVE ? field('Mises à jour', ...(upd?.store
        ? [h('div', { class: 'muted small' }, 'Assurées par le Microsoft Store.')]
        : [segmented([{ v: 'on', label: 'Automatiques' }, { v: 'off', label: 'Désactivées' }], autoUpdate() ? 'on' : 'off', v => {
            try { localStorage.setItem('autoUpdate', v); } catch {}
            if (v === 'off') { upd = null; try { localStorage.removeItem('updKnown'); } catch {} updBar(); bgSync(); }
            else checkUpdate();
            renderOptions();
            refreshHome();
          }),
          h('div', { class: 'row-inline' },
            h('button', { class: 'ghost', 'data-busy': 'updcheck', onclick: () => checkUpdate(true) }, 'Vérifier maintenant')),
          h('div', { class: 'muted small' }, 'Vérification sur GitHub, installation signée en un clic, aucune donnée envoyée.')])) : null,
    ];
  } else if (optTab === 'tray') {
    fields = [
      NATIVE ? taskbarField() : null,
      NATIVE ? batAlertField() : null,
    ];
  } else {
    fields = [
      NATIVE ? field('Son',
        segmented([{ v: 'off', label: 'Périphériques seulement' }, { v: 'on', label: 'Tout afficher' }], audioAll() ? 'on' : 'off', v => {
          try { localStorage.setItem('audioAll', v); } catch {}
          renderOptions();
          audioPoll();
        }),
        h('div', { class: 'muted small' }, 'Par défaut : casques, micros, DAC et enceintes USB/Bluetooth. « Tout afficher » ajoute HDMI et sorties carte mère.')) : null,
      NATIVE && typeof orgbAdminRow === 'function' ? orgbAdminRow() : null,
      NATIVE ? field('Diagnostics',
        segmented([{ v: 'on', label: 'Envoi automatique' }, { v: 'off', label: 'Jamais' }], diagAuto() === 'on' ? 'on' : 'off', v => {
          try { localStorage.setItem('diagAuto', v); } catch {}
          renderOptions();
          if (v === 'on') diagMaybeAuto();
        }),
        h('div', { class: 'muted small' }, 'En cas d’appareil non connecté ou d’erreur interne : envoie un diagnostic anonymisé (sans nom ni numéro de série).'),
        h('div', { class: 'row-inline' },
          h('button', { disabled: diagBusy, onclick: sendPcDiag }, 'Envoyer le diagnostic du PC'),
          h('button', { class: 'ghost', onclick: () => diagDialog() }, 'Avec un message ou un appareil…'))) : null,
      NATIVE && typeof confirmSetAuto === 'function' ? field('Confirmations',
        segmented([{ v: 'on', label: 'Prévenir le développeur' }, { v: 'off', label: 'Jamais' }], confirmAuto() === 'on' ? 'on' : 'off', v => {
          confirmSetAuto(v);
          renderOptions();
        }),
        h('div', { class: 'muted small' }, 'Signale anonymement quel modèle fonctionne pour le passer de « expérimental » à « confirmé ».')) : null,
      field('Sauvegardes',
        h('div', { class: 'muted small' }, 'Copie automatique avant la première modification d’un appareil (« Remettre d’origine » sur chaque page).')),
      field('À propos',
        h('div', {}, h('strong', {}, 'PeriphHub ' + (report?.version || '')), h('span', { class: 'muted' }, ' · logiciel libre, licence GPL-3.0')),
        h('div', { class: 'muted small' }, 'github.com/Sharkytihno/PeriphHub · PeriphHub n’écrit jamais de firmware.')),
    ];
  }
  $('optBody').replaceChildren(...fields.filter(Boolean));
}

// ---------- Envoi du diagnostic (sans compte) ----------
// Relais du projet (server/diag-relay) : il en fait un ticket dans un dépôt GitHub privé.
// Rien ne part sans action de l'utilisateur : un clic sur « Envoyer », ou l'envoi automatique
// qu'il a accepté (Options → Diagnostics, ou la question posée sur l'accueil).
var DIAG_URL = 'https://sharkywedding.fr/periphhub/diag';
var diagBusy = false; // var : refreshHome peut tourner avant cette ligne
function diagAuto() { try { return localStorage.getItem('diagAuto'); } catch { return null; } }
var diagKinds = d => ['souris', 'clavier', 'casque', 'manette'].includes(d.kind);
// Appareils standards exclus de la question et de l'envoi automatique (le bouton « Signaler » reste)
var diagMissing = () => undetected().filter(d => diagKinds(d) && !diagStandard(d));
var diagName = d => d.product || d.catalog_name || d.vid + ':' + d.pid;
var diagIdOf = d => (d.vid + ':' + d.pid).toUpperCase();
// Empreinte du problème : même version et mêmes appareils en échec → pas de second envoi automatique
var diagSignature = list => (report?.version || '') + '|' + list.map(diagIdOf).sort().join(',');
// Problèmes déjà envoyés automatiquement (les 30 derniers)
function diagSentList() { try { return JSON.parse(localStorage.getItem('diagSentList')) || []; } catch { return []; } }
function diagMarkSent(sig) {
  try { localStorage.setItem('diagSentList', JSON.stringify([...diagSentList().filter(s => s !== sig), sig].slice(-30))); } catch {}
}

// Appareils proposés dans « Appareil concerné » : connectés, puis détectés
function diagDevices() {
  const out = new Map();
  for (const i of drvLive.values()) if (i.dev && drvDiagId(i)) out.set(drvDiagId(i), i.name);
  for (const d of report?.devices || []) if (interesting(d) && !out.has(diagIdOf(d))) out.set(diagIdOf(d), diagName(d));
  return [...out].map(([id, name]) => ({ id, name }));
}

//   auto    : envoi automatique (accepté dans les Options) ; sinon clic sur « Envoyer »
//   comment : ce que l'utilisateur dit du problème ; focus : appareils en cause (« VID:PID »)
//   sig     : empreinte du problème, retenue une fois envoyé ; title : objet du ticket
var diagRetryAt = 0; // envoi automatique raté (réseau, relais) : pas de nouvel essai avant 10 min
async function sendDiag(auto, { comment = '', focus = null, sig = null, title = '' } = {}) {
  if (!NATIVE || diagBusy) return false;
  diagBusy = true;
  if (!auto) refreshHome();
  try {
    const missing = diagMissing();
    const ids = focus || missing.map(diagIdOf);
    const names = focus ? focus.map(id => diagDevices().find(d => d.id === id)?.name || id) : missing.map(diagName);
    const summary = [title || names.slice(0, 3).join(', '), String(comment).trim()].filter(Boolean).join(' : ').replace(/\s+/g, ' ').slice(0, 110);
    const r = await fetch(DIAG_URL, {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain' }, // requête « simple » : pas de vérification CORS préalable
      body: JSON.stringify({ version: report?.version || '', text: await fullDiag(null, { comment, focus: ids, probes: !auto }), summary, auto }),
    });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(j.error || 'HTTP ' + r.status);
    if (sig) diagMarkSent(sig);
    toast(auto ? 'Diagnostic envoyé automatiquement au développeur de PeriphHub' : 'Diagnostic envoyé, merci ! Le développeur va s’en servir pour corriger.', 'ok');
    return true;
  } catch (e) {
    if (!auto) toast('Envoi impossible (' + (e.message || e) + ') : utilisez « Copier le diagnostic » et envoyez-le vous-même.', 'err');
    else { console.warn('[PeriphHub] envoi automatique du diagnostic', e.message || e); diagRetryAt = Date.now() + 600000; }
    return false;
  } finally {
    diagBusy = false;
    refreshHome();
  }
}

// Diagnostic global en un clic (accueil, Options) : tout le PC, sans commentaire ni appareil choisi
function sendPcDiag() {
  return sendDiag(false, { title: 'Diagnostic du PC', focus: [] });
}

// Envoi manuel : l'utilisateur dit sur quel appareil et ce qui ne marche pas (le diagnostic suffit
// alors à corriger du premier coup) et peut lire exactement ce qui part
function diagDialog(focus = '') {
  if (!NATIVE) return;
  const devs = diagDevices();
  if (focus && !devs.some(d => d.id === focus)) devs.unshift({ id: focus, name: 'Appareil' });
  const sel = h('select', { onchange: () => det.open && preview() },
    h('option', { value: '' }, 'Plusieurs, ou je ne sais pas'),
    devs.map(d => h('option', { value: d.id, selected: d.id === focus }, `${d.name} (${d.id})`)));
  const area = h('textarea', { rows: 4, maxlength: 1500,
    placeholder: 'Exemple : ma souris n’apparaît pas ; le DPI revient à 800 après la mise en veille ; le casque ne garde pas le retour micro…' });
  const opts = () => ({ comment: area.value, focus: sel.value ? [sel.value] : null });
  // <code> : le texte envoyé reste en français (le développeur le lit tel quel), pas traduit à l'écran
  const code = h('code');
  const preview = async () => { code.textContent = '…'; try { code.textContent = await fullDiag(null, { ...opts(), probes: true }); } catch (e) { code.textContent = String(e); } };
  const det = h('details', { ontoggle: () => det.open && preview() }, h('summary', {}, 'Voir exactement ce qui sera envoyé'), h('pre', { class: 'diagprev' }, code));
  const send = h('button', { onclick: async () => {
    send.disabled = true;
    send.textContent = 'Envoi…';
    if (await sendDiag(false, opts())) m.close();
    else { send.disabled = false; send.textContent = 'Envoyer'; }
  } }, 'Envoyer');
  const m = modal(
    h('header', { class: 'dhead' }, h('h3', {}, 'Obtenir de l’aide'),
      h('button', { class: 'x', title: 'Fermer', 'aria-label': 'Fermer', onclick: () => m.close() }, '×')),
    h('label', { class: 'stack tight' }, h('span', { class: 'muted small' }, 'Appareil concerné'), sel),
    h('label', { class: 'stack tight' }, h('span', { class: 'muted small' }, 'Ce qui ne marche pas (facultatif, mais ça aide beaucoup)'), area),
    h('p', { class: 'muted small' }, 'Le diagnostic contient la version de Windows, la liste des appareils USB, ce que PeriphHub a essayé '
      + 'et ses derniers échanges avec l’appareil concerné. Ni numéro de série, ni nom d’utilisateur, ni fichier. '
      + 'Il arrive dans un dépôt GitHub privé, lu seulement par le développeur.'),
    det,
    h('footer', { class: 'dfoot' },
      h('div', { class: 'row-inline' }, h('button', { class: 'ghost', onclick: () => copyDiag(null, opts()) }, 'Copier plutôt'),
        h('button', { class: 'ghost', onclick: reportProblem }, 'Ouvrir un ticket GitHub')),
      h('div', { class: 'row-inline' }, h('button', { class: 'ghost', onclick: () => m.close() }, 'Annuler'), send)));
  setTimeout(() => area.focus(), 60);
}

// Envoi automatique accepté : une fois par problème, quand les pilotes ont eu le temps d'essayer
// (souris sans fil en veille…) — au plus tôt 2 minutes après le lancement. Aussi une fois par erreur
// interne de cette version (erreurs.log), pour qu'elle soit corrigée sans attendre un signalement.
var diagStart = Date.now();
async function diagMaybeAuto() {
  if (diagAuto() !== 'on' || !report || diagBusy || Date.now() - diagStart < 120000 || Date.now() < diagRetryAt) return;
  const sent = diagSentList();
  const missing = diagMissing();
  if (missing.length && !sent.includes(diagSignature(missing))) return sendDiag(true, { sig: diagSignature(missing) });
  let errs = [];
  try { errs = (await nativeInvoke('sys_info')).errors || []; } catch {}
  // « date · version · fil · emplacement · message » : même emplacement et même message = même erreur
  const err = errs.map(l => l.split(' · ')).filter(p => p[1] === report.version).map(p => [p[1], p[3], p[4]].join(' · ')).pop();
  if (err && !sent.includes('erreur|' + err)) sendDiag(true, { focus: [], title: 'Erreur interne ' + err.split(' · ')[1], sig: 'erreur|' + err });
}
if (NATIVE) setInterval(() => { if (!document.hidden) diagMaybeAuto(); }, 30000);

// Question posée une fois, sur l'accueil, quand une souris, un clavier, un casque ou une manette
// détecté n'a pas pu être connecté (après 1 minute, le temps que les pilotes essaient)
function diagAsk() {
  if (!NATIVE || !report || diagAuto() || Date.now() - diagStart < 60000) return null;
  const missing = diagMissing();
  if (!missing.length) return null;
  const choose = v => {
    try { localStorage.setItem('diagAuto', v); } catch {}
    if (v === 'on') sendDiag(true, { sig: diagSignature(missing) });
    else refreshHome();
  };
  return h('div', { class: 'notice' },
    h('p', {}, h('strong', {}, 'PeriphHub n’a pas réussi à se connecter à : ' + missing.map(diagName).join(', ') + '.')),
    h('p', { class: 'muted small' }, 'Envoyer le diagnostic au développeur pour qu’il corrige ? Il contient la liste des appareils USB et ce que PeriphHub a essayé, '
      + 'sans numéro de série ni information personnelle. Modifiable ensuite dans les Options.'),
    h('div', { class: 'row-inline' },
      h('button', { onclick: () => choose('on') }, 'Oui, envoyer (et à l’avenir aussi)'),
      h('button', { class: 'ghost', onclick: () => { try { localStorage.setItem('diagAuto', 'off'); } catch {} sendDiag(false); } }, 'Envoyer juste cette fois'),
      h('button', { class: 'ghost', onclick: () => choose('off') }, 'Non merci')));
}

// ---------- Une appli, pas une page web ----------
// La WebView garde les raccourcis d'un navigateur : F5 ou Ctrl+R rechargeaient toute l'interface (appareils
// reconnectés, analyse refaite), Ctrl+P ouvrait l'impression, Ctrl+F la recherche, et le clic droit
// proposait « Enregistrer sous » ou « Imprimer ». F5 et Ctrl+R relancent maintenant l'analyse (comme
// « Actualiser ») ; le clic droit reste là où il sert : champs de saisie et texte sélectionné (copier).
if (NATIVE) {
  window.addEventListener('keydown', e => {
    const k = e.key.toLowerCase(), ctrl = e.ctrlKey || e.metaKey;
    if (e.shiftKey && ctrl && k === 'r') return; // rechargement complet gardé pour le développement
    if (e.key === 'F5' || (ctrl && k === 'r')) {
      e.preventDefault();
      if (!document.querySelector('.overlay')) rescan();
    } else if (e.key === 'F3' || e.key === 'F7' || (ctrl && ['p', 'f', 'g', 'j', 's', 'u', 'o'].includes(k))) {
      e.preventDefault();
    }
  }, true);
  window.addEventListener('contextmenu', e => {
    if (e.target.closest?.('input, textarea, [contenteditable]') || String(getSelection() || '').trim()) return;
    e.preventDefault();
  });
}

// ---------- Démarrage ----------

bgSync();
bgLoad();
// Version de PeriphHub sous son nom, en haut de la barre latérale
if (NATIVE) window.__TAURI__.app.getVersion().then(v => { $('appVer').textContent = 'Version ' + v; }, () => {});
// Rechargé pour changer de langue : l'analyse d'avant le rechargement est reprise telle quelle
const keptReport = NATIVE ? keptScan() : null;
if (keptReport) { report = keptReport.report; journal = keptReport.journal || []; $('copyReport').disabled = false; }
showTab((() => { try { return localStorage.getItem('tab'); } catch { return null; } })() || 'home');
if (keptReport) applyReport(); else rescan();
if (window.omApi) [window.omApi.driver, window.omApi.readOnlyDriver, ...(window.omApi.keyboardDrivers || [])].filter(Boolean).forEach(registerDriver);
driversStart();
// Batterie et état relus régulièrement sur l'accueil (fenêtre visible seulement)
setInterval(() => { if (!document.hidden && !$('home').hidden) refreshHome(); }, 30000);
