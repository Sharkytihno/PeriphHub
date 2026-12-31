// PeriphHub — Page Optimisation : les améliorations d'abord, en mots simples ; carte graphique (palier 2) et
// processeur / mémoire (palier 3) dans « Aller plus loin », derrière leur avertissement légal versionné.

const tuneUi = {
  tier: 1,
  gpuIdx: 0,
  info: null,
  diag: null,
  bench: null,
  metrics: null,
  busy: false,
  pollTimer: 0,
  guide: false,    // guide du BIOS affiché sous la liste
  moreOpen: false, // « Aller plus loin » déplié
  hzConfirm: null, // { device, prevHz, newHz, timer, left }
  persistGpu: false, // opt-in explicite après validation de stabilité (I13)
  persistCpu: false,
  amdCoAll: -15,
};

function tuneSafeInvoke(cmd, args = {}) {
  if (typeof nativeInvoke === 'function') return nativeInvoke(cmd, args);
  return Promise.reject(new Error('Mode navigateur sans backend natif'));
}

// Message d'erreur du moteur ; en anglais, un message rare encore en français est annoncé comme tel
function tuneErr(e) {
  const fr = String(e?.message || e);
  const out = typeof tx === 'function' ? tx(fr) : fr;
  return typeof LANG !== 'undefined' && LANG === 'en' && out === fr ? `The operation failed. Technical details, in French: ${fr}` : out;
}

function tuneSelectedGpu() {
  const gpus = tuneUi.diag?.gpus || [];
  if (!gpus.length) return null;
  if (tuneUi.gpuIdx < 0 || tuneUi.gpuIdx >= gpus.length) tuneUi.gpuIdx = 0;
  return gpus[tuneUi.gpuIdx];
}

function tuneIsTier2Accepted() {
  const disc = tuneUi.info?.state?.disclaimer || {};
  const wantV = tuneUi.info?.notices?.tier2?.version ?? 2;
  return !!disc.tier2_gpu_accepted && disc.tier2_version === wantV;
}

function tuneIsTier3Accepted() {
  const disc = tuneUi.info?.state?.disclaimer || {};
  const wantV = tuneUi.info?.notices?.tier3?.version ?? 2;
  return tuneIsTier2Accepted() && !!disc.tier3_expert_accepted && disc.tier3_version === wantV;
}

function tuneOpen() {
  if (!$('tune')) return;
  const refBtn = $('tuneRefresh');
  const rbBtn = $('tuneRollback');
  if (refBtn && !refBtn._bound) {
    refBtn._bound = true;
    refBtn.onclick = () => tuneLoadAll(true);
  }
  if (rbBtn && !rbBtn._bound) {
    rbBtn._bound = true;
    rbBtn.onclick = () => tuneRollbackAll();
  }
  tuneLoadAll(false);
  tuneStartPolling();
}

function tuneStartPolling() {
  if (tuneUi.pollTimer) return;
  tuneUi.pollTimer = setInterval(async () => {
    const sec = $('tune');
    if (!sec || sec.hidden) {
      clearInterval(tuneUi.pollTimer);
      tuneUi.pollTimer = 0;
      return;
    }
    // Rien à rafraîchir : fenêtre fermée, ou premier écran (aucune mesure en direct)
    if (document.hidden || (tuneUi.tier === 1 && !tuneUi.bench?.running)) return;
    try {
      const sel = tuneSelectedGpu();
      const [b, m] = await Promise.all([
        tuneSafeInvoke('tune_bench_status').catch(() => null),
        tuneSafeInvoke('tune_gpu_metrics', sel ? { vendor: sel.vendor } : {}).catch(() => null),
      ]);
      const wasRunning = !!tuneUi.bench?.running;
      if (b) tuneUi.bench = b;
      if (m) tuneUi.metrics = m;
      if (wasRunning && !b?.running) {
        // Fin d'un test : réaffiche le panneau complet (tableau comparatif inclus)
        renderTune();
      } else if (tuneUi.tier === 2 || tuneUi.tier === 3) {
        // Mise à jour chirurgicale en place : ne détruit JAMAIS les cases à cocher ni les curseurs !
        updateTuneLive();
      }
    } catch {}
  }, 1500);
}

/** Met à jour uniquement les conteneurs live (`#tuneLiveMetrics` et `#tuneBenchLive`) sans recréer le DOM. */
function updateTuneLive() {
  const mBox = $('tuneLiveMetrics');
  if (mBox) {
    mBox.textContent = '';
    if (mBox.children) mBox.children.length = 0;
    const m = tuneUi.metrics;
    if (m) {
      const delta = (m.temp_hotspot_c != null && m.temp_edge_c != null)
        ? Math.round((m.temp_hotspot_c - m.temp_edge_c) * 10) / 10 : null;
      mBox.append(
        metricTile('Charge', tuneFormatOpt(m.usage_pct != null ? Math.round(m.usage_pct) : null, '%')),
        metricTile('Fréquence', tuneFormatOpt(m.gpu_clock_mhz, 'MHz')),
        metricTile('Température', tuneFormatOpt(m.temp_edge_c != null ? Math.round(m.temp_edge_c) : null, '°C')),
        metricTile('Point chaud', tuneFormatOpt(m.temp_hotspot_c != null ? Math.round(m.temp_hotspot_c) : null, '°C')),
        metricTile('Écart', tuneFormatOpt(delta, '°C')),
        metricTile('Mémoire', tuneFormatOpt(m.temp_vram_c != null ? Math.round(m.temp_vram_c) : null, '°C')),
        metricTile('Puissance', tuneFormatOpt(m.power_w != null ? Math.round(m.power_w) : null, 'W')),
        metricTile('Ventilateur', m.fan_rpm != null ? `${m.fan_rpm} tr/min` : tuneFormatOpt(m.fan_pct, '%')),
      );
    }
  }
  const bBox = $('tuneBenchLive');
  if (bBox) {
    bBox.textContent = '';
    if (bBox.children) bBox.children.length = 0;
    const b = tuneUi.bench || {};
    if (b.running || b.phase) {
      const pct = b.total_s > 0 ? Math.min(100, Math.round((b.elapsed_s / b.total_s) * 100)) : 0;
      bBox.append(
        h('div', { class: 'row small' },
          h('span', {}, `État : ${b.phase || 'prêt'} (${b.mode || ''})`),
          h('span', { class: b.errors > 0 ? 'err' : 'muted' }, `${Math.round(b.elapsed_s || 0)}/${Math.round(b.total_s || 0)} s · erreurs : ${b.errors || 0}`)),
        h('div', { class: 'tune-bar' }, h('div', { class: 'tune-bar-fill', style: `width:${pct}%` })),
        b.error ? h('div', { class: 'tune-note err small' }, b.error) : null,
      );
    }
  }
}

async function tuneLoadAll(forceToast = false) {
  if (tuneUi.busy) return;
  tuneUi.busy = true;
  setStatus('tuneStatus', 'Analyse…');
  try {
    const [info, diag, bench, metrics] = await Promise.all([
      tuneSafeInvoke('tune_info'),
      tuneSafeInvoke('tune_diag'),
      tuneSafeInvoke('tune_bench_status').catch(() => null),
      tuneSafeInvoke('tune_gpu_metrics').catch(() => null),
    ]);
    tuneUi.info = info;
    tuneUi.diag = diag;
    tuneUi.bench = bench;
    tuneUi.metrics = metrics;
    if (diag?.cpu?.amd_co_offsets?.length) {
      tuneUi.amdCoAll = Math.min(0, Math.max(-50, diag.cpu.amd_co_offsets[0]));
    }
    tuneUpdateBadge();
    setStatus('tuneStatus', '');
    if (forceToast && typeof toast === 'function') toast('Analyse actualisée');
  } catch (e) {
    setStatus('tuneStatus', 'Erreur d’analyse', 'err');
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  } finally {
    tuneUi.busy = false;
    renderTune();
  }
}

function tuneUpdateBadge() {
  const badge = $('tuneBadge');
  if (!badge) return;
  const alert = tuneUi.info?.state?.alert_banner;
  const gains = tuneUi.diag?.report?.free_gains_count || 0;
  if (alert) {
    badge.textContent = '!';
    badge.classList.add('tune-badge-err');
    badge.hidden = false;
  } else if (gains > 0) {
    badge.textContent = String(gains);
    badge.classList.remove('tune-badge-err');
    badge.hidden = false;
  } else {
    badge.hidden = true;
  }
}

function tuneFormatOpt(v, unit = '') {
  return v == null || Number.isNaN(v) ? '—' : `${v}${unit ? ' ' + unit : ''}`;
}

function tuneClampAmdCo(v) {
  const n = Math.round(Number(v) || 0);
  return Math.min(0, Math.max(-50, n));
}

function tuneRenderAlerts() {
  const box = $('tuneAlerts');
  if (!box) return;
  box.textContent = '';
  if (box.children) box.children.length = 0;

  if (tuneUi.hzConfirm) {
    const c = tuneUi.hzConfirm;
    box.append(h('div', { class: 'card tune-banner warn' },
      h('div', { class: 'row' },
        h('div', {},
          h('strong', {}, `Confirmer le passage à ${c.newHz} Hz ?`),
          h('div', { class: 'muted small' }, `Retour automatique à ${c.prevHz} Hz dans ${c.left} s.`)),
        h('div', { class: 'row-inline' },
          h('button', { onclick: () => tuneConfirmDisplayHz(true) }, 'Garder'),
          h('button', { class: 'ghost', onclick: () => tuneConfirmDisplayHz(false) }, `Revenir à ${c.prevHz} Hz`)))));
  }

  const alert = tuneUi.info?.state?.alert_banner;
  if (alert) {
    box.append(h('div', { class: 'card tune-banner err' },
      h('div', { class: 'row' },
        h('div', {},
          h('strong', {}, `Réglage retiré par sécurité (${{ cpu: 'processeur', gpu: 'carte graphique' }[alert.scope] || 'processeur et carte graphique'})`),
          h('div', { class: 'small' }, alert.reason),
          h('div', { class: 'muted small' }, `Le ${alert.at}. Votre PC est revenu aux valeurs d’usine.`)),
        h('div', { class: 'row-inline' },
          h('button', { onclick: () => tuneRearm(alert.scope === 'cpu' ? 'cpu' : alert.scope === 'gpu' ? 'gpu' : 'all') }, 'Réactiver')))));
  }

  if (tuneUi.info?.privileged_ready && tuneUi.info.stale) {
    box.append(h('div', { class: 'card tune-banner warn' },
      h('div', { class: 'row' },
        h('div', {},
          h('strong', {}, 'Une partie de l’Optimisation est à mettre à jour'),
          h('div', { class: 'muted small' }, 'Le service installé date d’une version précédente de PeriphHub.')),
        h('button', { onclick: () => tuneInstallService('install') }, 'Mettre à jour'))));
  }
}

function renderTune() {
  tuneRenderAlerts();
  const body = $('tuneBody');
  if (!body) return;
  body.textContent = '';
  if (body.children) body.children.length = 0;

  if (!tuneUi.diag || !tuneUi.info) {
    body.append(h('div', { class: 'card muted' }, 'Analyse en cours…'));
    return;
  }

  if (tuneUi.tier === 1) { renderTier1(body); return; }
  const gpu = tuneUi.tier === 2;
  body.append(h('div', { class: 'tune-back' },
    h('button', { class: 'ghost small', onclick: () => { tuneUi.tier = 1; renderTune(); } }, '← Retour'),
    h('h3', {}, gpu ? 'Carte graphique' : 'Processeur et mémoire'),
    h('span', { class: 'muted small' }, gpu ? 'Palier 2' : 'Palier 3')));
  if (gpu) renderTier2(body, tuneIsTier2Accepted());
  else renderTier3(body, tuneIsTier3Accepted());
}

// ---------- Palier 1 : ce qu'on peut améliorer, puis le reste replié ----------

const TUNE_RANK = { critical: 0, warn: 1, info: 2 };

function renderTier1(body) {
  const { report, input, ram_guide } = tuneUi.diag;
  const all = report.findings || [];
  const todo = all.filter(f => f.severity !== 'ok').sort((a, b) => (TUNE_RANK[a.severity] ?? 3) - (TUNE_RANK[b.severity] ?? 3));
  const gains = todo.filter(f => f.action_id);
  const watch = todo.filter(f => !f.action_id);
  const fine = all.filter(f => f.severity === 'ok');

  const line = (f, main) => h('div', { class: `card tune-finding sev-${f.severity}` },
    h('div', { class: 'row' },
      h('div', { class: 'tune-fmeta' },
        h('strong', {}, f.severity === 'critical' ? h('span', { class: 'tune-dot sev-critical' }) : null, f.title),
        h('div', { class: 'muted small' }, f.detail)),
      f.action_id ? h('button', { class: main ? '' : 'ghost', onclick: () => tuneRunFindingAction(f.action_id) }, f.action_label || 'Appliquer') : null));
  const list = (items, first) => h('div', { class: 'tune-list' }, ...items.map((f, i) => line(f, first && i === 0)));

  body.append(h('div', { class: 'tune-head' },
    h('h3', {}, gains.length ? (gains.length > 1 ? `${gains.length} améliorations possibles` : '1 amélioration possible')
      : 'Rien à améliorer : votre PC est bien réglé'),
    h('div', { class: 'muted small' }, [input.cpu_name, tuneSelectedGpu()?.name].filter(Boolean).join(' · '))));
  if (gains.length) body.append(list(gains, true));
  if (tuneUi.guide && ram_guide) body.append(renderBiosGuideCard(ram_guide, true));
  if (watch.length) {
    body.append(h('h3', { class: 'tune-sub' }, 'À surveiller'));
    body.append(list(watch, false));
  }
  body.append(renderTuneMore());
  body.append(h('details', { class: 'compact-more tune-ok-box' },
    h('summary', {}, 'Ce qui a été vérifié', h('span', { class: 'muted small' }, `Score ${report.score}/100`)),
    fine.length ? list(fine, false) : null,
    h('div', { class: 'muted small' },
      `${input.board_name || 'Carte mère'} · BIOS ${input.bios_version || '?'} · Intégrité de la mémoire ${input.hvci_enabled ? 'active' : 'inactive'} · PawnIO ${input.pawnio_installed ? input.pawnio_version : 'absent'}`),
    (input.anticheats_detected || []).length
      ? h('div', { class: 'muted small' }, `Anti-triche jamais modifié : ${input.anticheats_detected.join(', ')}`) : null));
}

// Réglages avancés, service et confirmation du matériel : repliés, une ligne chacun
function renderTuneMore() {
  const info = tuneUi.info;
  const qual = tuneNeedsQualification(tuneUi.diag);
  const open = tier => () => { tuneUi.tier = tier; renderTune(); };
  const row = (title, text, ...buttons) => h('div', { class: 'tune-more-row' },
    h('div', { class: 'tune-fmeta' }, h('strong', {}, title), h('div', { class: 'muted small' }, text)),
    h('div', { class: 'row-inline' }, ...buttons));
  const box = h('details', { class: 'compact-more tune-more', open: tuneUi.moreOpen },
    h('summary', {}, 'Aller plus loin', h('span', { class: 'muted small' }, 'Carte graphique · Processeur · Réglages gardés au démarrage')),
    row('Carte graphique', 'Moins de chaleur et de bruit, sans jamais dépasser les valeurs d’usine.',
      h('button', { class: 'ghost', onclick: open(2) }, 'Ouvrir')),
    row('Processeur et mémoire', 'Réglages pour experts et tests de stabilité.',
      h('button', { class: 'ghost', onclick: open(3) }, 'Ouvrir')),
    info.privileged_ready
      ? row('Réglages gardés au démarrage', 'Activé. Vos réglages reviennent avec Windows, et sont retirés si le PC plante.',
          info.service && info.service !== 'absent' ? h('button', { class: 'ghost', onclick: () => tuneInstallService('uninstall') }, 'Retirer') : null)
      : row('Garder les réglages au démarrage', 'Installe un service Windows (PeriphHubTuneSvc) qui remet vos réglages, et les retire si le PC plante. Windows demande une autorisation.',
          h('button', { class: 'ghost', onclick: () => tuneInstallService('install') }, 'Activer')),
    qual.needed
      ? row('Matériel pas encore confirmé', `Réglages bloqués par prudence : ${qual.labels.join(' · ')}. Un essai court baisse un peu la puissance, revient aux valeurs d’usine, puis envoie le résultat anonyme au développeur.`,
          qual.hasSoftGpuTest ? h('button', { class: 'ghost', onclick: () => tuneSendQualification('gpu') }, 'Essayer la carte graphique') : null,
          qual.hasSoftCpuTest ? h('button', { class: 'ghost', onclick: () => tuneSendQualification('cpu') }, 'Essayer le processeur') : null,
          h('button', { class: 'ghost', onclick: () => tuneSendQualification('readonly') }, 'Envoyer sans essai'))
      : null);
  box.ontoggle = () => { tuneUi.moreOpen = box.open; };
  return box;
}

function renderBiosGuideCard(guide, open = false) {
  return h('details', { class: 'card tune-guide', open },
    h('summary', {}, h('strong', {}, guide.title)),
    h('ol', { class: 'tune-steps' }, ...(guide.steps || []).map(s => h('li', {}, s))),
    h('div', { class: 'muted small' }, guide.safety_note));
}

// ---------- Portail Disclaimer légal obligatoire ----------

function renderDisclaimerGate(body, notice, tier) {
  let checked = false;
  let adminAck = false;
  const needTier2First = tier === 3 && !tuneIsTier2Accepted();
  const btn = h('button', { disabled: true }, `Accepter et débloquer le Palier ${tier}`);
  btn.onclick = () => tuneAcceptDisclaimer(tier, adminAck);

  const cb = h('input', { type: 'checkbox' });
  cb.onchange = () => { checked = cb.checked; btn.disabled = !checked || needTier2First; };

  const adminCb = h('input', { type: 'checkbox' });
  adminCb.onchange = () => { adminAck = adminCb.checked; };

  body.append(h('div', { class: 'card tune-disclaimer' },
    h('h3', {}, notice.title),
    h('p', { class: 'muted' }, notice.summary),
    needTier2First
      ? h('div', { class: 'tune-note warn small' }, 'Vous devez d’abord accepter l’avertissement du Palier 2 (Optimisation GPU) avant de débloquer le Mode Expert Palier 3.')
      : null,
    h('ul', { class: 'tune-clauses' }, ...(notice.clauses || []).map(c => h('li', {}, c))),
    h('label', { class: 'tune-check' }, cb, h('span', {}, notice.checkbox_label)),
    !tuneUi.info.privileged_ready
      ? h('label', { class: 'tune-check small muted' }, adminCb,
          h('span', {}, 'Je comprends que les opérations sensibles et la persistance système exigent une validation administrateur Windows (UAC).'))
      : null,
    h('div', { class: 'row-inline', style: 'margin-top:12px' }, btn)));
}

// ---------- Palier 2 : Optimisation GPU Intelligente ----------

function renderTier2(body, accepted) {
  if (!accepted) {
    renderDisclaimerGate(body, tuneUi.info.notices.tier2, 2);
    return;
  }

  const gpus = tuneUi.diag.gpus || [];
  const primary = tuneSelectedGpu();
  const presets = tuneUi.diag.gpu_presets || [];

  body.append(h('div', { class: 'card tune-legal-bar small muted' },
    h('div', { class: 'row' },
      h('span', {}, 'Jamais au-dessus des valeurs d’usine, ni en tension ni en puissance. « Verrouiller » retire aussi ces réglages du démarrage.'),
      h('button', { class: 'ghost small', onclick: () => tuneRevokeDisclaimer() }, 'Verrouiller'))));

  if (!primary) {
    body.append(h('div', { class: 'card' },
      h('strong', {}, 'Aucune carte graphique réglable détectée'),
      h('p', { class: 'muted small' }, 'Vérifiez que le pilote officiel AMD, NVIDIA ou Intel est installé.')));
    return;
  }

  const gpuSelector = gpus.length > 1
    ? h('select', {
        onchange: e => { tuneUi.gpuIdx = Number(e.target.value) || 0; renderTune(); },
      }, ...gpus.map((g, idx) => h('option', { value: idx, selected: idx === tuneUi.gpuIdx }, `${g.name} (${g.vendor.toUpperCase()})`)))
    : null;

  const current = tuneActivePreset(primary, presets, tuneUi.info.state?.gpu_profile_name);
  const liveGrid = h('div', { id: 'tuneLiveMetrics', class: 'tune-metrics-grid' });

  body.append(h('div', { class: 'card' },
    h('div', { class: 'row' },
      h('div', {},
        h('div', { class: 'row-inline' },
          h('strong', {}, primary.name),
          h('span', { class: 'tune-tag' }, primary.vendor.toUpperCase()),
          primary.hardware_beta_required
            ? h('span', { class: 'tune-tag warn' }, 'Pas encore confirmée') : null,
          !current && tuneAtFactory(primary) ? h('span', { class: 'chip ok' }, 'Réglages d’usine') : null,
          gpuSelector),
        h('div', { class: 'muted small' },
          `Pilote ${primary.driver_version || '?'} · ${primary.total_vram_mb ? Math.round(primary.total_vram_mb / 1024) + (LANG === 'en' ? ' GB' : ' Go') : '?'} · En ce moment : `
          + (primary.amd_current
            ? `${primary.amd_current.voltage_offset_mv} mV / puissance ${primary.amd_current.power_limit_pct} %`
            : primary.nvidia_current
              ? `puissance ${primary.nvidia_current.power_limit_pct} %`
              : 'lecture seule'))),
      h('button', { class: 'ghost', onclick: () => tuneResetGpu(primary.vendor) }, 'Remettre d’usine')),
    primary.beta_note ? h('div', { class: 'tune-note warn small' }, primary.beta_note) : null,
    liveGrid));

  const persistCb = h('input', { type: 'checkbox', checked: tuneUi.persistGpu });
  persistCb.onchange = () => { tuneUi.persistGpu = persistCb.checked; };

  const cards = h('div', { class: 'tune-presets' });
  for (const p of presets) {
    const spec = primary.vendor === 'amd'
      ? `${p.amd_target.voltage_offset_mv} mV · Puissance ${p.amd_target.power_limit_pct} %`
      : `Puissance ${p.nvidia_target.power_limit_pct} %`;
    const active = p === current;
    cards.append(h('div', { class: 'card tune-preset' + (active ? ' active' : '') },
      h('div', { class: 'row-inline' },
        h('strong', {}, p.label),
        active ? h('span', { class: 'chip ok' }, 'Actif') : null,
        p.badge ? h('span', { class: 'tune-tag ok' }, p.badge) : null),
      h('div', { class: 'muted small' }, p.description),
      h('div', { class: 'tune-spec' }, spec),
      h('button', {
        disabled: !primary.tuning_supported,
        onclick: () => tuneApplyGpuPreset(primary, p),
      }, active ? 'Réappliquer' : 'Appliquer')));
  }
  body.append(h('div', { class: 'tune-section' },
    h('div', { class: 'row' },
      h('strong', {}, 'Choisir un réglage'),
      h('label', { class: 'tune-check small' }, persistCb, h('span', {}, 'Garder au démarrage (après un test réussi)'))),
    cards));

  renderBenchPanel(body, 'gpu');
  updateTuneLive();
}

function metricTile(label, val) {
  return h('div', { class: 'tune-metric' }, h('span', { class: 'muted small' }, label), h('strong', {}, val));
}

function renderBenchPanel(body, kind) {
  const b = tuneUi.bench || {};
  const running = !!b.running;

  const actions = kind === 'gpu'
    ? [
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('gpu-compute', 30, 'baseline') }, '1. Mesurer d’usine (30 s)'),
        h('button', { disabled: running, onclick: () => tuneStartBench('gpu-compute', 30, 'tuned') }, '2. Mesurer ce réglage (30 s)'),
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('gpu-full', 90, 'standalone') }, 'Test complet (90 s)'),
      ]
    : [
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('cpu-all-core', 60, 'standalone') }, 'Tester tout le processeur (60 s)'),
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('cpu-per-core', 60, 'standalone') }, 'Tester cœur par cœur (60 s)'),
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('ram', 60, 'standalone') }, 'Tester la mémoire (60 s)'),
      ];

  const card = h('div', { class: 'card tune-bench' },
    h('div', { class: 'row' },
      h('div', {},
        h('strong', {}, kind === 'gpu' ? 'Tester et comparer' : 'Tester la stabilité'),
        h('div', { class: 'muted small' },
          kind === 'gpu'
            ? 'La carte graphique travaille à fond et chaque calcul est vérifié. Le PC peut ralentir pendant le test.'
            : 'Le PC travaille à fond et chaque calcul est vérifié. Il peut ralentir pendant le test.')),
      running ? h('button', { class: 'tune-danger-btn', onclick: () => tuneStopBench() }, 'Arrêter') : null),
    h('div', { class: 'row-inline', style: 'margin-top:10px' }, ...actions),
    h('div', { id: 'tuneBenchLive', class: 'tune-progress-wrap' }));

  if (kind === 'gpu' && b.comparison) {
    const cmp = b.comparison;
    const fmtDelta = (v, unit) => v == null ? '—' : `${v > 0 ? '+' : ''}${Math.round(v * 10) / 10} ${unit}`;
    card.append(h('div', { class: 'tune-cmp' },
      h('strong', {}, 'Avant et après, en pleine charge'),
      cmp.comparability_warning
        ? h('div', { class: 'tune-note warn small' }, `Comparaison à prendre avec prudence : ${cmp.comparability_warning}`)
        : null,
      h('table', { class: 'tune-table small' },
        h('thead', {}, h('tr', {}, h('th', {}, 'Mesure'), h('th', {}, 'D’usine'), h('th', {}, 'Avec le réglage'), h('th', {}, 'Écart'))),
        h('tbody', {},
          cmpRow('Puissance moyenne', tuneFormatOpt(cmp.baseline.power_avg_w, 'W'), tuneFormatOpt(cmp.tuned.power_avg_w, 'W'), fmtDelta(cmp.delta_power_w, 'W')),
          cmpRow('Point le plus chaud', tuneFormatOpt(cmp.baseline.hotspot_max_c, '°C'), tuneFormatOpt(cmp.tuned.hotspot_max_c, '°C'), fmtDelta(cmp.delta_hotspot_max_c, '°C')),
          cmpRow('Écart de température', tuneFormatOpt(cmp.baseline.delta_max_c, '°C'), tuneFormatOpt(cmp.tuned.delta_max_c, '°C'), fmtDelta(cmp.delta_edge_hotspot_c, '°C')),
          cmpRow('Mémoire graphique', tuneFormatOpt(cmp.baseline.vram_max_c, '°C'), tuneFormatOpt(cmp.tuned.vram_max_c, '°C'), '—'),
          cmpRow('Fréquence moyenne', tuneFormatOpt(cmp.baseline.clock_avg_mhz, 'MHz'), tuneFormatOpt(cmp.tuned.clock_avg_mhz, 'MHz'), fmtDelta(cmp.delta_clock_mhz, 'MHz')),
          cmpRow('Ventilateur max', tuneFormatOpt(cmp.baseline.fan_max_rpm, 'tr/min'), tuneFormatOpt(cmp.tuned.fan_max_rpm, 'tr/min'), fmtDelta(cmp.delta_fan_rpm, 'tr/min')),
          cmpRow('Vitesse de calcul', tuneFormatOpt(cmp.baseline.compute_batches_per_s, 'lots/s'), tuneFormatOpt(cmp.tuned.compute_batches_per_s, 'lots/s'), fmtDelta(cmp.delta_throughput_pct, '%')))),
      h('div', { class: 'muted small', style: 'margin-top:6px' }, cmp.honesty_note)));
  }

  body.append(card);
}

function cmpRow(k, a, b, d) {
  return h('tr', {}, h('td', {}, k), h('td', {}, a), h('td', {}, b), h('td', {}, h('strong', {}, d)));
}

// ---------- Palier 3 : Mode Expert (CPU & RAM) ----------

function renderTier3(body, accepted) {
  if (!accepted) {
    renderDisclaimerGate(body, tuneUi.info.notices.tier3, 3);
    return;
  }

  const cpu = tuneUi.diag.cpu || {};
  const persistCpuCb = h('input', { type: 'checkbox', checked: tuneUi.persistCpu });
  persistCpuCb.onchange = () => { tuneUi.persistCpu = persistCpuCb.checked; };

  const cpuCard = h('div', { class: 'card' },
    h('div', { class: 'row' },
      h('div', {},
        h('div', { class: 'row-inline' },
          h('strong', {}, cpu.name || 'Processeur'),
          h('span', { class: 'tune-tag' }, `${cpu.physical_cores || '?'} cœurs`),
          cpu.hardware_beta_required ? h('span', { class: 'tune-tag warn' }, 'Lecture seule') : null),
        h('div', { class: 'muted small' }, cpu.status_note || '')),
      h('label', { class: 'tune-check small' }, persistCpuCb, h('span', {}, 'Garder au démarrage'))));

  if (cpu.vendor === 'amd') {
    const curOffsets = cpu.amd_co_offsets || [];
    const slider = h('input', {
      type: 'range',
      min: -50,
      max: 0,
      step: 1,
      value: tuneUi.amdCoAll,
      disabled: !cpu.tuning_supported,
    });
    const valLbl = h('strong', {}, `CO ${tuneUi.amdCoAll} (tous cœurs)`);
    slider.oninput = () => {
      tuneUi.amdCoAll = tuneClampAmdCo(slider.value);
      valLbl.textContent = `CO ${tuneUi.amdCoAll} (tous cœurs)`;
    };

    cpuCard.append(
      h('div', { class: 'small muted', style: 'margin-top:8px' },
        curOffsets.length
          ? `Curve Optimizer actuel, cœur par cœur : ${curOffsets.join(', ')}`
          : 'Pour lire ce réglage, activez d’abord « Garder les réglages au démarrage ».'),
      h('div', { class: 'row-inline', style: 'margin-top:12px' },
        slider,
        valLbl,
        h('button', {
          disabled: !cpu.tuning_supported,
          onclick: () => tuneApplyAmdCo(cpu.physical_cores || curOffsets.length || 8),
        }, 'Appliquer')));
  } else if (cpu.vendor === 'intel') {
    cpuCard.append(
      h('div', { class: 'tune-note warn small', style: 'margin-top:10px' },
        'Processeur Intel : PeriphHub lit ses limites sans les changer. Pour les régler, suivez le guide ci-dessous.'));
  }
  body.append(cpuCard);

  if (tuneUi.diag.intel_guide) body.append(renderBiosGuideCard(tuneUi.diag.intel_guide));
  if (tuneUi.diag.ram_guide) body.append(renderBiosGuideCard(tuneUi.diag.ram_guide));
  renderBenchPanel(body, 'cpu_ram');
  updateTuneLive();
}

// ---------- Appels backend ----------

async function tuneInstallService(action) {
  setStatus('tuneStatus', 'Validation Windows…');
  try {
    const ok = await tuneSafeInvoke('tune_service_admin', { action });
    if (!ok) {
      setStatus('tuneStatus', 'Annulé');
      return;
    }
    if (typeof toast === 'function') toast(action === 'uninstall' ? 'Service retiré' : 'Vos réglages seront gardés au démarrage');
    await tuneLoadAll(false);
  } catch (e) {
    setStatus('tuneStatus', 'Échec service', 'err');
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

async function tuneAcceptDisclaimer(tier, adminAck) {
  try {
    await tuneSafeInvoke('tune_accept_disclaimer', { tier, adminAck });
    if (typeof toast === 'function') toast(`Palier ${tier} débloqué`);
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

async function tuneRevokeDisclaimer() {
  try {
    await tuneSafeInvoke('tune_revoke_disclaimer');
    if (typeof toast === 'function') toast('Réglages verrouillés et retirés du démarrage');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

async function tuneRunFindingAction(actionId) {
  if (actionId === 'open_tier2_gpu') {
    tuneUi.tier = 2;
    renderTune();
    return;
  }
  if (actionId === 'guide_bios_ram') {
    tuneUi.guide = !tuneUi.guide;
    renderTune();
    document.querySelector('#tuneBody details.tune-guide')?.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
    return;
  }
  if (actionId.startsWith('fix_display_hz:')) {
    const dev = actionId.slice('fix_display_hz:'.length);
    const disp = (tuneUi.diag?.input?.displays || []).find(d => d.device_name === dev);
    if (!disp) return;
    try {
      await tuneSafeInvoke('tune_fix_action', {
        action: 'fix_display_hz',
        param: dev,
        value: disp.max_hz_at_current_res,
        persist: false,
      });
      tuneStartDisplayHzConfirm(dev, disp.current_hz, disp.max_hz_at_current_res);
    } catch (e) {
      if (typeof toast === 'function') toast(tuneErr(e), 'err');
    }
    return;
  }
  if (actionId.startsWith('fix_freesync_on:')) {
    const mon = actionId.slice('fix_freesync_on:'.length);
    try {
      const r = await tuneSafeInvoke('tune_fix_action', { action: 'fix_freesync_on', param: mon });
      if (typeof toast === 'function') toast(r.message || 'FreeSync activé');
      await tuneLoadAll(false);
    } catch (e) {
      if (typeof toast === 'function') toast(tuneErr(e), 'err');
    }
    return;
  }
  try {
    const r = await tuneSafeInvoke('tune_fix_action', { action: actionId });
    if (typeof toast === 'function') toast(r.message || 'Réglage appliqué');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

function tuneStartDisplayHzConfirm(device, prevHz, newHz) {
  if (tuneUi.hzConfirm?.timer) clearInterval(tuneUi.hzConfirm.timer);
  tuneUi.hzConfirm = { device, prevHz, newHz, left: 15, timer: 0 };
  tuneUi.hzConfirm.timer = setInterval(() => {
    if (!tuneUi.hzConfirm) return;
    tuneUi.hzConfirm.left -= 1;
    if (tuneUi.hzConfirm.left <= 0) {
      tuneConfirmDisplayHz(false);
    } else {
      tuneRenderAlerts();
    }
  }, 1000);
  tuneRenderAlerts();
}

async function tuneConfirmDisplayHz(keep) {
  const c = tuneUi.hzConfirm;
  if (!c) return;
  clearInterval(c.timer);
  tuneUi.hzConfirm = null;
  try {
    await tuneSafeInvoke('tune_fix_action', {
      action: 'fix_display_hz',
      param: c.device,
      value: keep ? c.newHz : c.prevHz,
      persist: true,
    });
    if (typeof toast === 'function') toast(keep ? `Fréquence ${c.newHz} Hz enregistrée` : `Retour automatique à ${c.prevHz} Hz`);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
  await tuneLoadAll(false);
}

// Réglage en place : les valeurs relues sur la carte d'abord (un réglage perdu au redémarrage n'est plus
// annoncé actif) ; son nom enregistré départage deux réglages identiques, ou sert seul sans relecture
function tuneActivePreset(gpu, presets, name) {
  const cur = gpu.amd_current || gpu.nvidia_current, amd = !!gpu.amd_current;
  if (!cur) return presets.find(p => p.label === name) || null;
  const near = (a, b) => Math.abs((a ?? 0) - (b ?? 0)) <= 1;
  const same = presets.filter(p => amd
    ? near(cur.voltage_offset_mv, p.amd_target.voltage_offset_mv) && near(cur.power_limit_pct, p.amd_target.power_limit_pct)
    : near(cur.power_limit_pct, p.nvidia_target.power_limit_pct));
  return same.find(p => p.label === name) || same[0] || null;
}
const tuneAtFactory = gpu => gpu.amd_current ? !gpu.amd_current.voltage_offset_mv && !gpu.amd_current.power_limit_pct
  : gpu.nvidia_current ? gpu.nvidia_current.power_limit_pct === 100 : false;

async function tuneApplyGpuPreset(gpu, preset) {
  const target = gpu.vendor === 'amd'
    ? { vendor: 'amd', ...preset.amd_target }
    : { vendor: 'nvidia', ...preset.nvidia_target };
  try {
    const r = await tuneSafeInvoke('tune_apply_gpu', {
      target,
      profileName: preset.label,
      persist: tuneUi.persistGpu,
    });
    if (typeof toast === 'function') toast(r.message || `Profil ${preset.label} appliqué`);
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

async function tuneResetGpu(vendor) {
  try {
    const r = await tuneSafeInvoke('tune_reset_gpu', vendor ? { vendor } : {});
    if (typeof toast === 'function') toast(r.detail || 'GPU remis aux valeurs d’usine', r.verified ? 'ok' : 'err');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

// Correctif C2 : n'envoie JAMAIS `bios_default` depuis le client (l'origine est capturée côté service).
async function tuneApplyAmdCo(cores) {
  const v = tuneClampAmdCo(tuneUi.amdCoAll);
  const target = {
    vendor: 'amd_co',
    target: { per_core: Array(cores).fill(v) },
  };
  try {
    const r = await tuneSafeInvoke('tune_apply_cpu', { target, persist: tuneUi.persistCpu });
    if (typeof toast === 'function') toast(r.message || `Curve Optimizer ${v} appliqué`);
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

async function tuneStartBench(mode, seconds, slot) {
  try {
    await tuneSafeInvoke('tune_bench_start', { mode, seconds, iters: 4096, vramMb: 1024, ramMb: 0, slot });
    if (typeof toast === 'function') toast(`Test démarré (${seconds} s)`);
    tuneUi.bench = await tuneSafeInvoke('tune_bench_status');
    renderTune();
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

async function tuneStopBench() {
  try {
    await tuneSafeInvoke('tune_bench_stop');
    tuneUi.bench = await tuneSafeInvoke('tune_bench_status');
    renderTune();
  } catch {}
}

async function tuneRearm(target) {
  try {
    await tuneSafeInvoke('tune_rearm', { target });
    if (typeof toast === 'function') toast('Réglage réactivé');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

async function tuneRollbackAll() {
  setStatus('tuneStatus', 'Annulation…');
  try {
    const r = await tuneSafeInvoke('tune_rollback_all');
    if (typeof toast === 'function') {
      toast(r.ok ? 'Tout est revenu comme avant' : 'Une partie n’a pas pu être annulée : réessayez, ou redémarrez le PC', r.ok ? 'ok' : 'err');
    }
    await tuneLoadAll(false);
  } catch (e) {
    setStatus('tuneStatus', 'Échec', 'err');
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

function tuneNeedsQualification(diag) {
  if (!diag) return { needed: false, labels: [], hasSoftGpuTest: false, hasSoftCpuTest: false, sig: '' };
  const labels = [];
  let hasSoftGpuTest = false;
  let hasSoftCpuTest = false;
  for (const g of diag.gpus || []) {
    if (g.hardware_beta_required || !g.tuning_supported) {
      labels.push(g.name || g.vendor || 'GPU');
      if (g.vendor === 'nvidia' || g.vendor === 'amd') hasSoftGpuTest = true;
    }
  }
  const c = diag.cpu;
  const cpuNeedsBeta = c && !c.tuning_supported && c.hardware_beta_required;
  if (cpuNeedsBeta) {
    labels.push(c.name || c.vendor || 'CPU');
    if (c.vendor === 'intel' && !c.intel_pl_locked) {
      hasSoftCpuTest = true;
    } else if (c.vendor === 'amd') {
      const codename = String(c.amd_codename || '');
      if (codename.includes('Raphael') || codename.includes('Granite Ridge')) {
        hasSoftCpuTest = true;
      }
    }
  }
  const sig = labels.join('|');
  return { needed: labels.length > 0, labels, hasSoftGpuTest, hasSoftCpuTest, sig };
}

// L'identifiant Windows d'une carte finit par une partie propre à cet exemplaire : jamais envoyée
const tuneScrub = text => text.replace(/(PCI(?:\\\\|#)VEN_[^"\\#]*)(?:\\\\|#)[^"]*/gi, '$1');

async function tunePostQualifyRelay(payload, summary, auto) {
  const url = typeof DIAG_URL === 'string' ? DIAG_URL : 'https://sharkywedding.fr/periphhub/diag';
  const ver = (typeof report !== 'undefined' && report?.version) ? report.version : '?';
  const text = tuneScrub(JSON.stringify(payload, null, 2));
  const r = await fetch(url, {
    method: 'POST',
    headers: { 'Content-Type': 'text/plain' },
    body: JSON.stringify({ version: ver, text, summary: String(summary).slice(0, 110), auto: !!auto }),
  });
  if (!r.ok) {
    const j = await r.json().catch(() => ({}));
    throw new Error(j.error || `HTTP ${r.status}`);
  }
  return true;
}

async function tuneSendQualification(modeOrBool) {
  const mode = modeOrBool === true ? 'gpu' : modeOrBool === false ? 'readonly' : (modeOrBool || 'readonly');
  const qual = tuneNeedsQualification(tuneUi.diag);
  const statusLabel = mode === 'gpu'
    ? 'Essai de la carte graphique…'
    : mode === 'cpu'
      ? 'Essai du processeur…'
      : 'Relevé…';
  setStatus('tuneStatus', statusLabel);
  try {
    let softGpuTest = null;
    let softCpuTest = null;
    if (mode === 'gpu') {
      softGpuTest = await tuneSafeInvoke('tune_qualify_gpu_soft');
    } else if (mode === 'cpu') {
      softCpuTest = await tuneSafeInvoke('tune_qualify_cpu_soft');
    }
    const qualRep = await tuneSafeInvoke('tune_qualify_report');
    const kind = mode === 'gpu' ? 'tune_qualify_gpu_soft' : mode === 'cpu' ? 'tune_qualify_cpu_soft' : 'tune_qualify_readonly';
    const payload = { kind, soft_gpu_test: softGpuTest, soft_cpu_test: softCpuTest, report: qualRep };
    const softRes = softGpuTest || softCpuTest;
    const tag = mode === 'gpu' ? ' GPU' : mode === 'cpu' ? ' CPU' : '';
    const summary = `[Qualif${tag}] ${qual.labels.join(', ') || 'Matériel'}${softRes ? (softRes.ok ? ' · OK' : ' · ÉCHEC') : ''}`;
    try {
      await tunePostQualifyRelay(payload, summary, false);
      try { localStorage.setItem('tuneQualifySent', qual.sig); } catch {}
      setStatus('tuneStatus', 'Envoyé', 'ok');
      if (typeof toast === 'function') {
        toast(
          softRes
            ? (softRes.ok
                ? 'Essai réussi, valeurs d’usine remises et résultat envoyé. Merci !'
                : 'Essai terminé et résultat envoyé au développeur.')
            : 'Relevé anonyme envoyé au développeur. Merci !',
          'ok',
        );
      }
    } catch (netErr) {
      const jsonStr = tuneScrub(JSON.stringify(payload, null, 2));
      try { await navigator.clipboard.writeText(jsonStr); } catch {}
      setStatus('tuneStatus', 'Copié', 'err');
      if (typeof toast === 'function') toast(`Envoi impossible (${netErr.message}) : le résultat est copié dans le presse-papiers.`, 'err');
    }
  } catch (e) {
    setStatus('tuneStatus', 'Essai interrompu', 'err');
    if (typeof toast === 'function') toast(tuneErr(e), 'err');
  }
}

// Exports pour tests unitaires Node (`tests/tune.test.mjs`)
if (typeof globalThis !== 'undefined') {
  globalThis.__tuneTest = {
    tuneUi,
    tuneClampAmdCo,
    tuneIsTier2Accepted,
    tuneIsTier3Accepted,
    tuneLoadAll,
    tuneStartPolling,
    renderTune,
    updateTuneLive,
    tuneStartDisplayHzConfirm,
    tuneConfirmDisplayHz,
    tuneApplyGpuPreset,
    tuneActivePreset,
    tuneApplyAmdCo,
    tuneRollbackAll,
    tuneNeedsQualification,
    tuneSendQualification,
    tuneScrub,
  };
}
