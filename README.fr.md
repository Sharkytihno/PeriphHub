<p align="center">
  <img src="assets/logo.svg" width="88" height="88" alt="">
</p>
<h1 align="center">PeriphHub</h1>
<p align="center"><strong>Une seule appli légère pour tous vos périphériques, au lieu d’une par marque.</strong></p>
<p align="center">
  <a href="https://github.com/Sharkytihno/PeriphHub/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/Sharkytihno/PeriphHub?color=2f6fed"></a>
  <a href="LICENSE"><img alt="GPL-3.0" src="https://img.shields.io/badge/licence-GPL--3.0-2f6fed"></a>
  <img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-2f6fed">
  <a href="https://github.com/Sharkytihno/PeriphHub/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Sharkytihno/PeriphHub/actions/workflows/ci.yml/badge.svg"></a>
</p>
<p align="center"><a href="README.md">English</a> · <strong>Français</strong></p>

<p align="center"><img src="docs/screenshots/fr-home.png" width="85%" alt="Accueil de PeriphHub"></p>
<p align="center"><sub>Captures faites avec des données d’exemple.</sub></p>

Razer Synapse, Logitech G HUB, Corsair iCUE, Armoury Crate… Chaque marque installe son logiciel, qui
démarre avec Windows et garde de la mémoire même quand vous ne changez rien. PeriphHub réunit les réglages
dans une seule appli Windows, gratuite et libre.

**[⬇ Télécharger pour Windows](https://github.com/Sharkytihno/PeriphHub/releases/latest)** · Windows 10 (2004 ou plus récent) et Windows 11 · français et anglais

## Ce qu'elle fait

- **Régler vos appareils** : DPI, fréquence, éclairage, égaliseur, batterie… pour les souris, claviers et casques.
- **Alléger votre PC** : voir la mémoire prise par les logiciels de marque, puis les empêcher de tourner en
  permanence. Rien n'est désinstallé, et un clic annule tout.
- **Voir les températures et régler les ventilateurs** (facultatif).
- **Trouver des améliorations faciles** (facultatif) : mémoire au ralenti, écran bloqué à 60 Hz, veille USB…
  chacune expliquée en une phrase et réversible.
- **Désinstaller proprement** : lancer le désinstalleur officiel, puis choisir les restes à supprimer. Tout s'annule en un clic.

| Allègement | Optimisation |
|---|---|
| ![Allègement](docs/screenshots/fr-slim.png) | ![Optimisation](docs/screenshots/fr-tune.png) |

| Vos appareils | Programmes |
|---|---|
| ![Page souris](docs/screenshots/fr-mouse.png) | ![Programmes](docs/screenshots/fr-programs.png) |

## Appareils pris en charge

| Famille | Réglages | État |
|---|---|---|
| **Toutes les souris et tous les claviers** (réglages de Windows réunis) | Vitesse du pointeur, accélération, molette, double-clic, répétition des touches | 🧪 |
| **Appareils Bluetooth** | Niveau de batterie, alerte de batterie faible | 🧪 |
| Souris CompX (Scyrox, VXE, ATK, MCHOSE, Attack Shark, VGN Dragonfly…) | DPI, fréquence jusqu'à 8 kHz, boutons, macros, veille | ✅ Scyrox V6 · 🧪 autres |
| Souris Logitech (HID++ 2.0) | DPI, fréquence, SmartShift, molette, batterie | 🧪 |
| Souris d'environ 50 marques via [OpenMouse](https://github.com/OpenMouse-Project/mouse-protocol) : Pulsar, Lamzu, WLMouse, Endgame Gear, Finalmouse, G-Wolves, VAXEE, Ninjutso, Glorious, HyperX, Corsair, SteelSeries, ASUS… | DPI, fréquence, LOD, Motion Sync, anti-rebond, veille, batterie | 🧪 |
| Souris et claviers Razer | DPI, fréquence, éclairage, batterie | 🧪 |
| Claviers VIA / Vial (Keychron, Akko, NuPhy, REKT…) | Éclairage enregistré dans le clavier ; REKT : touches, rapid trigger, macros | ✅ REKT · 🧪 autres |
| Claviers à effet Hall : Wooting (ARM), SteelSeries Apex Pro, Keychron HE, Rongyuan… | Point d'activation, rapid trigger, fréquence, luminosité | 🧪 |
| SteelSeries Apex 3 / 3 TKL, Turtle Beach Vulcan II TKL Pro | Éclairage | 🧪 |
| Razer BlackShark V2 HyperSpeed | Égaliseur, retour micro, veille, THX | ✅ |
| Razer Kraken filaires, HyperX Cloud Alpha Wireless | Éclairage ; batterie, retour micro, extinction auto | 🧪 |
| Casques SteelSeries, Corsair, HyperX, Logitech, Audeze, Sony… via [HeadsetControl](https://github.com/Sapd/HeadsetControl) | Batterie, retour micro, égaliseur, extinction auto… | 🧪 |
| Ventilateurs : puces de carte mère (ITE, Nuvoton…), cartes graphiques, portables ASUS | Automatique, vitesse fixe ou courbe selon la température | 🧪 |
| Watercoolings NZXT Kraken Z, 2023 et 2024 | Température du liquide, profils de pompe et de ventilateurs, luminosité de l'écran | 🧪 |
| RGB des cartes mères GIGABYTE | Effets, couleurs | ✅ |
| Plus de 1 000 appareils via [OpenRGB](https://openrgb.org) | Couleurs et effets | 🧪 |

✅ confirmé sur le vrai appareil · 🧪 expérimental : écrit à partir de projets libres, à confirmer.
Les autres appareils branchés sont tout de même reconnus par leur nom (plus de 1 800 modèles), et PeriphHub dit
clairement quand il ne sait pas encore les régler. Un modèle marche, ou pas ? [Dites-le-nous](https://github.com/Sharkytihno/PeriphHub/issues/new?template=retour-appareil.yml).

## Installer

1. Téléchargez `PeriphHub_x.y.z_x64-setup.exe` dans la [dernière version](https://github.com/Sharkytihno/PeriphHub/releases/latest).
2. Windows demande une autorisation d'administrateur : l'appli s'installe dans `Program Files`. Elle tourne ensuite avec des droits normaux.
3. PeriphHub propose lui-même les nouvelles versions. Chaque mise à jour est signée et vérifiée avant l'installation.

> **L'installeur n'est pas encore signé.** Windows peut afficher « Windows a protégé votre ordinateur » :
> cliquez sur **Informations complémentaires**, puis **Exécuter quand même**. Si le Contrôle intelligent des
> applications est activé, Windows 11 le bloque. Vérifier un téléchargement : [docs/SIGNATURE.md](docs/SIGNATURE.md).

## Ce qui est installé, et quand

| Vous activez | PeriphHub ajoute |
|---|---|
| Rien (par défaut) | L'appli seulement. Aucun service, aucun pilote. |
| Températures et ventilateurs | Un service Windows, qui s'arrête quand personne n'en a besoin, et le pilote signé [PawnIO](https://pawnio.eu) |
| Éclairage de la mémoire ou de la carte mère | OpenRGB en service Windows, et PawnIO |
| « Garder les réglages au démarrage » (Optimisation) | Un service Windows qui remet vos réglages, et les retire si le PC plante ; PawnIO |

Chacun demande d'abord votre autorisation et se retire dans l'appli. Désinstaller PeriphHub retire ses services.
PawnIO reste, car d'autres logiciels peuvent s'en servir : il se retire dans Paramètres ▸ Applications.

## Ce que PeriphHub ne fait jamais

- Écrire le micrologiciel (firmware) d'un appareil.
- Toucher aux anti-triche (Vanguard, FACEIT, EasyAntiCheat…) ni à la sécurité de Windows.
- Dépasser les valeurs d'usine, en tension ou en puissance.
- Surveiller votre clavier ou votre souris, ni injecter du code dans d'autres programmes.
- Envoyer quoi que ce soit sans votre accord. Ni compte, ni publicité, ni télémétrie : [confidentialité](PRIVACY.md).

## Mon appareil n'est pas reconnu

Dans PeriphHub, cliquez sur **Obtenir de l'aide** sur l'accueil. Vous voyez exactement ce qui part avant l'envoi, et
il ne faut pas de compte GitHub. Vous pouvez aussi [ouvrir un ticket](https://github.com/Sharkytihno/PeriphHub/issues/new/choose).

## Compiler et contribuer

Il faut [Rust](https://rustup.rs), Node.js 20 ou plus et Visual Studio Build Tools (C++).

```powershell
npm install
./scripts/fetch-headsetcontrol.ps1   # module casques, empreinte vérifiée
./scripts/fetch-openrgb.ps1          # éclairage, empreinte vérifiée
./scripts/fetch-sensors.ps1          # températures et ventilateurs, empreintes vérifiées
./scripts/build-tune.ps1             # module d'optimisation
npm test                             # pilotes contre des appareils simulés
npm run dev                          # lancer l'appli
```

[Contribuer](CONTRIBUTING.md) · [Nouveautés](CHANGELOG.md) · [Feuille de route](docs/ROADMAP.md) · [Sécurité](docs/SECURITE.md)

## Licence

[GPL-3.0-or-later](LICENSE). PeriphHub s'appuie sur OpenRGB, OpenRazer, Solaar, libratbag, HeadsetControl, OpenMouse,
LibreHardwareMonitor et d'autres : voir [THIRD_PARTY.md](THIRD_PARTY.md). Les marques appartiennent à leurs
propriétaires ; PeriphHub n'est affilié à aucun fabricant.
