// L'interface anglaise ne doit plus contenir de texte français : tout texte écrit dans l'interface ou
// produit par le moteur d'Optimisation doit avoir sa traduction dans ui/i18n/en.js.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';

const read = p => fs.readFileSync(path.resolve(p), 'utf8').replace(/\r\n/g, '\n');

const ctx = (() => {
  const ctx = { localStorage: { getItem: () => 'en' }, navigator: { language: 'en-GB' }, console,
    document: { documentElement: {}, body: null, createTreeWalker: () => ({ nextNode: () => null }) },
    MutationObserver: class { observe() {} }, NodeFilter: {} };
  vm.createContext(ctx);
  vm.runInContext(read('ui/i18n/en.js') + '\n' + read('ui/js/i18n.js') + '\nglobalThis.tr = trText; globalThis.fr = I18N_EN; globalThis.tpl = I18N_EN_T;', ctx);
  return ctx;
})();
const tr = ctx.tr;

// Un texte resté français se reconnaît à ses accents ou à ses petits mots
const FR = /[éèêàùçôîœ«»]|\b(le|la|les|des|une|du|est|sont|pour|avec|dans|sur|vous|votre|vos|sans|pas|aux|puis|ou|un|et|au|ce|cette|tout|carte|réglage|essai|garder|retirer|ouvrir)\b/i;
const words = l => l.join(' ').toLowerCase().replace(/’/g, "'").match(/[a-zà-ÿœ]{4,}/g);
// Mots vus dans les textes français et jamais dans leur traduction : repèrent une phrase à moitié traduite
const enWords = new Set(words(Object.values(ctx.fr).concat(Object.values(ctx.tpl))));
const frWords = new Set(words(Object.keys(ctx.fr).concat(Object.keys(ctx.tpl))).filter(w => !enWords.has(w) && !/^(direct|image|main|font|weight|micro|capture|plus|direction|erreurs|bouton|slim|journal|soutenue|rollback|puce|github)$/.test(w)));
const french = s => FR.test(s.replace(/PeriphHub\w*/g, '')) || (words([s]) || []).some(w => frWords.has(w));
const norm = s => s.replace(/'/g, '’');

/** Textes d'un source JS ou Rust : commentaires et expressions régulières sautés, « 'a' + 'b' » recollés,
 *  parties variables remplacées par {} et leur contenu examiné à son tour. */
export function literals(src, rust = false) {
  const out = [];
  let last = null, between = '';
  const push = s => {
    if (last !== null && /^\s*\+\s*$/.test(between)) out[last] += s;
    else { out.push(s); last = out.length - 1; }
    between = '';
  };
  const inner = [];
  for (let i = 0; i < src.length; i++) {
    const c = src[i];
    if (c === '/' && src[i + 1] === '/') { i = src.indexOf('\n', i); if (i < 0) break; continue; }
    if (c === '/' && src[i + 1] === '*') { i = src.indexOf('*/', i) + 1; continue; }
    if (!rust && c === '/' && /(^|[(,=:[!&|?{};+\n]|=>|return)\s*$/.test(src.slice(Math.max(0, i - 12), i))) {
      let set = false;
      for (i++; i < src.length && (src[i] !== '/' || set) && src[i] !== '\n'; i++) {
        if (src[i] === '\\') i++; else if (src[i] === '[') set = true; else if (src[i] === ']') set = false;
      }
      between += 'r'; continue;
    }
    if (rust ? c !== '"' : !'\'"`'.includes(c)) { between += c; continue; }
    let s = '';
    // Chaîne brute de Rust (r"C:\") : « \ » n'y échappe rien
    if (rust && src[i - 1] === 'r' && !/\w/.test(src[i - 2])) { const end = src.indexOf('"', i + 1); push(src.slice(i + 1, end)); i = end; continue; }
    for (i++; i < src.length && src[i] !== c; i++) {
      if (src[i] === '\\') {
        i++;
        if (src[i] === '\n') { while (/\s/.test(src[i + 1])) i++; continue; }
        s += { n: '\n', t: '\t' }[src[i]] ?? src[i];
      } else if (c === '`' && src[i] === '$' && src[i + 1] === '{') {
        const start = i += 2;
        for (let depth = 1, q = ''; i < src.length; i++) {
          if (src[i] === '\\') { i++; continue; }
          if (q && q !== '`') { if (src[i] === q) q = ''; continue; }
          if (src[i] === "'" || src[i] === '"') { q = src[i]; continue; }
          if (src[i] === '{') depth++; else if (src[i] === '}' && !--depth) break;
        }
        inner.push(src.slice(start, i)); s += '{}';
      } else s += src[i];
    }
    push(s);
  }
  return out.concat(...inner.map(x => literals(x, rust)));
}

// Traduit, ou morceau d'une phrase plus longue qui l'est (textes assemblés dans le code)
const known = Object.keys(ctx.fr).concat(Object.keys(ctx.tpl)).map(norm).join('\n');
const translated = s => !french(tr(s.replace(/\{\}/g, '42'))) || (s.length > 3 && !/^[A-ZÀ-Ý].*[.!?]$/s.test(s) && known.includes(norm(s)));
export const missing = list => [...new Set(list.map(s => s.trim()))]
  .filter(s => s.length > 1 && !s.startsWith('[') && !/^(https?:|--|<|[\w-]+[_.-][\w.-]+$|card )/.test(s) && french(s) && !translated(s));

// Rapport de diagnostic : lu par le développeur, en français dans toutes les langues
const noDiag = src => src.replace(/^(async )?function (?:sys|device|global|full|fc|sensors)Diag\([\s\S]*?^\}/gm, '');
// Jamais affichés, ou traduits par une règle de pluriel (I18N_EN_RE) vérifiée plus bas
const PASS = new Set(['Français', 'programme sélectionné', 'programmes sélectionnés', 'reste trouvé', 'restes trouvés', 'élément laissé en place', 'éléments laissés en place',
  'élément remis', 'éléments remis', 'élément supprimé', 'éléments supprimés', 'sélectionné', 'sélectionnés', 'les {} ventilateurs', 'le ventilateur', 'et', '{} sur {}', 'Boîtier ·', 'démarrage auto', 'démarrages auto', 'Branché sur la', '· arrêt :',
  '{} piloté{}', '{} sortie{} sans ventilateur détecté ({})', '{} logiciel{} déjà allégé{} ou inactif{}', '{} appareil{} piloté{} par OpenRGB',
  'Tout marche : {} réglage{} sur {}.', '{} réglage{} sur {} marche{}.', '· ÉCHEC', ', batterie', '· Point chaud {}', 'erreur|', 'Sonde {} · {} · lecture seule · {} s', '· Puce {}', 'erreur|',
  'Capteur $1', 'Emplacement PCIe $1', 'Ventilateur $1', 'Ventilateur $2', 'Ventilateur processeur $3', 'ventilateur(s) de 12 LED', 'Bloc de cœurs $1', 'Carte mère $1', 'Ventilateur boîtier $2', '· éclairage {}', 'Pilote {} · {} · En ce moment :', ') : utilisez « Copier le diagnostic » et envoyez-le vous-même.']);
const jsFiles = ['ui/js', 'ui/js/drivers'].flatMap(d => fs.readdirSync(d).filter(f => f.endsWith('.js')).map(f => `${d}/${f}`))
  .filter(f => !/rongyuan-models|native-hid|probes|js\/i18n/.test(f));

for (const f of jsFiles) test(`Anglais : tous les textes de ${f} sont traduits`, () => {
  const src = noDiag(read(f)).split('// Exports pour tests')[0];
  assert.deepEqual(missing(literals(src)).filter(s => !PASS.has(s)), []);
});

const rust = (f, vars = '{}') => literals(read(f).split('#[cfg(test)]')[0].replace(/'"'/g, "' '"), true)
  .map(s => s.replace(/\{profile_term\}/g, 'XMP').replace(/\{[^}]*\}/g, vars));

test('Anglais : tous les constats, guides et avertissements du moteur d’Optimisation sont traduits', () => {
  assert.deepEqual(missing(['diag', 'guides', 'disclaimer', 'profiles'].flatMap(f => rust(`src-tauri/crates/tune-core/src/${f}.rs`))), []);
});

test('Anglais : tous les messages d’erreur du programme sont traduits', () => {
  // Descriptions de services, noms techniques, rapport de diagnostic et essai du matériel envoyés au développeur
  const inner = /^D:\(A|^(ADLX QueryInterface|jamais ouverte|bloquée : ne répond|pas encore lue|\{\} réussis|PeriphHub n.a pas (pu démarrer|réussi à ouvrir)|branchements et veille|aucun \(relecture|Éclairage RGB de la mémoire|- Connecté à|Températures et ventilateurs pour|en évaluation|PeriphHub déjà lancé en admin|contrôle de compte coupé|réglé sur « Ne jamais|barre-des-taches|mesures-du-pc|Service sécurisé d.optim|Power Limit 95|Remise usine 100|Micro-test CPU|Restauration d.origine 100|data\/[\w-]+\.json invalide|descripteur |ok, descripteur|erreur interne de hidapi|invalide \(0x|introuvable \(\{|rapports fonction|relecture GetFan|branchements seulement|mains libres|veille seulement|verrou bench|Volet machine|Canal : \{|action (service )?inconnue|cible CO vide|Optimisation & Watchdog|SYSTEM\\|\\installer|\{\}-valeur|\{\} : sans programme installé, inutilisé depuis \{\} mois\{\}$|MI \{\}|\{\} · \{\} · fil main)/;
  const out = fs.readdirSync('src-tauri/src').filter(f => f.endsWith('.rs')).flatMap(f => rust('src-tauri/src/' + f));
  assert.deepEqual(missing(out).filter(s => !inner.test(s)), []);
});

test('Anglais : les notes sur le matériel sont traduites, sans ligne de commande', () => {
  const out = [];
  for (const f of ['gpu/nvml', 'gpu/adlx', 'gpu/igcl', 'cpu/amd_smu', 'cpu/intel_msr', 'cpu/mod']) {
    const src = read(`src-tauri/crates/tune-helper/src/${f}.rs`).split('#[cfg(test)]')[0];
    for (const m of src.matchAll(/(?:beta_note|status_note)\b(?: =|:) (?!None|Option|String)([\s\S]*?)\n(?:        |    )\S?[^\n]*(?:amd_|let |\};)/g)) out.push(...literals(m[1], true).map(s => s.replace(/\{[^}]*\}/g, '{}')));
  }
  assert.ok(out.length >= 8, `${out.length} notes trouvées`);
  assert.deepEqual(missing(out), []);
  assert.deepEqual(out.filter(s => /--\w|\.exe/.test(s)), []);
});

test('Anglais : les pluriels sont traduits', () => {
  for (const [fr, en] of [['1 sortie sans ventilateur détecté (n° 3)', '1 header with no fan detected (n° 3)'],
    ['2 appareils pilotés par OpenRGB', '2 devices controlled by OpenRGB'], ['Tout marche : 4 réglages sur 4.', 'Everything works: 4 of 4 settings.'],
    ['3 réglages sur 4 marchent.', '3 of 4 settings work.'], ['Pilote 32.0.1 · 16 GB · En ce moment :', 'Driver 32.0.1 · 16 GB · Right now:'], ['Envoi impossible (x) : utilisez « Copier le diagnostic » et envoyez-le vous-même.', 'Sending failed (x): use “Copy diagnostics” and send them yourself.'],
    ['Batterie 83 % · Sans fil (récepteur, emplacement 1) · firmware U10', 'Battery 83 % · Wireless (receiver, slot 1) · firmware U10'],
    ['1 démarrage auto', '1 auto-start'], ['1 appareil Razer', '1 Razer device'],
    ['1 programme sélectionné', '1 program selected'], ['2 restes trouvés', '2 leftovers found'], ['31 December 2026 at 10:00 · 6 éléments supprimés', '31 December 2026 at 10:00 · 6 items deleted'],
    ['4 éléments supprimés · 145 MB', '4 items deleted · 145 MB'], ['4 sélectionnés · 145 MB', '4 selected · 145 MB'], ['1 élément remis · 2 en échec', '1 item put back · 2 failed'], ['Règle les 3 ventilateurs et la carte graphique', 'Sets the 3 fans and the graphics card'],
    ['3 améliorations possibles', '3 possible improvements']]) assert.equal(tr(fr), en);
});

test('Anglais : tous les textes de la page principale sont traduits', () => {
  const html = read('ui/index.html').replace(/<(script|style|svg)[\s\S]*?<\/\1>/g, '');
  const texts = [...html.matchAll(/>([^<>]+)</g)].map(m => m[1])
    .concat([...html.matchAll(/(?:title|placeholder|aria-label)="([^"]+)"/g)].map(m => m[1]));
  assert.deepEqual(missing(texts), []);
});
