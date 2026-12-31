// PeriphHub — réglages qu'on lit d'un coup d'œil : réservoirs (DPI), barres (fréquence), étapes (durées),
// hauteur de levée, angle. Styles : ui/bento.css. Utilise h et sameSet (js/devices.js).

// Curseurs : la partie remplie suit la poignée, partout dans l'interface (--a et --b lus par glass.css)
const rangeFill = el => {
  const at = v => ((v - el.min) / ((el.max - el.min) || 1) * 100).toFixed(1) + '%';
  const v = Number(el.value), zero = el.min < 0 && el.max > 0 ? 0 : Number(el.min); // −30…30 : rempli depuis 0
  el.style.setProperty('--a', at(Math.min(v, zero)));
  el.style.setProperty('--b', at(Math.max(v, zero)));
};
document.addEventListener?.('input', e => { if (e.target?.type === 'range') rangeFill(e.target); });
if (typeof MutationObserver !== 'undefined' && document.documentElement) {
  new MutationObserver(list => {
    for (const m of list) for (const n of m.addedNodes) {
      if (n.type === 'range') rangeFill(n);
      else if (n.firstElementChild) n.querySelectorAll('input[type=range]').forEach(rangeFill);
    }
  }).observe(document.documentElement, { childList: true, subtree: true });
}

// La page est redessinée à chaque réglage : on repart de l'ancienne hauteur pour que le niveau monte ou descende
const flowWas = new Map();
function flow(key, el, pct) {
  const was = flowWas.get(key);
  flowWas.set(key, pct);
  if (was == null || Math.abs(was - pct) < .5 || !el.animate || matchMedia('(prefers-reduced-motion: reduce)').matches) return el;
  requestAnimationFrame(() => el.animate([{ height: was + '%' }, { height: pct + '%' }], { duration: 480, easing: 'cubic-bezier(.3, 1.3, .5, 1)' }));
  return el;
}

// Le DPI se ressent en proportion (400 → 800 = 1600 → 3200) : échelle logarithmique
const dpiPct = (v, min, max) => Math.max(0, Math.min(1, Math.log(Math.max(v, min) / min) / Math.log(max / min)));
const dpiAt = (t, min, max, step) => Math.max(min, Math.min(max, Math.round(min * (max / min) ** t / step) * step));
const DPI_LOW = 200, DPI_HIGH = 12800; // plage dessinée : au-delà, le réservoir est plein
const tankLevel = v => 14 + 72 * dpiPct(v, DPI_LOW, DPI_HIGH);

/** Réservoirs de DPI. values : DPI de chaque niveau ; current : indice actif (−1 : aucun).
 *  onSet(i, v) rend les chiffres modifiables et ajoute un curseur ; onCount(n) ajoute « + » et « − ». */
function dpiTanks(values, current, { min = 50, max = 30000, step = 50, onPick, onSet, onCount, maxCount = 8, numbered = true, key = 'dpi' }) {
  const tanks = values.map((v, i) => {
    const liquid = flow(key + i, h('i', { style: `height:${tankLevel(v)}%` }), tankLevel(v));
    const on = i === current;
    const pick = h('button', { class: 'tpick', 'aria-pressed': String(on), title: on ? 'Niveau actif' : 'Rendre ce niveau actif',
      'aria-label': `${v} DPI`, onclick: () => !on && onPick(i) });
    const num = onSet ? h('input', { type: 'number', min, max, step, value: v, 'aria-label': `DPI du niveau ${i + 1}`,
      onchange: e => onSet(i, Math.max(min, Math.min(max, Number(e.target.value) || v))) }) : h('strong', {}, String(v));
    return { liquid, num, el: h('div', { class: 'tank' + (on ? ' on' : '') }, liquid, pick,
      numbered ? h('span', { class: 'tnum' }, on ? 'Actif' : String(i + 1)) : null, num, h('span', { class: 'tunit' }, 'DPI')) };
  });
  const row = h('div', { class: 'tanks', role: 'group' }, tanks.map(t => t.el),
    onCount && values.length < maxCount ? h('button', { class: 'tank add', title: 'Ajouter un niveau', onclick: () => onCount(values.length + 1) }, '+') : null);
  if (!onSet || !tanks[current]) return row;
  const { liquid, num } = tanks[current];
  const show = v => { num.value = v; liquid.style.height = tankLevel(v) + '%'; };
  const at = e => dpiAt(e.target.value / 1000, DPI_LOW, Math.min(max, DPI_HIGH), step);
  return h('div', { class: 'tankbox' }, row, h('div', { class: 'row-inline' },
    h('input', { type: 'range', min: 0, max: 1000, step: 1, value: Math.round(1000 * dpiPct(values[current], DPI_LOW, Math.min(max, DPI_HIGH))),
      'aria-label': 'DPI du niveau actif', 'aria-valuetext': values[current] + ' DPI',
      oninput: e => { show(at(e)); e.target.setAttribute('aria-valuetext', at(e) + ' DPI'); }, onchange: e => onSet(current, at(e)) }),
    onCount && values.length > 1 ? h('button', { class: 'mini ghost', onclick: () => onCount(values.length - 1) }, 'Retirer le dernier niveau') : null));
}

/** Barres qui montent, pour une valeur où « plus haut » veut dire « plus fort ». short(v) : libellé sous la barre */
function bars(options, current, onPick, short) {
  const at = options.findIndex(o => o.v === current);
  return h('div', { class: 'bars', role: 'group' }, options.map((o, i) =>
    h('button', { class: i === at ? 'on' : i < at ? 'lit' : '', 'aria-pressed': String(i === at), 'aria-label': o.label, title: o.label,
      onclick: () => i !== at && onPick(o.v) },
      h('i', { style: `height:${Math.round(20 + 80 * i / Math.max(1, options.length - 1))}%` }), h('span', {}, short ? short(o.v) : o.label))));
}

/** Étapes sur une ligne, pour une durée. « Jamais » (0) se range au bout : c'est la plus longue. */
function track(options, current, onPick) {
  const list = [...options.filter(o => o.v !== 0), ...options.filter(o => o.v === 0)];
  const at = list.findIndex(o => o.v === current);
  return h('div', { class: 'track', role: 'group', style: `--n:${list.length};--at:${Math.max(0, at)}` }, list.map((o, i) =>
    h('button', { class: i === at ? 'on' : i < at ? 'lit' : '', 'aria-pressed': String(i === at),
      onclick: () => i !== at && onPick(o.v) },
      h('i', {}), h('span', {}, o.label))));
}

/** Distance de levée : la souris dessinée de profil, de plus en plus haut au-dessus du tapis */
function liftPicker(options, current, onPick) {
  return h('div', { class: 'lift', role: 'group' }, options.map((o, i) => {
    const up = 5 + 26 * i / Math.max(1, options.length - 1), y = 62 - up;
    const b = h('button', { class: o.v === current ? 'on' : '', 'aria-pressed': String(o.v === current), onclick: () => o.v !== current && onPick(o.v) });
    b.innerHTML = `<svg viewBox="0 0 120 76" aria-hidden="true"><path class="pad" d="M10 66h100"/><path class="ray" d="M60 ${y + 2}V65"/>
      <path class="body" d="M22 ${y}c0-17 15-25 36-25 24 0 40 11 41 22 0 2-1 3-3 3Z"/><path class="btn" d="M63 ${y - 25}c2 8 12 13 33 14"/></svg>`;
    b.append(h('span', {}, o.label));
    return b;
  }));
}

/** Angle : la souris vue de dessus tourne avec le curseur */
function anglePicker(value, min, max, onCommit) {
  const art = h('div', { class: 'turner', 'aria-hidden': 'true' });
  art.innerHTML = `<svg viewBox="0 0 90 90"><path class="axis" d="M45 3v84"/><g><path class="body" d="M45 16c14 0 21 10 21 27v13c0 14-8 22-21 22s-21-8-21-22V43c0-17 7-27 21-27Z"/><path class="btn" d="M45 16v24M24 42c14-4 28-4 42 0"/></g></svg>`;
  const g = art.querySelector?.('g'), turn = v => { if (g) g.style.transform = `rotate(${v}deg)`; };
  turn(value);
  const ctl = slider(min, max, 1, value, '°', onCommit);
  ctl.firstChild?.addEventListener?.('input', e => turn(e.target.value));
  return h('div', { class: 'turnbox' }, art, ctl);
}

/** Profondeur d'une touche (centièmes de mm) : la touche dessinée s'enfonce jusqu'à la ligne où elle compte */
function depthPicker(value, [min, max], { disabled = false, text = '' }, onCommit) {
  const art = h('div', { class: 'turner', 'aria-hidden': 'true' });
  art.innerHTML = '<svg viewBox="0 0 90 90"><path class="axis" d="M16 26h58"/><g><path class="body" d="M31 26h28l7 20H24Z"/><path class="btn" d="M45 46v10"/></g><path class="body" d="M22 78V62h12M68 78V62H56M22 78h46"/></svg>';
  const g = art.querySelector?.('g'), push = v => { if (g) g.style.transform = `translateY(${(v * 100 / max * 18).toFixed(1)}px)`; };
  push(value / 100);
  const ctl = slider(min / 100, max / 100, .05, value / 100, ' mm', v => onCommit(Math.round(v * 100)), disabled, text);
  ctl.firstChild?.addEventListener?.('input', e => push(e.target.value));
  return h('div', { class: 'turnbox' }, art, ctl);
}

/** Légende sous un curseur : ce que veut dire chaque bout */
const ends = (left, right) => h('div', { class: 'ends' }, h('span', {}, left), h('span', {}, right));

/** Grande valeur en tête d'un réglage, avec ce qu'elle veut dire */
const readout = (value, note) => h('div', { class: 'readout' }, h('strong', {}, value), note ? h('span', {}, note) : null);
