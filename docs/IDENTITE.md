# Identité visuelle « Orbit »

Un moyeu (PeriphHub) et trois périphériques en orbite : le logiciel qui relie tout, sans se mettre au milieu.

## Logo

`assets/logo.svg` (source des icônes : `npx tauri icon assets/logo.svg -o src-tauri/icons`).
Tuile arrondie au dégradé signature, moyeu et satellites blancs, orbite à 55 % d'opacité.
Taille minimale : 16 px. Ne pas déformer, ne pas recolorer la tuile hors du dégradé.
Logotype : « Periph » en couleur du texte, « Hub » au dégradé, Segoe UI Variable Display gras.

## Matière : le verre

Des panneaux translucides posés sur une lumière d'ambiance (`ui/glass.css`, chargé après `ui/style.css`).

- **Fond** : quatre lumières fixes, plus fortes à gauche. La barre de titre de Windows 11 prend la couleur du haut (`--top`).
- **Bord** : un trait clair en haut à gauche, qui s'éteint puis revient en bas à droite, comme sur une vraie tranche de verre.
- **Formes** : boutons et onglets en pilule, cartes à 22 px, barre latérale flottante à 26 px.
- **Boutons pleins** : dégradé clair de l'ambiance, texte toujours sombre (`--ink`). Un seul par écran si possible.
- **Accueil** : aurore à droite, texte à gauche sur fond calme ; chaque appareil connecté est une bulle sur l'orbite.

Le vrai flou (`backdrop-filter`) est réservé à ce qui passe au-dessus du contenu (notifications, fenêtres, bandeaux
collants) : une carte posée sur un fond déjà doux n'en a pas besoin. Aucune animation permanente au repos.

## Ambiances

Choix dans Options → Général, en sombre comme en clair. Les couleurs vivent dans `ui/glass.css`, les noms dans
`ui/js/theme.js` et `ui/js/shell.js` ; `tests/ecrans.test.mjs` vérifie les contrastes (4,5:1).

| Ambiance | Lumière | Boutons |
|---|---|---|
| Orbite (par défaut) | violet, bleu, cyan | `#cbb8ff → #8fd0ff` |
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
