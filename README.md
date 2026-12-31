<p align="center">
  <img src="assets/logo.svg" width="88" height="88" alt="">
</p>
<h1 align="center">PeriphHub</h1>
<p align="center"><strong>One light app for all your peripherals, instead of one per brand.</strong></p>
<p align="center">
  <a href="https://github.com/Sharkytihno/PeriphHub/releases/latest"><img alt="Latest version" src="https://img.shields.io/github/v/release/Sharkytihno/PeriphHub?color=2f6fed"></a>
  <a href="LICENSE"><img alt="GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-2f6fed"></a>
  <img alt="Windows 10 / 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-2f6fed">
  <a href="https://github.com/Sharkytihno/PeriphHub/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/Sharkytihno/PeriphHub/actions/workflows/ci.yml/badge.svg"></a>
</p>
<p align="center"><strong>English</strong> · <a href="README.fr.md">Français</a></p>

<p align="center"><img src="docs/screenshots/en-home.png" width="85%" alt="PeriphHub home page"></p>
<p align="center"><sub>Screenshots use sample data.</sub></p>

Razer Synapse, Logitech G HUB, Corsair iCUE, Armoury Crate… Each brand installs its own software, which
starts with Windows and keeps using memory even when you change nothing. PeriphHub brings the settings
together in one free, open source app for Windows.

**[⬇ Download for Windows](https://github.com/Sharkytihno/PeriphHub/releases/latest)** · Windows 10 (2004 or later) and Windows 11 · English and French

## What it does

- **Adjust your devices**: DPI, polling rate, lighting, equaliser, battery… for mice, keyboards and headsets.
- **Slim down your PC**: see how much memory brand software uses, then stop it from running all the time.
  Nothing is uninstalled, and one click undoes it.
- **See temperatures and control fans** (optional).
- **Find easy PC improvements** (optional): memory below its rated speed, display stuck at 60 Hz, USB sleep…
  each explained in one sentence and reversible.
- **Uninstall programs properly**: run the official uninstaller, then choose which leftovers to remove. Undo is one click away.

| Slimming | Optimization |
|---|---|
| ![Slimming](docs/screenshots/en-slim.png) | ![Optimization](docs/screenshots/en-tune.png) |

| Your devices | Programs |
|---|---|
| ![Mouse page](docs/screenshots/en-mouse.png) | ![Programs](docs/screenshots/en-programs.png) |

## Supported devices

| Family | Settings | Status |
|---|---|---|
| **Every mouse and keyboard** (Windows settings on one page) | Pointer speed, acceleration, wheel, double-click, key repeat | 🧪 |
| **Bluetooth devices** | Battery level, low battery alert | 🧪 |
| CompX mice (Scyrox, VXE, ATK, MCHOSE, Attack Shark, VGN Dragonfly…) | DPI, up to 8 kHz polling, buttons, macros, sleep | ✅ Scyrox V6 · 🧪 others |
| Logitech mice (HID++ 2.0) | DPI, polling rate, SmartShift, wheel, battery | 🧪 |
| Mice from ~50 brands through [OpenMouse](https://github.com/OpenMouse-Project/mouse-protocol): Pulsar, Lamzu, WLMouse, Endgame Gear, Finalmouse, G-Wolves, VAXEE, Ninjutso, Glorious, HyperX, Corsair, SteelSeries, ASUS… | DPI, polling rate, LOD, Motion Sync, debounce, sleep, battery | 🧪 |
| Razer mice and keyboards | DPI, polling rate, lighting, battery | 🧪 |
| VIA / Vial keyboards (Keychron, Akko, NuPhy, REKT…) | Lighting stored in the keyboard; REKT: keys, rapid trigger, macros | ✅ REKT · 🧪 others |
| Hall effect keyboards: Wooting (ARM), SteelSeries Apex Pro, Keychron HE, Rongyuan… | Actuation point, rapid trigger, polling rate, brightness | 🧪 |
| SteelSeries Apex 3 / 3 TKL, Turtle Beach Vulcan II TKL Pro | Lighting | 🧪 |
| Razer BlackShark V2 HyperSpeed | Equaliser, sidetone, sleep, THX | ✅ |
| Razer Kraken (wired), HyperX Cloud Alpha Wireless | Lighting; battery, sidetone, auto-off | 🧪 |
| SteelSeries, Corsair, HyperX, Logitech, Audeze, Sony… headsets through [HeadsetControl](https://github.com/Sapd/HeadsetControl) | Battery, sidetone, equaliser, auto-off… | 🧪 |
| Fans: motherboard chips (ITE, Nuvoton…), graphics cards, ASUS laptops | Automatic, fixed speed or temperature curve | 🧪 |
| NZXT Kraken Z, 2023 and 2024 coolers | Liquid temperature, pump and fan profiles, screen brightness | 🧪 |
| GIGABYTE motherboard RGB | Effects, colours | ✅ |
| 1,000+ devices through [OpenRGB](https://openrgb.org) | Colours and effects | 🧪 |

✅ confirmed on the real device · 🧪 experimental: written from open source projects, to be confirmed.
Other connected devices are still recognised by name (over 1,800 models), and PeriphHub tells you plainly
when it cannot adjust them yet. Does a model work, or not? [Tell us](https://github.com/Sharkytihno/PeriphHub/issues/new?template=retour-appareil.yml).

## Install

1. Download `PeriphHub_x.y.z_x64-setup.exe` from the [latest release](https://github.com/Sharkytihno/PeriphHub/releases/latest).
2. Windows asks for administrator permission: the app is installed in `Program Files`. It then runs with normal rights.
3. PeriphHub offers new versions itself. Each update is signed and checked before it is installed.

> **The installer is not code-signed yet.** Windows may show “Windows protected your PC”: click
> **More info**, then **Run anyway**. If Smart App Control is on, Windows 11 blocks it.
> How to check your download: [docs/SIGNATURE.md](docs/SIGNATURE.md) (French).

## What gets installed, and when

| You turn on | PeriphHub adds |
|---|---|
| Nothing (default) | The app only. No service, no driver. |
| Temperatures and fans | A Windows service that stops when nobody needs it, and the signed [PawnIO](https://pawnio.eu) driver |
| Memory or motherboard lighting | OpenRGB as a Windows service, and PawnIO |
| “Keep settings at startup” (Optimization) | A Windows service that restores your settings, and removes them if the PC crashes; PawnIO |

Each one asks for your permission first and can be removed in the app. Uninstalling PeriphHub removes its
services. PawnIO stays, because other apps may use it: remove it in Windows Settings ▸ Apps.

## What PeriphHub never does

- Flash firmware.
- Touch anti-cheat software (Vanguard, FACEIT, EasyAntiCheat…) or Windows security.
- Raise voltage or power above factory values.
- Watch your keyboard or mouse, or inject code into other programs.
- Send anything without your consent. No account, no ads, no telemetry: [privacy policy](PRIVACY.md).

## My device is not recognised

In PeriphHub, click **Get help** on the home page. You see exactly what will be sent before it leaves, and you
do not need a GitHub account. You can also [open an issue](https://github.com/Sharkytihno/PeriphHub/issues/new/choose).

## Build and contribute

Requirements: [Rust](https://rustup.rs), Node.js 20+, Visual Studio Build Tools (C++).

```powershell
npm install
./scripts/fetch-headsetcontrol.ps1   # headset module, checksum verified
./scripts/fetch-openrgb.ps1          # lighting, checksum verified
./scripts/fetch-sensors.ps1          # temperatures and fans, checksums verified
./scripts/build-tune.ps1             # optimization module
npm test                             # drivers against simulated devices
npm run dev                          # run the app
```

[Contributing](CONTRIBUTING.md) · [Changelog](CHANGELOG.md) · [Roadmap](docs/ROADMAP.md) · [Security](docs/SECURITE.md) (mostly in French, questions in English are welcome)

## License

[GPL-3.0-or-later](LICENSE). PeriphHub builds on OpenRGB, OpenRazer, Solaar, libratbag, HeadsetControl, OpenMouse,
LibreHardwareMonitor and others: see [THIRD_PARTY.md](THIRD_PARTY.md). Brand names belong to their owners;
PeriphHub is not affiliated with any manufacturer.
