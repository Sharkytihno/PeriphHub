// PeriphHub — page Programmes : désinstallation complète (désinstalleur officiel, puis recherche et suppression
// de ce qui reste), à l'unité ou par lot, restes de programmes déjà partis, historique avec « Annuler ».
// Côté Rust : src-tauri/src/uninstall.rs. L'interface n'envoie que des identifiants.

const progs = { list: null, full: false, loading: false, filter: 'all', sort: 'name', q: '', sel: new Set(), icons: new Map() };
// Assistant : { list, orphans, step, mode, silent, recycle, queue, scan, sel, result, error }
let wiz = null;
// Historique ouvert : { entries, confirm, busy }
let hist = null;

const KIND_LABEL = {
  folder: 'Dossiers', file: 'Fichiers', shortcut: 'Raccourcis', setup: 'Installeurs téléchargés',
  regkey: 'Réglages (registre)', regvalue: 'Démarrage automatique', service: 'Services Windows', task: 'Tâches planifiées', firewall: 'Pare-feu',
};
const CONF = { 3: ['Sûr', 'ok'], 2: ['Probable', 'new'], 1: ['À vérifier', 'unk'] };

const fmtSize = b => !b ? '—' : b < 2 ** 20 ? (LANG === 'en' ? '< 1 MB' : '< 1 Mo') : mo(b);
const progDate = d => /^\d{8}$/.test(d || '') ? new Date(+d.slice(0, 4), d.slice(4, 6) - 1, +d.slice(6)).toLocaleDateString(LOCALE) : '';

// Vignette : l'icône du programme, sinon sa première lettre sur une couleur qui lui est propre
function avatar(name, mark, id) {
  const icon = id && progs.icons.get(id);
  if (icon) {
    const c = h('canvas', { class: 'pav pic', width: icon.width, height: icon.height, 'aria-hidden': 'true' });
    c.getContext('2d').drawImage(icon, 0, 0);
    return c;
  }
  let n = 0;
  for (const c of name) n = (n * 31 + c.charCodeAt(0)) >>> 0;
  return h('div', { class: 'pav' + (mark && !/\w/.test(mark) ? ' sym' : ''), style: `--h:${n % 360}`, 'data-pid': id || null, 'aria-hidden': 'true' },
    mark ?? (name.match(/[\p{L}\p{N}]/u)?.[0] || '?').toUpperCase());
}

// Icônes lues par petits paquets, une fois la liste affichée
async function loadProgIcons() {
  const todo = progs.list.filter(p => !progs.icons.has(p.id)).map(p => p.id);
  for (let i = 0; i < todo.length; i += 16) {
    const ids = todo.slice(i, i + 16);
    const got = await nativeInvoke('prog_icons', { ids }).catch(() => []);
    for (const id of ids) progs.icons.set(id, null);
    for (const x of got) {
      try {
        const bytes = Uint8ClampedArray.from(atob(x.rgba || x.png), c => c.charCodeAt(0));
        progs.icons.set(x.id, await createImageBitmap(x.png ? new Blob([bytes], { type: 'image/png' }) : new ImageData(bytes, x.size)));
      } catch {}
    }
    for (const el of document.querySelectorAll('.pav[data-pid]')) if (progs.icons.get(el.dataset.pid)) el.replaceWith(avatar('', null, el.dataset.pid));
  }
}

async function loadPrograms() {
  if (!NATIVE || progs.loading) return;
  progs.loading = true;
  setStatus('progStatus', '');
  renderPrograms();
  try {
    const r = await nativeInvoke('prog_list');
    progs.list = r.programs;
    progs.full = r.full;
    const ids = new Set(r.programs.map(p => p.id));
    progs.sel = new Set([...progs.sel].filter(id => ids.has(id)));
  } catch (e) {
    console.error('[PeriphHub]', e);
    setStatus('progStatus', 'Erreur : ' + e, 'err');
  }
  progs.loading = false;
  renderPrograms();
  if (progs.list) loadProgIcons();
  if (typeof renderSys === 'function') renderSys(); // édition perso : boutons « Désinstaller » du moniteur de mémoire
}

// Programme dont le dossier contient cet exe
function progFor(exePath) {
  const p = (exePath || '').toLowerCase();
  return progs.list?.find(x => x.location && !x.locked && p.startsWith(x.location.toLowerCase() + '\\'));
}

function visiblePrograms() {
  const q = progs.q.trim().toLowerCase();
  const l = (progs.list || []).filter(p =>
    (progs.filter === 'all' || progs.filter === 'store' && p.store || progs.filter === 'apps' && !p.store || progs.filter === 'orphan' && p.orphan) &&
    (!q || (p.name + ' ' + p.publisher).toLowerCase().includes(q)));
  const by = { name: (a, b) => a.name.localeCompare(b.name, LOCALE), size: (a, b) => b.size - a.size, date: (a, b) => (b.date || '').localeCompare(a.date || '') };
  return l.sort(by[progs.sort]);
}

// Grande tuile cliquable du haut de la page
function progTile(mark, title, text, onclick) {
  return h('button', { class: 'ptile', onclick }, avatar(title, mark), h('span', { class: 'ptxt' }, h('strong', {}, title), h('span', { class: 'mdesc' }, text)));
}

function renderPrograms() {
  if (!$('programs') || $('programs').hidden) return;
  const box = $('progBody');
  if (!NATIVE) return box.replaceChildren(h('p', { class: 'muted' }, 'Cette page n’est disponible que dans l’appli PeriphHub.'));
  $('progReload').disabled = progs.loading;
  if (!progs.list) {
    return box.replaceChildren(progs.loading ? h('div', { class: 'mwait' }, h('div', { class: 'spin' }), h('strong', {}, 'Lecture des programmes installés…')) : '');
  }
  const orphans = progs.list.filter(p => p.orphan).length;
  if (progs.filter === 'orphan' && !orphans) progs.filter = 'all';
  if (!box.querySelector('.ptools')) {
    box.replaceChildren(
      h('div', { class: 'ptiles' },
        h('div', { class: 'ptile pcount' }, h('b', { id: 'progCount' }), h('span', { class: 'ptxt' }, h('strong', {}, 'programmes'), h('span', { class: 'mdesc', id: 'progTotal' }))),
        progTile('⌕', 'Restes oubliés', 'Ce que d’anciens programmes ont laissé sur le PC.', openOrphans),
        progTile('↺', 'Historique', 'Revoir et annuler un nettoyage.', openHistory)),
      h('div', { class: 'ptools' },
        h('input', { type: 'search', id: 'progSearch', placeholder: 'Rechercher un programme…', 'aria-label': 'Rechercher un programme…', value: progs.q,
          oninput: e => { progs.q = e.target.value; renderProgList(); } }),
        h('div', { id: 'progFilters' }),
        h('select', { 'aria-label': 'Trier', onchange: e => { progs.sort = e.target.value; renderProgList(); } },
          h('option', { value: 'name', selected: progs.sort === 'name' }, 'Par nom'), h('option', { value: 'size', selected: progs.sort === 'size' }, 'Par taille'),
          h('option', { value: 'date', selected: progs.sort === 'date' }, 'Par date'))),
      h('div', { id: 'progList', class: 'plist' }),
      h('div', { id: 'progBar' }));
  }
  $('progCount').textContent = progs.list.length;
  $('progTotal').textContent = `Environ ${fmtSize(progs.list.reduce((s, p) => s + p.size, 0))}`;
  $('progFilters').replaceChildren(segmented([
    { v: 'all', label: 'Tous' }, { v: 'apps', label: 'Programmes' }, { v: 'store', label: 'Microsoft Store' },
    ...(orphans ? [{ v: 'orphan', label: `Incomplets (${orphans})` }] : [])],
  progs.filter, v => { progs.filter = v; renderPrograms(); }));
  renderProgList();
}

function toggleSel(p) {
  if (p.locked) return;
  progs.sel.has(p.id) ? progs.sel.delete(p.id) : progs.sel.add(p.id);
  renderProgList();
}

const LOCKED_TEXT = 'Protégé : à désinstaller depuis les Paramètres de Windows';
function progRow(p) {
  const on = progs.sel.has(p.id);
  // Deux boutons côte à côte, pour que la case reste utilisable au clavier
  return h('div', { class: 'prow' + (on ? ' sel' : '') + (p.locked ? ' locked' : ''), title: p.locked ? LOCKED_TEXT : null },
    h('button', { class: 'popen', disabled: p.locked, onclick: () => progs.sel.size ? toggleSel(p) : openWizard(p) },
      avatar(p.name, null, p.id),
      h('span', { class: 'pinfo' }, h('strong', { translate: 'no' }, p.name), h('span', { class: 'muted small' }, p.locked ? LOCKED_TEXT : [p.publisher, p.version].filter(Boolean).join(' · ') || '—')),
      h('span', { class: 'pchips' },
        p.store ? h('span', { class: 'chip unk' }, 'Store') : null,
        p.orphan ? h('span', { class: 'chip new', title: 'Son désinstalleur a disparu : PeriphHub peut encore nettoyer ses restes' }, 'Incomplet') : null),
      h('span', { class: 'pdate muted small' }, progDate(p.date)),
      h('span', { class: 'psize' }, fmtSize(p.size))),
    h('button', { class: 'pcheck', role: 'checkbox', 'aria-checked': String(on), disabled: p.locked, 'aria-label': `Sélectionner ${p.name}`, title: 'Sélectionner', onclick: () => toggleSel(p) }, on ? '✓' : ''));
}

function renderProgList() {
  const list = visiblePrograms();
  // La liste est reconstruite : le clavier reste sur la même case
  const at = [...$('progList').querySelectorAll('.pcheck')].indexOf(document.activeElement);
  $('progList').replaceChildren(...(list.length ? list.map(progRow) : [h('p', { class: 'muted', style: 'padding: 8px 12px' }, 'Aucun programme ne correspond.')]));
  if (at >= 0) $('progList').querySelectorAll('.pcheck')[at]?.focus();
  const sel = progs.list.filter(p => progs.sel.has(p.id));
  const size = sel.reduce((s, p) => s + p.size, 0);
  $('progBar').className = sel.length ? 'savebar' : '';
  $('progBar').replaceChildren(...(sel.length ? [
    h('div', {}, h('strong', {}, plural(sel.length, 'programme sélectionné', 'programmes sélectionnés')), h('span', { class: 'muted small' }, fmtSize(size))),
    h('div', { class: 'row-inline' },
      h('button', { class: 'ghost', onclick: () => { progs.sel.clear(); renderProgList(); } }, 'Tout désélectionner'),
      h('button', { class: 'danger', onclick: () => openWizard(...sel) }, 'Désinstaller'))] : []));
}

// ---------- Assistant ----------

function openWizard(...list) {
  const allOrphan = list.every(p => p.orphan);
  wiz = { list, step: 'info', mode: allOrphan ? 'clean' : 'full', silent: false, recycle: true };
  renderWizard();
}

// Restes de programmes déjà désinstallés : directement la recherche
function openOrphans() {
  wiz = { list: [], orphans: true, mode: 'clean', recycle: true };
  scanLeftovers();
}

function closeWizard(reload) {
  wiz = null;
  hist = null;
  $('progModal')?.remove();
  if (reload) { progs.sel.clear(); loadPrograms(); }
  progReturn?.isConnected && progReturn.focus();
  progReturn = null;
}

const BUSY = ['running', 'scanning', 'cleaning'];
let progReturn = null; // élément à retrouver au clavier après la fermeture
const progCanClose = () => !BUSY.includes(wiz?.step) && !hist?.busy;
document.addEventListener('keydown', e => { if (e.key === 'Escape' && $('progModal') && progCanClose()) closeWizard(wiz?.step === 'done' || !!hist?.changed); });
function progModal(...kids) {
  let m = $('progModal');
  if (!m) {
    progReturn = document.activeElement;
    m = h('div', { id: 'progModal', class: 'modal', role: 'dialog', 'aria-modal': 'true', onclick: e => {
      if (e.target === m && progCanClose()) closeWizard(wiz?.step === 'done' || !!hist?.changed);
    } });
    document.body.append(m);
  }
  // Cocher une case reconstruit la fenêtre : on garde la position dans la liste
  const top = m.querySelector('.mscroll')?.scrollTop || 0;
  m.replaceChildren(h('div', { class: 'mbox' }, ...kids.filter(k => k != null)));
  const sc = m.querySelector('.mscroll');
  if (sc) sc.scrollTop = top;
}

function wizHead() {
  if (wiz.orphans) {
    return h('div', { class: 'mhead' }, avatar('restes', '⌕'),
      h('div', {}, h('h3', {}, 'Restes de programmes déjà désinstallés'),
        h('div', { class: 'muted small' }, 'Raccourcis cassés, dossiers et réglages qu’aucun programme installé n’utilise')));
  }
  if (wiz.list.length > 1) {
    return h('div', { class: 'mhead' }, avatar('lot', String(wiz.list.length)),
      h('div', {}, h('h3', {}, plural(wiz.list.length, 'programme', 'programmes')),
        h('div', { class: 'muted small' }, wiz.list.map(p => p.name).join(' · '))));
  }
  const p = wiz.list[0];
  return h('div', { class: 'mhead' }, avatar(p.name, null, p.id),
    h('div', {}, h('h3', { translate: 'no' }, p.name), h('div', { class: 'muted small' }, [p.publisher, p.version].filter(Boolean).join(' · '))));
}

// File d'attente du lot : en attente, en cours, fini, passé, échec
function queueBlock() {
  const mark = { ok: '✓', skip: '›', fail: '!' };
  return h('div', { class: 'queue mscroll' }, wiz.list.map((p, i) => {
    const st = wiz.queue?.[i] || '';
    const note = { cur: 'en cours…', ok: 'désinstallé', skip: 'passé', fail: wiz.fails?.[i] || 'échec', none: 'pas de désinstalleur : restes seulement' }[st] || fmtSize(p.size);
    return h('div', { class: 'qitem ' + st }, h('span', { class: 'qmark' }, mark[st] || ''),
      h('span', { class: 'memname', translate: 'no' }, p.name), h('span', { class: 'muted small' }, note));
  }));
}

function renderWizard() {
  if (!wiz) return;
  const s = wiz.step;
  const single = wiz.list.length === 1 ? wiz.list[0] : null;
  if (s === 'info') {
    const allOrphan = wiz.list.every(p => p.orphan), many = !single;
    const modes = [
      { v: 'full', label: 'Tout enlever' },
      { v: 'only', label: 'Désinstaller seulement' },
      { v: 'clean', label: 'Restes seulement' },
    ].filter(m => !allOrphan || m.v === 'clean');
    const explain = {
      full: many ? 'PeriphHub lance les désinstalleurs l’un après l’autre, puis cherche ce qu’ils ont laissé. Vous choisissez ensuite ce qui part.'
        : 'PeriphHub ferme le programme, lance son désinstalleur, puis cherche ce qu’il a laissé : dossiers, réglages, raccourcis. Vous choisissez ensuite ce qui part.',
      only: 'Lance le désinstalleur officiel, comme depuis les Paramètres de Windows.',
      clean: single?.orphan ? 'Le désinstalleur de ce programme n’existe plus : PeriphHub cherche directement ses restes.'
        : 'Ne lance pas de désinstalleur : cherche directement les restes. Utile si le programme est déjà parti.',
    };
    const silentOk = wiz.list.filter(p => p.silent && !p.orphan).length;
    return progModal(wizHead(),
      single ? h('div', { class: 'mgrid' },
        ...[['Installé le', progDate(single.date)], ['Taille', single.size ? fmtSize(single.size) : ''], ['Dossier', single.location]]
          .filter(([, v]) => v).map(([k, v]) => h('div', k === 'Dossier' ? { class: 'mwide' } : {}, h('span', { class: 'muted small' }, k), h('div', { class: 'mval', translate: 'no' }, v))))
        : queueBlock(),
      h('p', { class: 'mlead' }, explain[wiz.mode]),
      h('details', { class: 'mopts', open: !!wiz.opts, ontoggle: e => { if (wiz) wiz.opts = e.target.open; } }, h('summary', {}, 'Options'),
        modes.length > 1 ? segmented(modes, wiz.mode, v => { wiz.mode = v; renderWizard(); }) : null,
        wiz.mode !== 'clean' ? toggle('Sans les fenêtres du désinstalleur', wiz.silent && silentOk > 0, on => { wiz.silent = on; },
          !silentOk, many ? `Possible pour ${silentOk} sur ${wiz.list.length}` : silentOk ? '' : 'Ce désinstalleur ne le permet pas') : null,
        wiz.mode !== 'only' ? toggle('Mettre les fichiers à la corbeille', wiz.recycle, on => { wiz.recycle = on; }, false, 'Sinon ils sont supprimés définitivement') : null),
      wiz.error ? h('div', { class: 'merr' }, wiz.error) : null,
      h('div', { class: 'mact' },
        h('button', { class: 'ghost', onclick: () => closeWizard(false) }, 'Annuler'),
        h('button', { class: 'danger', onclick: startUninstall }, wiz.mode === 'clean' ? 'Chercher les restes' : 'Désinstaller')));
  }
  if (s === 'running') {
    const cur = wiz.list[wiz.cur];
    const silent = wiz.silent && cur?.silent;
    return progModal(wizHead(),
      h('div', { class: 'mwait' }, h('div', { class: 'spin' }),
        h('div', {}, h('strong', {}, single ? 'Désinstallation en cours…' : `Désinstallation ${wiz.cur + 1} sur ${wiz.list.length} : ${cur?.name}`),
          h('p', { class: 'muted small' }, silent ? 'Le désinstalleur travaille sans fenêtre.'
            : 'Suivez les étapes dans la fenêtre qui s’est ouverte (elle peut être cachée derrière PeriphHub). La suite démarre toute seule.'),
          wiz.closed?.length ? h('p', { class: 'muted small' }, `Fermé avant de commencer : ${wiz.closed.join(', ')}`) : null)),
      single ? null : queueBlock(),
      h('div', { class: 'mact' },
        h('button', { class: 'ghost', onclick: () => { wiz.stop = true; wiz.next?.(); closeWizard(true); } }, single ? 'Arrêter d’attendre' : 'Tout arrêter'),
        h('button', { onclick: () => wiz.next?.('skip') },
          'C’est fait, continuer')));
  }
  if (s === 'scanning' || s === 'cleaning') {
    return progModal(wizHead(), h('div', { class: 'mwait' }, h('div', { class: 'spin' }),
      h('div', {}, h('strong', {}, s === 'cleaning' ? 'Suppression…' : wiz.orphans ? 'Recherche des restes oubliés sur tout le PC…' : 'Recherche des restes sur tout le PC…'),
        h('p', { class: 'muted small' }, 'Ça peut prendre une minute.'))));
  }
  if (s === 'review') return renderReview();
  if (s === 'done') return renderDone();
}

const sleep = ms => new Promise(r => setTimeout(r, ms));

async function startUninstall() {
  wiz.error = null;
  if (wiz.mode === 'clean') return scanLeftovers();
  const w = wiz;
  w.queue = w.list.map(() => '');
  w.fails = {};
  w.step = 'running';
  for (let i = 0; i < w.list.length; i++) {
    if (wiz !== w || w.stop) return;
    const p = w.list[i];
    if (p.orphan) { w.queue[i] = 'none'; continue; }
    w.cur = i;
    w.queue[i] = 'cur';
    w.closed = null;
    // « C’est terminé » réveille l'attente tout de suite
    let wake;
    const woken = new Promise(r => { wake = r; });
    w.next = how => wake(how || 'stop');
    renderWizard();
    try {
      const r = await nativeInvoke('prog_uninstall', { id: p.id, silent: !!(w.silent && p.silent) });
      w.closed = r.closed;
      if (wiz === w) renderWizard();
    } catch (e) {
      if (w.list.length === 1) {
        w.step = 'info';
        w.error = `Le désinstalleur n’a pas pu être lancé : ${e}`;
        return renderWizard();
      }
      w.queue[i] = 'fail';
      w.fails[i] = 'désinstalleur introuvable';
      continue;
    }
    // Certains désinstalleurs se relancent depuis un dossier temporaire : on attend que le programme
    // disparaisse de la liste de Windows (jusqu'à 15 min ; le bouton permet de passer avant)
    let how = null;
    for (let t = 0; t < 450 && !how; t++) {
      const still = await nativeInvoke('prog_exists', { id: p.id }).catch(() => true);
      if (!still) how = 'ok';
      else how = await Promise.race([woken, sleep(2000).then(() => null)]);
    }
    if (wiz !== w || how === 'stop') return;
    w.queue[i] = how === 'ok' ? 'ok' : 'skip';
  }
  w.next = null;
  if (w.mode === 'only') { w.step = 'done'; w.result = null; return renderWizard(); }
  scanLeftovers();
}

async function scanLeftovers() {
  const w = wiz;
  if (w.mode === 'only') { w.step = 'done'; w.result = null; return renderWizard(); }
  // Après un lot : seulement les programmes réellement désinstallés (ou passés à la main)
  const ids = w.orphans ? [] : w.list.filter((p, i) => !w.queue || ['ok', 'skip', 'none'].includes(w.queue[i])).map(p => p.id);
  if (!w.orphans && !ids.length) { w.step = 'done'; w.result = null; return renderWizard(); }
  w.step = 'scanning';
  renderWizard();
  try {
    w.scan = await (w.orphans ? nativeInvoke('prog_orphans') : nativeInvoke('prog_scan', { ids }));
    w.sel = new Set(w.scan.items.filter(i => i.conf >= 2).map(i => i.id));
    w.step = 'review';
  } catch (e) {
    if (w.orphans) { closeWizard(false); return setStatus('progStatus', `Recherche impossible : ${e}`, 'err'); }
    w.step = 'info';
    w.error = `Recherche impossible : ${e}`;
  }
  if (wiz === w) renderWizard();
}

function itemRow(i) {
  return h('label', { class: 'litem' + (wiz.sel.has(i.id) ? ' on' : '') },
    h('input', { type: 'checkbox', checked: wiz.sel.has(i.id), onchange: e => { e.target.checked ? wiz.sel.add(i.id) : wiz.sel.delete(i.id); renderWizard(); } }),
    h('div', { class: 'lmain' }, h('div', { class: 'lpath', title: i.path, translate: 'no' }, i.path), h('div', { class: 'muted small' }, i.why)),
    h('span', { class: 'chip ' + CONF[i.conf][1] }, CONF[i.conf][0]),
    h('span', { class: 'lsize muted small' }, i.size ? fmtSize(i.size) : ''),
    ['folder', 'file', 'shortcut', 'setup'].includes(i.kind)
      ? h('button', { class: 'ghost mini', title: 'Ouvrir l’emplacement', 'aria-label': 'Ouvrir l’emplacement', onclick: e => { e.preventDefault(); nativeInvoke('prog_reveal', { item: i.id }).catch(() => {}); } }, 'Voir') : null);
}

function kindGroups(items) {
  return Object.keys(KIND_LABEL).map(k => [k, items.filter(i => i.kind === k)]).filter(([, l]) => l.length).map(([k, l]) => h('div', { class: 'lgroup' },
    h('div', { class: 'lghead' }, KIND_LABEL[k], h('span', { class: 'muted small' }, ' · ' + l.length)),
    l.map(itemRow)));
}

function renderReview() {
  const items = wiz.scan.items;
  const kept = wiz.scan.kept || [];
  if (!items.length) {
    return progModal(wizHead(),
      h('div', { class: 'mok' }, h('strong', {}, 'Aucun reste trouvé'),
        h('p', { class: 'muted small' }, wiz.orphans ? 'Rien d’abandonné sur ce PC.' : wiz.list.length > 1 ? 'Ces programmes n’ont rien laissé derrière eux.' : 'Le programme n’a rien laissé derrière lui.')),
      keptBlock(kept),
      h('div', { class: 'mact' }, h('button', { onclick: () => closeWizard(true) }, 'Terminer')));
  }
  const selItems = items.filter(i => wiz.sel.has(i.id));
  const selSize = selItems.reduce((s, i) => s + i.size, 0);
  const atLeast = min => new Set(items.filter(i => i.conf >= min).map(i => i.id));
  const pick = (label, min) => choice(label, sameSet(wiz.sel, atLeast(min)), () => { wiz.sel = atLeast(min); renderWizard(); }, { class: 'ghost mini' });
  // Lot : regroupé par programme, puis par type
  const progNames = [...new Set(items.map(i => i.prog || ''))];
  const body = progNames.length > 1
    ? progNames.map(n => [h('div', { class: 'lprog' }, n || 'Autres'), ...kindGroups(items.filter(i => (i.prog || '') === n))]).flat()
    : kindGroups(items);
  return progModal(wizHead(),
    h('div', { class: 'row-inline' },
      h('strong', {}, plural(items.length, 'reste trouvé', 'restes trouvés')),
      h('span', { class: 'muted small' }, `${plural(selItems.length, 'sélectionné', 'sélectionnés')} · ${fmtSize(selSize)}`)),
    h('div', { class: 'row-inline' },
      h('span', { class: 'muted small' }, 'Sélectionner :'),
      pick('Sûrs', 3), pick('Sûrs et probables', 2), pick('Tout', 1), pick('Rien', 9)),
    wiz.orphans ? h('p', { class: 'muted small' }, 'Les éléments « À vérifier » peuvent appartenir à un jeu ou à un logiciel sans installation : regardez-les avec « Voir » avant de les cocher.') : null,
    h('div', { class: 'mscroll' }, body),
    keptBlock(kept),
    h('p', { class: 'muted small' }, wiz.recycle ? 'Les fichiers vont à la corbeille et les réglages sont sauvegardés : tout s’annule depuis l’historique.'
      : 'Les fichiers seront supprimés définitivement. Les réglages sont sauvegardés et s’annulent depuis l’historique.'),
    h('div', { class: 'mact' },
      h('button', { class: 'ghost', onclick: () => closeWizard(true) }, 'Ne rien supprimer'),
      h('button', { class: 'danger', disabled: !selItems.length, onclick: cleanSelected }, `Supprimer (${selItems.length})`)));
}

function keptBlock(kept) {
  if (!kept.length) return null;
  return h('details', { class: 'kept' },
    h('summary', {}, plural(kept.length, 'élément laissé en place', 'éléments laissés en place')),
    progs.full ? null : h('p', { class: 'muted small' }, 'Ce qui est commun à tout le PC demande des droits administrateur. Ces restes ne gênent pas.'),
    kept.map(k => h('div', { class: 'small' }, h('span', { class: 'lpath' }, k.path), h('span', { class: 'muted' }, ' — ' + k.why))));
}

async function cleanSelected() {
  const ids = [...wiz.sel];
  wiz.step = 'cleaning';
  renderWizard();
  try {
    wiz.result = await nativeInvoke('prog_clean', { items: ids, recycle: wiz.recycle });
    wiz.step = 'done';
  } catch (e) {
    wiz.step = 'review';
    setStatus('progStatus', 'Erreur : ' + e, 'err');
  }
  renderWizard();
}

function renderDone() {
  const r = wiz.result;
  if (!r) {
    const skipped = (wiz.queue || []).filter(q => q === 'fail').length;
    return progModal(wizHead(),
      wiz.list.length > 1 ? queueBlock() : null,
      h('div', { class: 'mok' + (skipped ? ' warn' : '') }, h('strong', {}, skipped ? 'Désinstallation terminée, avec des erreurs' : 'Désinstallation terminée'),
        h('p', { class: 'muted small' }, 'Vous pourrez chercher les restes plus tard avec « Restes oubliés ».')),
      h('div', { class: 'mact' }, h('button', { onclick: () => closeWizard(true) }, 'Terminer')));
  }
  const fails = r.report.filter(x => x.result.startsWith('échec'));
  const later = r.report.filter(x => !x.result.startsWith('échec') && x.result !== 'supprimé');
  return progModal(wizHead(),
    h('div', { class: 'mok' + (fails.length ? ' warn' : '') },
      h('strong', {}, fails.length ? 'Nettoyage terminé, avec des erreurs' : 'Nettoyage terminé'),
      h('p', { class: 'muted small' }, `${plural(r.done, 'élément supprimé', 'éléments supprimés')} · ${fmtSize(r.freed)}`),
      h('p', { class: 'muted small' }, 'Un regret ? « Historique » permet de tout remettre.')),
    later.length ? h('div', { class: 'small' }, h('strong', {}, 'À noter'),
      later.map(x => h('div', {}, h('span', { class: 'lpath' }, x.path), h('span', { class: 'muted' }, ' — ' + x.result)))) : null,
    fails.length ? h('div', { class: 'merr' }, h('strong', {}, 'Non supprimé'),
      fails.map(x => h('div', {}, h('span', { class: 'lpath' }, x.path), ' — ' + x.result))) : null,
    h('div', { class: 'mact' }, h('button', { onclick: () => closeWizard(true) }, 'Terminer')));
}

// ---------- Historique des nettoyages ----------

async function openHistory() {
  hist = { entries: null };
  renderHistory();
  try {
    hist.entries = await nativeInvoke('prog_history');
  } catch (e) {
    hist.entries = [];
    setStatus('progStatus', `Historique illisible : ${e}`, 'err');
  }
  if (hist) renderHistory();
}

const fmtStamp = s => new Date(s * 1000).toLocaleString(LOCALE, { day: 'numeric', month: 'long', year: 'numeric', hour: '2-digit', minute: '2-digit' });

function renderHistory() {
  if (!hist) return;
  const head = h('div', { class: 'mhead' }, avatar('historique', '↺'),
    h('div', {}, h('h3', {}, 'Historique des nettoyages'),
      h('div', { class: 'muted small' }, 'Remet les réglages, et les fichiers encore dans la corbeille.')));
  const close = h('div', { class: 'mact' }, h('button', { class: 'ghost', disabled: !!hist.busy, onclick: () => closeWizard(!!hist.changed) }, 'Fermer'));
  if (!hist.entries) return progModal(head, h('div', { class: 'mwait' }, h('div', { class: 'spin' }), h('strong', {}, 'Lecture…')), close);
  if (!hist.entries.length) return progModal(head, h('p', { class: 'muted' }, 'Aucun nettoyage pour l’instant.'), close);
  return progModal(head,
    h('div', { class: 'hlist mscroll' }, hist.entries.map(e => h('div', { class: 'hrow' + (e.annule ? ' undone' : '') },
      h('div', { style: 'min-width: 0' },
        h('strong', { translate: 'no' }, e.programme),
        h('div', { class: 'muted small' }, `${fmtStamp(e.date)} · ${plural(e.supprimes, 'élément supprimé', 'éléments supprimés')}`)),
      e.annule ? h('span', { class: 'chip unk' }, 'Annulé')
        : !e.annulables ? h('span', { class: 'chip unk', title: 'Fichiers supprimés définitivement, ou corbeille vidée' }, 'Non annulable')
          : hist.confirm === e.id
            ? h('div', { class: 'row-inline' },
              h('button', { class: 'ghost mini', disabled: !!hist.busy, onclick: () => { hist.confirm = null; renderHistory(); } }, 'Non'),
              h('button', { class: 'mini', disabled: !!hist.busy, onclick: () => undoEntry(e) }, hist.busy ? 'Remise en place…' : 'Tout remettre'))
            : h('button', { class: 'ghost', disabled: !!hist.busy,
              onclick: () => { hist.confirm = e.id; renderHistory(); } }, 'Annuler'),
      e.elements.length ? h('details', {}, h('summary', {}, 'Détail'),
        h('ul', {}, e.elements.map(x => h('li', {}, x.path, h('span', { class: 'muted' }, ' — ' + x.result + (x.undo ? '' : ' (non annulable)')))))) : null))),
    close);
}

async function undoEntry(e) {
  hist.busy = true;
  renderHistory();
  try {
    const r = await nativeInvoke('prog_undo', { id: e.id });
    const msg = plural(r.restored, 'élément remis', 'éléments remis') + (r.failed ? ` · ${r.failed} en échec` : '') + (r.reboot ? ' · redémarrez le PC pour finir' : '');
    setStatus('progStatus', msg, r.failed ? 'err' : 'ok');
    hist.changed = true;
    hist.entries = await nativeInvoke('prog_history');
  } catch (err) {
    setStatus('progStatus', `Annulation impossible : ${err}`, 'err');
  }
  hist.busy = false;
  hist.confirm = null;
  renderHistory();
}

// Ouverture de la page (js/shell.js) : la première lecture prend une ou deux secondes
function programsOpen() {
  if (!progs.list) loadPrograms();
  else renderPrograms();
}
$('progReload').onclick = loadPrograms;
// Version du Microsoft Store : jamais d'élévation ni de modification hors de l'appli, donc pas de page Programmes
if (NATIVE) nativeInvoke('prog_store').then(store => { if (store) document.querySelector('nav [data-tab="programs"]').hidden = true; }).catch(() => {});
