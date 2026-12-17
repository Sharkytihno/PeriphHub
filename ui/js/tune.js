// PeriphHub — Page Optimisation : 3 paliers progressifs (Diagnostic gratuit, GPU intelligent, Mode Expert CPU/RAM),
// disclaimer légal versionné obligatoire, service 1 clic, Watchdog anti-boucle v2.2 et retour usine 1 clic.

const tuneUi = {
  tier: 1,
  gpuIdx: 0,
  info: null,
  diag: null,
  bench: null,
  metrics: null,
  busy: false,
  pollTimer: 0,
  hzConfirm: null, // { device, prevHz, newHz, timer, left }
  persistGpu: false, // opt-in explicite après validation de stabilité (I13)
  persistCpu: false,
  amdCoAll: -15,
};

function tuneSafeInvoke(cmd, args = {}) {
  if (typeof nativeInvoke === 'function') return nativeInvoke(cmd, args);
  return Promise.reject(new Error('Mode navigateur sans backend natif'));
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
        metricTile('Horloge', tuneFormatOpt(m.gpu_clock_mhz, 'MHz')),
        metricTile('Edge', tuneFormatOpt(m.temp_edge_c != null ? Math.round(m.temp_edge_c) : null, '°C')),
        metricTile('Hotspot', tuneFormatOpt(m.temp_hotspot_c != null ? Math.round(m.temp_hotspot_c) : null, '°C')),
        metricTile('Delta E/H', tuneFormatOpt(delta, '°C')),
        metricTile('VRAM', tuneFormatOpt(m.temp_vram_c != null ? Math.round(m.temp_vram_c) : null, '°C')),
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
          h('span', { class: b.errors > 0 ? 'err' : 'muted' }, `${Math.round(b.elapsed_s || 0)}/${Math.round(b.total_s || 0)} s · lots ${b.batches || 0} · erreurs ${b.errors || 0}`)),
        h('div', { class: 'tune-bar' }, h('div', { class: 'tune-bar-fill', style: `width:${pct}%` })),
        b.error ? h('div', { class: 'tune-note err small' }, b.error) : null,
      );
    }
  }
}

async function tuneLoadAll(forceToast = false) {
  if (tuneUi.busy) return;
  tuneUi.busy = true;
  setStatus('tuneStatus', 'Analyse matérielle…');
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
    setStatus('tuneStatus', `Score ${diag?.report?.score ?? '—'}/100`, (diag?.report?.warnings_count || 0) === 0 ? 'ok' : '');
    if (forceToast && typeof toast === 'function') toast('Audit matériel actualisé');
    tuneMaybeAutoQualify(diag);
  } catch (e) {
    setStatus('tuneStatus', 'Erreur d’analyse', 'err');
    if (typeof toast === 'function') toast(`Optimisation : ${e}`, 'err');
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
          h('div', { class: 'muted small' }, `Retour automatique à ${c.prevHz} Hz dans ${c.left} s (sécurisé côté natif).`)),
        h('div', { class: 'row-inline' },
          h('button', { onclick: () => tuneConfirmDisplayHz(true) }, 'Conserver ce mode'),
          h('button', { class: 'ghost', onclick: () => tuneConfirmDisplayHz(false) }, `Revenir à ${c.prevHz} Hz`)))));
  }

  const alert = tuneUi.info?.state?.alert_banner;
  if (alert) {
    box.append(h('div', { class: 'card tune-banner err' },
      h('div', { class: 'row' },
        h('div', {},
          h('strong', {}, `Watchdog anti-boucle activé (${alert.scope.toUpperCase()})`),
          h('div', { class: 'small' }, alert.reason),
          h('div', { class: 'muted small' }, `Horodatage : ${alert.at} — profil remis en sécurité.`)),
        h('div', { class: 'row-inline' },
          h('button', { onclick: () => tuneRearm(alert.scope === 'cpu' ? 'cpu' : alert.scope === 'gpu' ? 'gpu' : 'all') }, 'Réarmer (validation UAC)')))));
  }

  const info = tuneUi.info;
  if (info && !info.privileged_ready) {
    box.append(h('div', { class: 'card tune-banner info' },
      h('div', { class: 'row' },
        h('div', {},
          h('strong', {}, 'Service sécurisé PeriphHubTuneSvc (Watchdog au démarrage & réglages USB)'),
          h('div', { class: 'muted small' },
            'Activez le service une fois pour toutes (1 validation Windows) pour la persistance Watchdog v2.2 et les réglages USB. Les opérations sensibles (Mode Expert CPU, réarmement) restent protégées par validation Windows (UAC).')),
        h('div', { class: 'row-inline' },
          h('button', { onclick: () => tuneInstallService('install') }, 'Activer le service (1 validation Windows)')))));
  } else if (info?.stale) {
    box.append(h('div', { class: 'card tune-banner warn' },
      h('div', { class: 'row' },
        h('div', {},
          h('strong', {}, 'Mise à jour du service d’optimisation disponible'),
          h('div', { class: 'muted small' }, 'La copie installée dans Program Files date d’une version précédente.')),
        h('button', { onclick: () => tuneInstallService('install') }, 'Mettre à jour'))));
  }

  const qual = tuneNeedsQualification(tuneUi.diag);
  if (qual.needed) {
    box.append(h('div', { class: 'card tune-banner info' },
      h('div', { class: 'row' },
        h('div', {},
          h('strong', {}, `Qualification matériel : ${qual.labels.join(' · ')}`),
          h('div', { class: 'muted small' },
            'Votre matériel est détecté mais pas encore qualifié pour l’écriture. En 1 clic, PeriphHub envoie le relevé anonymisé (et peut faire un micro-test sans risque suivi d’un retour usine vérifié) pour l’activer dans la prochaine mise à jour.')),
        h('div', { class: 'row-inline' },
          qual.hasSoftGpuTest
            ? h('button', { onclick: () => tuneSendQualification('gpu') }, 'Tester GPU (-5 % → usine) & envoyer')
            : null,
          qual.hasSoftCpuTest
            ? h('button', { onclick: () => tuneSendQualification('cpu') }, 'Tester CPU (doux → usine) & envoyer')
            : null,
          h('button', { class: 'ghost', onclick: () => tuneSendQualification('readonly') }, 'Envoyer le relevé seul')))));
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

  const t2Ok = tuneIsTier2Accepted();
  const t3Ok = tuneIsTier3Accepted();

  const tabs = [
    { id: 1, label: 'Palier 1 · Diagnostic & Gains gratuits', sub: '0 risque garantie' },
    { id: 2, label: 'Palier 2 · Optimisation GPU', sub: t2Ok ? 'Débloqué' : 'Avertissement requis' },
    { id: 3, label: 'Palier 3 · Mode Expert (CPU & RAM)', sub: t3Ok ? 'Débloqué' : 'Verrouillé' },
  ];

  body.append(h('div', { class: 'tune-tabs', role: 'tablist' },
    ...tabs.map(t => h('button', {
      class: 'tune-tab' + (tuneUi.tier === t.id ? ' on' : ''),
      role: 'tab',
      'aria-selected': String(tuneUi.tier === t.id),
      onclick: () => { tuneUi.tier = t.id; renderTune(); },
    }, h('span', {}, t.label), h('small', { class: 'muted' }, t.sub)))));

  if (tuneUi.tier === 1) renderTier1(body);
  else if (tuneUi.tier === 2) renderTier2(body, t2Ok);
  else renderTier3(body, t3Ok);
}

// ---------- Palier 1 : Diagnostic & Gains gratuits ----------

function renderTier1(body) {
  const { report, input, ram_guide } = tuneUi.diag;

  body.append(h('div', { class: 'card tune-summary' },
    h('div', { class: 'row' },
      h('div', {},
        h('div', { class: 'tune-score' }, `${report.score}`, h('small', { class: 'muted' }, '/100')),
        h('strong', {}, report.summary),
        h('div', { class: 'muted small' },
          `${input.cpu_name || 'CPU'} · ${input.board_name || 'Carte mère'} (BIOS ${input.bios_version || '?'}) · HVCI ${input.hvci_enabled ? 'actif' : 'inactif'} · PawnIO ${input.pawnio_installed ? input.pawnio_version : 'absent'}`)),
      h('div', { class: 'tune-pills' },
        ...(input.anticheats_detected || []).map(a => h('span', { class: 'status ok', title: 'Jamais modifié par PeriphHub' }, `${a} intact`))))));

  const makeFinding = f => {
    const actBtn = f.action_id ? h('button', {
      class: f.severity === 'warn' || f.severity === 'critical' ? '' : 'ghost',
      onclick: () => tuneRunFindingAction(f.action_id),
    }, f.action_label || 'Appliquer') : null;

    return h('div', { class: `card tune-finding sev-${f.severity}` },
      h('div', { class: 'row' },
        h('div', { class: 'tune-fmeta' },
          h('div', { class: 'row-inline' },
            h('span', { class: `tune-dot sev-${f.severity}` }),
            h('strong', {}, f.title),
            f.warranty_safe ? h('span', { class: 'tune-tag' }, '0 risque garantie') : null),
          h('div', { class: 'muted small' }, f.detail)),
        actBtn));
  };

  const all = report.findings || [];
  const attention = all.filter(f => f.severity !== 'ok');
  const optimal = all.filter(f => f.severity === 'ok');

  if (attention.length) {
    const list = h('div', { class: 'tune-list' });
    for (const f of attention) list.append(makeFinding(f));
    body.append(list);
  }
  if (optimal.length) {
    const okList = h('div', { class: 'tune-list' });
    for (const f of optimal) okList.append(makeFinding(f));
    body.append(h('details', { class: 'compact-more tune-ok-box', open: attention.length === 0 },
      h('summary', {}, `${optimal.length} point${optimal.length > 1 ? 's' : ''} déjà optimal${optimal.length > 1 ? 'aux' : ''}`.replace('optimalaux', 'optimaux')),
      okList));
  }

  if (ram_guide) {
    body.append(renderBiosGuideCard(ram_guide));
  }
}

function renderBiosGuideCard(guide) {
  return h('details', { class: 'card tune-guide' },
    h('summary', {}, h('strong', {}, `${guide.title} (touche ${guide.bios_key})`)),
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
      h('span', {}, 'Bornes dures actives : jamais de tension positive ni de puissance > usine (aucun overclock). Révoquer désarme aussi la persistance au démarrage.'),
      h('button', { class: 'ghost small', onclick: () => tuneRevokeDisclaimer() }, 'Verrouiller / révoquer'))));

  if (!primary) {
    body.append(h('div', { class: 'card' },
      h('strong', {}, 'Aucun GPU dédié compatible détecté (ADLX AMD / NVML NVIDIA / IGCL Intel)'),
      h('p', { class: 'muted small' }, 'Vérifiez que le pilote graphique officiel AMD Adrenalin ou NVIDIA est installé.')));
    return;
  }

  const gpuSelector = gpus.length > 1
    ? h('select', {
        onchange: e => { tuneUi.gpuIdx = Number(e.target.value) || 0; renderTune(); },
      }, ...gpus.map((g, idx) => h('option', { value: idx, selected: idx === tuneUi.gpuIdx }, `${g.name} (${g.vendor.toUpperCase()})`)))
    : null;

  const liveGrid = h('div', { id: 'tuneLiveMetrics', class: 'tune-metrics-grid' });

  body.append(h('div', { class: 'card' },
    h('div', { class: 'row' },
      h('div', {},
        h('div', { class: 'row-inline' },
          h('strong', {}, primary.name),
          h('span', { class: 'tune-tag' }, primary.vendor.toUpperCase()),
          primary.hardware_beta_required
            ? h('span', { class: 'tune-tag warn' }, 'Bêta matérielle requise') : null,
          gpuSelector),
        h('div', { class: 'muted small' },
          `Pilote ${primary.driver_version || '?'} · VRAM ${primary.total_vram_mb ? Math.round(primary.total_vram_mb / 1024) + ' Go' : '?'} · État actuel : `
          + (primary.amd_current
            ? `${primary.amd_current.voltage_offset_mv} mV / puissance ${primary.amd_current.power_limit_pct} %`
            : primary.nvidia_current
              ? `puissance ${primary.nvidia_current.power_limit_pct} %`
              : 'lecture seule'))),
      h('button', { class: 'ghost', onclick: () => tuneResetGpu(primary.vendor) }, 'Remettre GPU d’usine')),
    primary.beta_note ? h('div', { class: 'tune-note warn small' }, primary.beta_note) : null,
    liveGrid));

  const persistCb = h('input', { type: 'checkbox', checked: tuneUi.persistGpu });
  persistCb.onchange = () => { tuneUi.persistGpu = persistCb.checked; };

  const cards = h('div', { class: 'tune-presets' });
  for (const p of presets) {
    const spec = primary.vendor === 'amd'
      ? `${p.amd_target.voltage_offset_mv} mV · Puissance ${p.amd_target.power_limit_pct} % · VRAM stock`
      : `Puissance ${p.nvidia_target.power_limit_pct} % (sans overclock)`;
    const active = tuneUi.info.state?.gpu_profile_name === p.label;
    cards.append(h('div', { class: 'card tune-preset' + (active ? ' active' : '') },
      h('div', { class: 'row-inline' },
        h('strong', {}, p.label),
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
      h('strong', {}, 'Préréglages GPU fixes (sous-voltage & limite de puissance uniquement)'),
      h('label', { class: 'tune-check small' }, persistCb, h('span', {}, 'Persister au démarrage après validation (Watchdog v2.2)'))),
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
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('gpu-compute', 30, 'baseline') }, '1. Mesurer Usine (30 s)'),
        h('button', { disabled: running, onclick: () => tuneStartBench('gpu-compute', 30, 'tuned') }, '2. Mesurer Profil actif (30 s)'),
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('gpu-full', 90, 'standalone') }, 'Validation complète (90 s : soutenue + transitoires + VRAM 100 %)'),
      ]
    : [
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('cpu-all-core', 60, 'standalone') }, 'Stress CPU All-Core (60 s)'),
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('cpu-per-core', 60, 'standalone') }, 'Stress CPU Cœur par cœur (60 s)'),
        h('button', { class: 'ghost', disabled: running, onclick: () => tuneStartBench('ram', 60, 'standalone') }, 'Test RAM ≤ 65 % libre (60 s)'),
      ];

  const card = h('div', { class: 'card tune-bench' },
    h('div', { class: 'row' },
      h('div', {},
        h('strong', {}, kind === 'gpu' ? 'Stabilité & comparaison en pleine charge (paramètres fixes)' : 'Validation stabilité CPU & RAM'),
        h('div', { class: 'muted small' },
          kind === 'gpu'
            ? 'Charge DX12 asynchrone triple-buffer, 100 % des dispatches et de la VRAM vérifiés + contrôle croisé CPU, sondes relevées uniquement pendant la charge soutenue.'
            : 'Vérification mathématique déterministe sur tous les cœurs logiques + test RAM plafonné sous la mémoire physique libre.')),
      running ? h('button', { class: 'tune-danger-btn', onclick: () => tuneStopBench() }, 'Arrêter') : null),
    h('div', { class: 'row-inline', style: 'margin-top:10px' }, ...actions),
    h('div', { id: 'tuneBenchLive', class: 'tune-progress-wrap' }));

  if (kind === 'gpu' && b.comparison) {
    const cmp = b.comparison;
    const fmtDelta = (v, unit) => v == null ? '—' : `${v > 0 ? '+' : ''}${Math.round(v * 10) / 10} ${unit}`;
    card.append(h('div', { class: 'tune-cmp' },
      h('strong', {}, 'Comparatif Avant / Après (débit normalisé en lots/s, pleine charge)'),
      cmp.comparability_warning
        ? h('div', { class: 'tune-note warn small' }, `Attention comparabilité : ${cmp.comparability_warning}`)
        : null,
      h('table', { class: 'tune-table small' },
        h('thead', {}, h('tr', {}, h('th', {}, 'Indicateur'), h('th', {}, 'Référence'), h('th', {}, 'Profil'), h('th', {}, 'Écart'))),
        h('tbody', {},
          cmpRow('Puissance moyenne', tuneFormatOpt(cmp.baseline.power_avg_w, 'W'), tuneFormatOpt(cmp.tuned.power_avg_w, 'W'), fmtDelta(cmp.delta_power_w, 'W')),
          cmpRow('Hotspot max', tuneFormatOpt(cmp.baseline.hotspot_max_c, '°C'), tuneFormatOpt(cmp.tuned.hotspot_max_c, '°C'), fmtDelta(cmp.delta_hotspot_max_c, '°C')),
          cmpRow('Delta Edge/Hotspot max', tuneFormatOpt(cmp.baseline.delta_max_c, '°C'), tuneFormatOpt(cmp.tuned.delta_max_c, '°C'), fmtDelta(cmp.delta_edge_hotspot_c, '°C')),
          cmpRow('VRAM max', tuneFormatOpt(cmp.baseline.vram_max_c, '°C'), tuneFormatOpt(cmp.tuned.vram_max_c, '°C'), '—'),
          cmpRow('Horloge moyenne', tuneFormatOpt(cmp.baseline.clock_avg_mhz, 'MHz'), tuneFormatOpt(cmp.tuned.clock_avg_mhz, 'MHz'), fmtDelta(cmp.delta_clock_mhz, 'MHz')),
          cmpRow('Ventilateur max', tuneFormatOpt(cmp.baseline.fan_max_rpm, 'tr/min'), tuneFormatOpt(cmp.tuned.fan_max_rpm, 'tr/min'), fmtDelta(cmp.delta_fan_rpm, 'tr/min')),
          cmpRow('Débit compute (lots/s)', tuneFormatOpt(cmp.baseline.compute_batches_per_s, 'lots/s'), tuneFormatOpt(cmp.tuned.compute_batches_per_s, 'lots/s'), fmtDelta(cmp.delta_throughput_pct, '%')))),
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
          cpu.hardware_beta_required ? h('span', { class: 'tune-tag warn' }, 'Bêta matérielle / lecture seule') : null),
        h('div', { class: 'muted small' }, cpu.status_note || '')),
      h('label', { class: 'tune-check small' }, persistCpuCb, h('span', {}, 'Persister au démarrage (Watchdog 10 min + WHEA)'))));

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
          ? `Curve Optimizer lu via PawnIO : [${curOffsets.join(', ')}] (origine capturée côté service avant toute écriture).`
          : 'Activez le service PeriphHubTuneSvc (ou lancez en administrateur) pour lire le Curve Optimizer via PawnIO.'),
      h('div', { class: 'row-inline', style: 'margin-top:12px' },
        slider,
        valLbl,
        h('button', {
          disabled: !cpu.tuning_supported,
          onclick: () => tuneApplyAmdCo(cpu.physical_cores || curOffsets.length || 8),
        }, 'Appliquer CO (validation UAC + rollback atomique)')));
  } else if (cpu.vendor === 'intel') {
    cpuCard.append(
      h('div', { class: 'tune-note warn small', style: 'margin-top:10px' },
        'CPU Intel : lecture diagnostique PL1/PL2 et état UVP uniquement. L’écriture MSR reste désactivée tant que la qualification MCHBAR n’est pas validée — utilisez le guide BIOS ci-dessous.'));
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
    if (typeof toast === 'function') toast('Service d’optimisation PeriphHubTuneSvc activé');
    await tuneLoadAll(false);
  } catch (e) {
    setStatus('tuneStatus', 'Échec service', 'err');
    if (typeof toast === 'function') toast(String(e), 'err');
  }
}

async function tuneAcceptDisclaimer(tier, adminAck) {
  try {
    await tuneSafeInvoke('tune_accept_disclaimer', { tier, adminAck });
    if (typeof toast === 'function') toast(`Palier ${tier} débloqué`);
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(String(e), 'err');
  }
}

async function tuneRevokeDisclaimer() {
  try {
    await tuneSafeInvoke('tune_revoke_disclaimer');
    if (typeof toast === 'function') toast('Tuning verrouillé et persistance désarmée');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(String(e), 'err');
  }
}

async function tuneRunFindingAction(actionId) {
  if (actionId === 'open_tier2_gpu') {
    tuneUi.tier = 2;
    renderTune();
    return;
  }
  if (actionId === 'guide_bios_ram') {
    const det = document.querySelector('#tuneBody details.tune-guide');
    if (det) { det.open = true; det.scrollIntoView({ behavior: 'smooth' }); }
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
      if (typeof toast === 'function') toast(String(e), 'err');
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
      if (typeof toast === 'function') toast(String(e), 'err');
    }
    return;
  }
  try {
    const r = await tuneSafeInvoke('tune_fix_action', { action: actionId });
    if (typeof toast === 'function') toast(r.message || 'Réglage appliqué');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(String(e), 'err');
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
    if (typeof toast === 'function') toast(String(e), 'err');
  }
  await tuneLoadAll(false);
}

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
    if (typeof toast === 'function') toast(String(e), 'err');
  }
}

async function tuneResetGpu(vendor) {
  try {
    const r = await tuneSafeInvoke('tune_reset_gpu', vendor ? { vendor } : {});
    if (typeof toast === 'function') toast(r.detail || 'GPU remis aux valeurs d’usine', r.verified ? 'ok' : 'err');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(String(e), 'err');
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
    if (typeof toast === 'function') toast(String(e), 'err');
  }
}

async function tuneStartBench(mode, seconds, slot) {
  try {
    await tuneSafeInvoke('tune_bench_start', { mode, seconds, iters: 4096, vramMb: 1024, ramMb: 0, slot });
    if (typeof toast === 'function') toast(`Test ${mode} démarré (${seconds} s)`);
    tuneUi.bench = await tuneSafeInvoke('tune_bench_status');
    renderTune();
  } catch (e) {
    if (typeof toast === 'function') toast(String(e), 'err');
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
    if (typeof toast === 'function') toast('Watchdog réarmé avec les versions et journaux actuels');
    await tuneLoadAll(false);
  } catch (e) {
    if (typeof toast === 'function') toast(String(e), 'err');
  }
}

async function tuneRollbackAll() {
  setStatus('tuneStatus', 'Retour usine…');
  try {
    const r = await tuneSafeInvoke('tune_rollback_all');
    if (typeof toast === 'function') {
      toast(r.ok ? 'Retour usine 1 clic terminé et vérifié' : 'Retour usine partiel — vérifiez le détail', r.ok ? 'ok' : 'err');
    }
    await tuneLoadAll(false);
  } catch (e) {
    setStatus('tuneStatus', 'Erreur rollback', 'err');
    if (typeof toast === 'function') toast(String(e), 'err');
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

async function tunePostQualifyRelay(payload, summary, auto) {
  const url = typeof DIAG_URL === 'string' ? DIAG_URL : 'https://sharkywedding.fr/periphhub/diag';
  const ver = (typeof report !== 'undefined' && report?.version) ? report.version : '2.3.1';
  const text = JSON.stringify(payload, null, 2);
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

function tuneMaybeAutoQualify(diag) {
  if (typeof diagAuto !== 'function' || diagAuto() !== '1') return;
  const qual = tuneNeedsQualification(diag);
  if (!qual.needed) return;
  try {
    if (localStorage.getItem('tuneQualifySent') === qual.sig) return;
  } catch {}
  (async () => {
    try {
      const qualRep = await tuneSafeInvoke('tune_qualify_report');
      await tunePostQualifyRelay({ kind: 'tune_qualify_auto', report: qualRep }, `[Qualif Auto] ${qual.labels.join(', ')}`, true);
      try { localStorage.setItem('tuneQualifySent', qual.sig); } catch {}
    } catch {}
  })();
}

async function tuneSendQualification(modeOrBool) {
  const mode = modeOrBool === true ? 'gpu' : modeOrBool === false ? 'readonly' : (modeOrBool || 'readonly');
  const qual = tuneNeedsQualification(tuneUi.diag);
  const statusLabel = mode === 'gpu'
    ? 'Test doux GPU (-5 % → usine)…'
    : mode === 'cpu'
      ? 'Test doux CPU (micro-pas → usine)…'
      : 'Relevé matériel…';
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
      setStatus('tuneStatus', 'Qualification envoyée', 'ok');
      if (typeof toast === 'function') {
        toast(
          softRes
            ? (softRes.ok
                ? `Test doux ${mode.toUpperCase()} réussi (retour usine vérifié) et rapport envoyé !`
                : `Test ${mode.toUpperCase()} terminé et rapport envoyé au développeur.`)
            : 'Relevé matériel anonymisé envoyé au développeur, merci !',
          'ok',
        );
      }
    } catch (netErr) {
      const jsonStr = JSON.stringify(payload, null, 2);
      try { await navigator.clipboard.writeText(jsonStr); } catch {}
      setStatus('tuneStatus', 'Copié (hors ligne)', 'err');
      if (typeof toast === 'function') toast(`Relais indisponible (${netErr.message}) — rapport copié dans le presse-papiers.`, 'err');
    }
  } catch (e) {
    setStatus('tuneStatus', 'Qualification interrompue', 'err');
    if (typeof toast === 'function') toast(String(e), 'err');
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
    renderTune,
    updateTuneLive,
    tuneStartDisplayHzConfirm,
    tuneConfirmDisplayHz,
    tuneApplyGpuPreset,
    tuneApplyAmdCo,
    tuneRollbackAll,
    tuneNeedsQualification,
    tuneSendQualification,
  };
}
