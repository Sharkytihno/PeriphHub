// PeriphHub — haut de la page Optimisation : le mode du PC en un clic, et les améliorations sans risque en un
// clic. Rien de nouveau n'est piloté ici : les ventilateurs passent par js/fancontrol.js, la carte graphique et
// les réglages de Windows par js/tune.js, avec leurs bornes et leurs avertissements.

// fan : profil de tous les ventilateurs (FC_PRESETS ; null = automatique) ; gpu : préréglage de profiles.rs (null = usine)
const PC_MODES = [
  { id: 'quiet', name: 'Silencieux', icon: 'moon', desc: 'Le moins de bruit possible : bureau, films, nuit.', fan: 'Silencieux', gpu: 'Silence-Éco' },
  { id: 'balanced', name: 'Équilibré', icon: 'scale', desc: 'Le bon réglage pour tous les jours.', fan: 'Équilibré', gpu: 'Équilibré', best: true },
  { id: 'perf', name: 'Performance', icon: 'bolt', desc: 'Pour jouer : le PC reste frais, il s’entend plus.', fan: 'Performance', gpu: 'Performance' },
  { id: 'factory', name: 'D’origine', icon: 'undo', desc: 'Comme si PeriphHub n’avait rien réglé.', fan: null, gpu: null },
];
const MODE_ICON = {
  moon: 'M20 14.5A8 8 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z',
  scale: 'M12 4v16M7 20h10M5 7h14M5 7l-3 6a3 3 0 0 0 6 0zM19 7l-3 6a3 3 0 0 0 6 0z',
  bolt: 'M13 2 5 13.5h6L10 22l9-12h-6.5z',
  undo: 'M9 14 4 9l5-5M4 9h11a5 5 0 0 1 0 10h-3',
};
let modeBusy = null; // mode en cours d'application

// Ce que PeriphHub peut piloter sur ce PC, en ce moment
function modeParts() {
  const v = typeof sensLast !== 'undefined' ? sensLast : null;
  const fans = v && typeof fcOutputs === 'function' && (v.fan || fcAdlxOn()) ? fcOutputs(v).filter(o => fcUsed(v, o)) : [];
  const gpu = tuneSelectedGpu();
  return { v, fans: fans.length, gpu: gpu?.tuning_supported ? gpu : null, gpuOk: !!gpu?.tuning_supported && tuneIsTier2Accepted() };
}

// État de chaque partie pour ce mode, lu sur le matériel : true = en place
function modeState(m, parts) {
  const fan = parts.fans ? fcGlobalActive(parts.v) === (m.fan || 'auto') : null;
  let gpu = null;
  if (parts.gpuOk) {
    const cur = tuneActivePreset(parts.gpu, tuneUi.diag.gpu_presets || [], tuneUi.info.state?.gpu_profile_name);
    gpu = m.gpu ? cur?.label === m.gpu : tuneAtFactory(parts.gpu);
  }
  return { fan, gpu };
}
// Actif : les ventilateurs suivent ce mode ; la carte graphique aussi, ou elle est revenue à l'usine (redémarrage)
function modeActive(parts) {
  if (modeBusy) return modeBusy;
  const on = PC_MODES.find(m => {
    const s = modeState(m, parts);
    return s.fan == null ? s.gpu === true : s.fan && (s.gpu !== false || tuneAtFactory(parts.gpu));
  });
  return on?.id || null;
}

async function modeApply(m) {
  if (modeBusy) return;
  modeBusy = m.id;
  renderTune();
  try {
    const parts = modeParts();
    if (parts.fans) await fcApplyGlobal(m.fan ? FC_PRESETS.find(p => p.name === m.fan) : null);
    if (parts.gpuOk) {
      const p = m.gpu && (tuneUi.diag.gpu_presets || []).find(x => x.label === m.gpu);
      if (p) await tuneApplyGpuPreset(parts.gpu, p);
      else if (!m.gpu && !tuneAtFactory(parts.gpu)) await tuneResetGpu(parts.gpu.vendor);
    }
  } finally {
    modeBusy = null;
    renderTune();
  }
}

function modeSvg(name) {
  const box = h('div', { class: 'micon', 'aria-hidden': 'true' });
  box.innerHTML = `<svg viewBox="0 0 24 24"><path d="${MODE_ICON[name]}"/></svg>`;
  return box;
}

function renderModes() {
  const parts = modeParts();
  if (!parts.fans && !parts.gpu) {
    // Ventilateurs pas encore accessibles : une phrase et le bon bouton, plutôt que des modes sans effet
    return h('section', { class: 'card modeoff' }, h('div', {}, h('h3', {}, 'Choisir le bruit et la fraîcheur du PC en un clic'),
      h('div', { class: 'muted small' }, 'Activez d’abord les capteurs : PeriphHub pourra alors régler les ventilateurs pour vous.')),
      h('button', { onclick: () => showTab('temps') }, 'Activer les capteurs'));
  }
  const active = modeActive(parts);
  const what = [parts.fans ? (parts.fans > 1 ? `les ${parts.fans} ventilateurs` : 'le ventilateur') : null, parts.gpuOk ? 'la carte graphique' : null].filter(Boolean).join(' et ');
  return h('section', { class: 'modes' },
    h('div', { class: 'bhead' }, h('h3', {}, 'Comment voulez-vous votre PC ?'),
      h('span', { class: 'muted small' }, active ? (what ? `Règle ${what}` : '') : 'En ce moment : réglage personnalisé')),
    h('div', { class: 'modegrid', role: 'group' }, PC_MODES.map(m => {
      const on = m.id === active;
      return h('button', { class: 'mode' + (on ? ' on' : ''), 'data-busy': 'mode-' + m.id, 'aria-pressed': String(on), disabled: !!modeBusy && !on || !what, onclick: () => modeApply(m) },
        modeSvg(m.icon), h('strong', {}, m.name), h('span', { class: 'mdesc' }, m.desc),
        h('span', { class: 'mtag' }, on ? (modeBusy ? 'Réglage en cours…' : '✓ Actif') : m.best ? 'Conseillé' : 'Choisir'));
    })),
    parts.gpu && !parts.gpuOk ? h('div', { class: 'row-inline modenote' },
      h('span', { class: 'muted small' }, 'Ces modes peuvent aussi régler la carte graphique, une fois son avertissement lu et accepté.'),
      h('button', { class: 'ghost mini', onclick: () => { tuneUi.tier = 2; renderTune(); } }, 'Lire l’avertissement')) : null);
}

// ---------- Améliorations en un clic ----------

// Réglages de Windows sans risque et annulables ; le BIOS et la carte graphique restent un choix à part
const boostAuto = gains => gains.filter(f => /^fix_/.test(f.action_id));

async function tuneBoost() {
  const gains = boostAuto((tuneUi.diag?.report?.findings || []).filter(f => f.severity !== 'ok' && f.action_id));
  const hz = gains.find(f => f.action_id.startsWith('fix_display_hz:')); // demande une confirmation : en dernier
  let done = 0;
  const bad = [];
  for (const f of gains.filter(x => !x.action_id.startsWith('fix_display_hz:'))) {
    const i = f.action_id.indexOf(':');
    try {
      await tuneSafeInvoke('tune_fix_action', i < 0 ? { action: f.action_id } : { action: f.action_id.slice(0, i), param: f.action_id.slice(i + 1) });
      done++;
    } catch (e) { bad.push(tuneErr(e)); }
  }
  if (bad.length) toast(bad[0], 'err');
  if (done) toast(done > 1 ? `${done} améliorations faites` : 'Amélioration faite');
  await tuneLoadAll(false);
  if (hz) await tuneRunFindingAction(hz.action_id);
}

function renderBoost(gains, score, hardware) {
  const auto = boostAuto(gains);
  return h('section', { class: 'dhero boost' },
    h('div', { class: 'ring', style: `--p:${score};--rc:${score >= 80 ? 'var(--ok)' : 'var(--warn)'}`, role: 'img', 'aria-label': `Score ${score} sur 100` }, h('strong', {}, String(score)), h('span', {}, 'sur 100')),
    h('div', { class: 'boosttxt' },
      h('h3', {}, auto.length ? (auto.length > 1 ? `${auto.length} améliorations possibles en un clic` : '1 amélioration possible en un clic')
        : gains.length ? 'Tout ce que PeriphHub peut faire seul est fait' : 'Rien à améliorer : votre PC est bien réglé'),
      h('div', { class: 'muted small' }, hardware),
      auto.length ? h('div', { class: 'muted small' }, 'Sans risque : « Tout annuler », en haut, remet comme avant.') : null),
    auto.length ? h('button', { class: 'lg', 'data-busy': 'boost', onclick: tuneBoost }, auto.length > 1 ? 'Tout améliorer' : 'Améliorer') : null);
}
