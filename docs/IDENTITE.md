# Identité visuelle « Orbit »

Un moyeu (PeriphHub) et des appareils autour : le logiciel qui relie tout, sans se mettre au milieu.

## Logo

`assets/logo.svg` (source des icônes : `npx tauri icon assets/logo.svg -o src-tauri/icons`).
Des gouttes blanches qui se rejoignent, sur une tuile bleue éclairée de corail en bas à droite.
Taille minimale : 16 px. Ne pas déformer, ne pas recolorer la tuile. `ui/index.html` en contient une copie en ligne,
`ui/favicon.svg` une autre : les trois changent ensemble.
Logotype : « Periph » en couleur du texte, « Hub » dans la couleur d'accent, Segoe UI Variable Display gras.

## Fenêtre

Pas de cadre Windows (`decorations: false`) : `ui/js/window.js` dessine les trois boutons dans une capsule de verre et
`#winbar` sert à déplacer la fenêtre. Le contenu défile sous la capsule en s'estompant.

## Matière : le verre

Des panneaux translucides posés sur une lumière d'ambiance (`ui/glass.css`, chargé après `ui/style.css`).

- **Fond** : quatre lumières fixes, plus fortes à gauche. La barre de titre de Windows 11 prend la couleur du haut (`--top`).
- **Bord** : un trait clair en haut à gauche, qui s'éteint puis revient en bas à droite, comme sur une vraie tranche de verre.
- **Formes** : boutons et onglets en pilule, cartes de 22 à 30 px, barre latérale flottante à 26 px.
- **Goutte** : le choix actif glisse d'un onglet à l'autre (`liquidMove`), il n'apparaît pas d'un coup.
- **Boutons pleins** : dégradé de l'ambiance (`--btn`), texte `--ink`. Le choix actif a toujours cette couleur. Un seul par écran si possible.
- **Accueil** : aurore à droite, texte à gauche sur fond calme ; chaque appareil connecté est une bulle sur l'orbite.

Le vrai flou (`backdrop-filter`) est réservé à ce qui passe au-dessus du contenu (notifications, fenêtres, bandeaux
collants) : une carte posée sur un fond déjà doux n'en a pas besoin. Aucune animation permanente au repos.

## Pages d'appareils : le bento

Un réglage montre ce qu'il change (`ui/js/controls.js`) : réservoirs (`dpiTanks`), barres pour « plus fort » (`bars`), étapes
pour une durée (`track`), dessins (`liftPicker`, `anglePicker`, `depthPicker`). Pas de rangée de boutons s'il existe mieux.

`ui/bento.css` et `ui/js/device-art.js`. En haut, l'appareil dessiné (`deviceHero`) entre sa batterie et ses deux ou trois
chiffres utiles ; dessous, une tuile par réglage (`bento(box)` choisit les largeurs). Un effet lumineux se choisit sur un
aperçu (`fxPicker`), jamais dans une liste. Ce qui reste à enregistrer fait apparaître une barre en bas (`.savebar`).

## Ambiances

Choix dans Options → Général, en sombre comme en clair. Les couleurs vivent dans `ui/glass.css`, les noms dans
`ui/js/theme.js` et `ui/js/shell.js` ; `tests/ecrans.test.mjs` vérifie les contrastes (4,5:1).

| Ambiance | Lumière | Boutons |
|---|---|---|
| Orbite (par défaut) | bleu nuit, azur, sarcelle, corail | `#2970e6 → #1f62d8` |
| Braise | ambre, brique | `#ffd79a → #ff9c84` |
| Océan | bleu, turquoise | `#a5e6ff → #7fb4ff` |
| Forêt | émeraude, sarcelle | `#c0f5c6 → #74dfc4` |
| Nuit | gris neutre | `#ffffff → #ccd0de` |

Quelle que soit l'ambiance, l'orange ne sert qu'à la mémoire des logiciels constructeurs, le vert qu'au gain et aux
appareils connectés.

## Mouvement

Courbe `cubic-bezier(.2, .8, .2, 1)`. Entrée de page 260 ms, cartes en cascade (50 ms d'écart) à
l'ouverture d'une page seulement, compteur de mémoire 700 ms, anneau de l'accueil qui tourne pendant une
analyse. Tout est coupé si Windows demande moins d'animations ; si Windows coupe la transparence, les
surfaces deviennent pleines.
