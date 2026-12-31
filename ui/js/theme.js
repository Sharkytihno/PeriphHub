// PeriphHub — thème clair / sombre. Chargé sans « defer » dans <head> : le bon thème est posé
// avant le premier affichage (pas de flash blanc ou noir). Choix retenu : system | light | dark.
const themeMedia = matchMedia('(prefers-color-scheme: light)');

function themeChoice() {
  try { return localStorage.getItem('theme') || 'system'; } catch { return 'system'; }
}

// Ambiance : les lumières du fond et la couleur des boutons (ui/glass.css)
const AMBIANCES = ['orbit', 'ember', 'ocean', 'forest', 'night'];
function ambianceChoice() {
  try { const a = localStorage.getItem('ambience'); return AMBIANCES.includes(a) ? a : 'orbit'; } catch { return 'orbit'; }
}

function applyTheme(choice = themeChoice()) {
  const t = choice === 'system' ? (themeMedia.matches ? 'light' : 'dark') : choice;
  document.documentElement.dataset.theme = t;
  document.documentElement.dataset.ambience = ambianceChoice();
  // Barre de titre Windows assortie (fenêtre de l'appli seulement) : même couleur que le haut du fond
  const top = getComputedStyle(document.documentElement).getPropertyValue('--top').trim();
  window.__TAURI__?.core.invoke('ui_theme', { theme: choice === 'system' ? null : t, caption: top || null }).catch(() => {});
}

function setAmbiance(name) {
  try { localStorage.setItem('ambience', name); } catch {}
  setTheme(themeChoice());
}

function setTheme(choice) {
  try { localStorage.setItem('theme', choice); } catch {}
  // Pas de fondu de toutes les couleurs pendant la bascule
  document.body.classList.add('notrans');
  applyTheme(choice);
  requestAnimationFrame(() => requestAnimationFrame(() => document.body.classList.remove('notrans')));
}

themeMedia.addEventListener('change', () => { if (themeChoice() === 'system') applyTheme('system'); });
applyTheme();
