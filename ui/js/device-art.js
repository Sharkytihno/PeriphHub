// PeriphHub — pages d'appareils en « bento » : l'appareil dessiné en verre avec ses chiffres clés, puis
// des tuiles rangées toutes seules (ui/bento.css). Utilise h (js/devices.js).

// ---------- Dessins ----------
// Traits et remplissages viennent des classes (bento.css) ; --glow : couleur de l'éclairage de l'appareil.

let artN = 0;
const ART = {
  souris: id => `<svg viewBox="0 0 200 250">${artDefs(id)}
    <ellipse class="glow" cx="100" cy="226" rx="62" ry="16"/>
    <path class="shell" fill="url(#${id}b)" d="M100 10c44 0 68 32 68 88v58c0 52-26 82-68 82s-68-30-68-82V98c0-56 24-88 68-88Z"/>
    <path class="hot" data-hot="0" d="M96 12C56 14 35 44 34 96c20-8 40-12 62-13Z"/>
    <path class="hot" data-hot="1" d="M104 12c40 2 61 32 62 84-20-8-40-12-62-13Z"/>
    <path class="seam" d="M100 11v24M100 77v8M33 98c22-9 44-13 67-13s45 4 67 13"/>
    <rect class="hot part" data-hot="2" x="91" y="35" width="18" height="42" rx="9"/>
    <path class="seam" d="M96 46h8M96 53h8M96 60h8"/>
    <rect class="hot part" data-hot="4" x="25" y="108" width="13" height="28" rx="6.5"/>
    <rect class="hot part" data-hot="3" x="25" y="141" width="13" height="28" rx="6.5"/>
    <rect class="hot part" data-hot="5" x="93" y="95" width="14" height="14" rx="7"/>
    <path class="lightline" d="M66 204c20 12 48 12 68 0"/>
    <path class="gloss" fill="url(#${id}g)" d="M100 16c-36 0-58 28-60 78 14-24 40-38 76-40 8-1 12-38-16-38Z"/></svg>`,
  clavier: id => {
    const rows = [[1,1,1,1,1,1,1,1,1,1,1,1,1,2], [1.5,1,1,1,1,1,1,1,1,1,1,1,1,1.5], [1.8,1,1,1,1,1,1,1,1,1,1,1,2.2], [2.3,1,1,1,1,1,1,1,1,1,1,1.7,1], [1.25,1.25,1.25,6,1,1,1,1.25,1]];
    let keys = '';
    rows.forEach((r, y) => {
      const total = r.reduce((a, b) => a + b, 0), u = 336 / total;
      let x = 12;
      for (const w of r) { keys += `<rect class="cap" x="${(x + 1.5).toFixed(1)}" y="${14 + y * 24}" width="${(w * u - 3).toFixed(1)}" height="20" rx="5" style="--i:${Math.round(x / 3.6)}"/>`; x += w * u; }
    });
    return `<svg viewBox="0 0 360 160">${artDefs(id)}<ellipse class="glow" cx="180" cy="142" rx="150" ry="13"/>
      <rect class="shell" fill="url(#${id}b)" x="3" y="4" width="354" height="136" rx="18"/>${keys}
      <path class="gloss" fill="url(#${id}g)" d="M21 6h300c-90 14-200 34-312 88V22C9 13 13 6 21 6Z"/></svg>`;
  },
  casque: id => `<svg viewBox="0 0 230 220">${artDefs(id)}
    <ellipse class="glow" cx="115" cy="204" rx="78" ry="12"/>
    <path class="band" d="M36 124C30 54 66 18 115 18s85 36 79 106"/><path class="band in" d="M48 122C44 66 74 36 115 36s71 30 67 86"/>
    <rect class="shell" fill="url(#${id}b)" x="18" y="104" width="44" height="78" rx="21"/><rect class="shell" fill="url(#${id}b)" x="168" y="104" width="44" height="78" rx="21"/>
    <rect class="part" x="54" y="112" width="17" height="62" rx="8.5"/><rect class="part" x="159" y="112" width="17" height="62" rx="8.5"/>
    <path class="lightline" d="M31 130v26M199 130v26"/><path class="mic" d="M34 180c4 20 22 28 48 27"/><rect class="part" x="80" y="200" width="22" height="13" rx="6.5"/>
    <path class="gloss" fill="url(#${id}g)" d="M39 106c-12 0-19 9-19 20v22c8-14 20-22 40-24 0-10-9-18-21-18ZM189 106c-12 0-19 9-19 20v22c8-14 20-22 40-24 0-10-9-18-21-18Z"/></svg>`,
  manette: id => `<svg viewBox="0 0 280 200">${artDefs(id)}<ellipse class="glow" cx="140" cy="182" rx="92" ry="12"/>
    <path class="shell" fill="url(#${id}b)" d="M84 34c18 0 24 8 56 8s38-8 56-8c36 0 58 54 62 104 2 26-10 36-24 36-22 0-34-38-56-38h-76c-22 0-34 38-56 38-14 0-26-10-24-36 4-50 26-104 62-104Z"/>
    <circle class="part" cx="105" cy="112" r="19"/><circle class="part" cx="175" cy="112" r="19"/>
    <path class="part" d="M68 66h10V56h12v10h10v12H90v10H78V78H68Z"/>
    <circle class="part" cx="204" cy="58" r="7"/><circle class="part" cx="204" cy="86" r="7"/><circle class="part" cx="190" cy="72" r="7"/><circle class="part" cx="218" cy="72" r="7"/>
    <path class="lightline" d="M122 60h36"/></svg>`,
  // Carte mère : les prises d'éclairage y sont posées, chacune avec sa lumière (data-hot : numéro de zone)
  carte: id => `<svg viewBox="0 0 260 260">${artDefs(id)}
    <rect class="shell" fill="url(#${id}b)" x="6" y="6" width="248" height="248" rx="20"/>
    <rect class="part" x="78" y="52" width="66" height="66" rx="10"/><rect class="part dim" x="90" y="64" width="42" height="42" rx="6"/>
    <path class="slot" d="M164 40v92M174 40v92M188 40v92M198 40v92"/><rect class="part" x="24" y="24" width="30" height="88" rx="8"/><rect class="part" x="66" y="24" width="80" height="16" rx="6"/>
    <path class="slot" d="M34 156h146M34 188h146M34 220h96"/><rect class="part dim" x="196" y="160" width="40" height="40" rx="9"/></svg>`,
};
function artDefs(id) {
  return `<defs><linearGradient id="${id}b" x1=".1" y1="0" x2=".9" y2="1"><stop class="s1" offset="0"/><stop class="s2" offset=".5"/><stop class="s3" offset="1"/></linearGradient>
    <linearGradient id="${id}g" x1="0" y1="0" x2=".5" y2="1"><stop class="g1" offset="0"/><stop class="g2" offset="1"/></linearGradient></defs>`;
}

// Dessin d'un appareil ; à défaut d'un dessin pour ce genre, sa grande icône dans une bulle de verre
function deviceArt(kind, { glow = '' } = {}) {
  const make = ART[kind];
  const box = h('div', { class: 'art art-' + (make ? kind : 'icone'), style: glow ? `--glow:${glow}` : null, 'aria-hidden': 'true' });
  if (make) box.innerHTML = make('art' + (++artN));
  else box.append(...[typeof kindIcon === 'function' ? kindIcon(kind) : null].filter(Boolean));
  return box;
}

// Batterie : anneau, avec le pourcentage au milieu
function batteryRing(level, charging) {
  const c = level <= 10 ? 'var(--err)' : level <= 25 ? 'var(--warn)' : 'var(--ok)';
  return h('div', { class: 'ring', style: `--p:${Math.max(0, Math.min(100, level))};--rc:${c}`, role: 'img', 'aria-label': `Batterie ${level} %` },
    h('strong', {}, String(level), h('small', {}, '%')), h('span', {}, charging ? 'En charge' : 'Batterie'));
}

/** En-tête d'un appareil : [batterie] dessin [chiffres clés]. stats : [[nom, valeur], …] */
function deviceHero(kind, stats, { battery, glow, art } = {}) {
  const list = (stats || []).filter(Boolean).map(([l, v]) => h('div', { class: 'dstat' }, h('strong', {}, v), h('span', {}, l)));
  if (!list.length && !battery) return null;
  const level = battery?.level;
  const left = level != null ? batteryRing(level, battery.charging) : list.length > 1 ? list.shift() : h('span', {});
  return h('div', { class: 'dhero' }, h('div', { class: 'dleft' }, left), art || deviceArt(kind, { glow }), h('div', { class: 'dright' }, list));
}

// ---------- Rangement des tuiles ----------

// Contenu qui a besoin de toute la largeur
const BENTO_WIDE = '.eq, .effects, .tanks, .fxs, .steps, .lvls, .presets, .row-inline.big, .subedit, .stack, .kbd, .curvebox, textarea, svg.curve';
/** Une ligne n'a jamais de trou : tuiles par deux, par trois si elles sont courtes, seule = toute la largeur */
function bento(box) {
  if (!box?.classList || !box.children) return;
  box.classList.add('bento');
  let run = [];
  const flush = () => {
    const small = f => (f.textContent || '').length < 90 && !f.querySelector('.seg button:nth-child(4), .bars, .track, .lift, input[type=range]');
    let i = 0;
    while (i < run.length) {
      const left = run.length - i;
      const n = left === 1 ? 1 : left >= 3 && left !== 4 && run.slice(i, i + 3).every(small) ? 3 : 2;
      for (const f of run.slice(i, i + n)) f.classList.add(['', 'b6', 'b3', 'b2'][n]);
      i += n;
    }
    run = [];
  };
  let side = 0; // tuile haute à gauche (f.tall = N) : les N suivantes s'empilent à sa droite
  for (const f of [...box.children]) {
    if (!f.classList?.contains('field')) { flush(); side = 0; continue; }
    f.classList.remove('b2', 'b3', 'b6');
    if (f.tall || side) { flush(); side = f.tall || side - 1; f.classList.add('b3', ...(f.tall ? ['tall'] : [])); continue; }
    const wide = f.querySelector(BENTO_WIDE) || f.querySelectorAll('.toggle').length > 3 || (f.querySelector('.seg')?.textContent || '').length > 52;
    if (wide) { flush(); f.classList.add('b6'); } else run.push(f);
  }
  flush();
}

// ---------- Effets lumineux ----------

// Aperçu d'après le nom de l'effet (français ou anglais) : même famille, même dessin
const FX_KIND = [[/éteint|\boff\b/i, 'off'], [/clignot|strobo|flash|strobe|éclair|lightning/i, 'blink'], [/respir|breath|puls/i, 'breath'],
  [/cycle|spectr/i, 'cycle'], [/vague|wave|arc-en|rainbow|ruban|chenill|comet|comète|marquee|dégrad|gradient|météor|balay|visor/i, 'wave'], [/rotation|tourbillon|spiral|croix/i, 'spin'],
  [/fixe|static|direct|monochrom|unie|solid|personnalis|custom/i, 'solid']];
const fxKind = label => FX_KIND.find(([re]) => re.test(label))?.[1] || 'mix';
/** Tuiles d'effets avec leur aperçu (il bouge au survol seulement). options : [{ v, label }] */
function fxPicker(options, current, color, onPick) {
  return h('div', { class: 'fxs', role: 'group', style: `--fx:${color || 'var(--accent)'}` }, options.map(o =>
    h('button', { class: 'fx' + (o.v === current ? ' on' : ''), 'aria-pressed': String(o.v === current), onclick: () => o.v !== current && onPick(o.v) },
      h('i', { class: 'fx-' + fxKind(o.label) }), h('span', {}, o.label))));
}
