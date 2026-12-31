// PeriphHub — fenêtre en verre : pas de barre de titre Windows (« decorations: false »), donc nos propres
// boutons réduire / agrandir / fermer, et le haut de la fenêtre pour la déplacer (attribut
// data-tauri-drag-region, double-clic pour agrandir). Aucune dépendance : marche même si le reste échoue.
(() => {
  const root = document.documentElement;
  const win = window.__TAURI__?.window?.getCurrentWindow?.();
  root.classList.toggle('native', !!win);
  if (win) {
    const max = document.getElementById('winMax');
    const sync = () => win.isMaximized().then(on => {
      root.classList.toggle('maximized', on);
      const label = on ? 'Restaurer' : 'Agrandir';
      max.title = label;
      max.setAttribute('aria-label', label);
    }).catch(() => {});
    document.getElementById('winMin').onclick = () => win.minimize();
    max.onclick = () => win.toggleMaximize().then(sync);
    // Fermer passe par la même question que la croix de Windows (background.rs : on_close)
    document.getElementById('winClose').onclick = () => win.close();
    let t = 0;
    addEventListener('resize', () => { clearTimeout(t); t = setTimeout(sync, 80); });
    sync();
  }
  addEventListener('blur', () => root.classList.add('away'));
  addEventListener('focus', () => root.classList.remove('away'));

  // Reflet : la lumière du bord et de la surface suit le pointeur, sur la carte survolée seulement
  const LIT = '.pcard, .tile, .card, .vcard, .kpi, .qcard, .hero, .field, .dhero, .mode, .homefoot';
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  let el = null, x = 0, y = 0, raf = 0;
  addEventListener('pointermove', e => {
    if (e.pointerType === 'touch') return;
    x = e.clientX; y = e.clientY; el = e.target.closest?.(LIT);
    if (el && !raf) raf = requestAnimationFrame(() => {
      raf = 0;
      if (!el?.isConnected) return;
      const r = el.getBoundingClientRect();
      el.style.setProperty('--mx', Math.round(x - r.left) + 'px');
      el.style.setProperty('--my', Math.round(y - r.top) + 'px');
    });
  }, { passive: true });
})();
