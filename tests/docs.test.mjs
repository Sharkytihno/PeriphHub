// Les documents publics disent la vérité : installation, services et pilote, captures présentes.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const read = p => fs.readFileSync(p, 'utf8');
const PAGES = ['README.md', 'README.fr.md', 'docs/SECURITE.md', 'site/index.html', 'site/fr/index.html'];

test('Documents : chaque service Windows installé par PeriphHub est annoncé', () => {
  const services = [['src-tauri/src/sensors.rs', 'SERVICE'], ['src-tauri/src/openrgb_service.rs', 'SERVICE'],
    ['src-tauri/crates/tune-helper/src/win/mod.rs', 'SERVICE_NAME']].map(([f, n]) => new RegExp(`const ${n}: &str = "(\\w+)"`).exec(read(f))[1]);
  assert.equal(services.length, 3);
  for (const s of services) assert.ok(read('docs/SECURITE.md').includes('`' + s + '`'), s);
  for (const p of PAGES) assert.match(read(p), /PawnIO/, p);
});

test('Documents : l’installation pour tout le PC demande une autorisation, et c’est écrit', () => {
  assert.equal(JSON.parse(read('src-tauri/tauri.conf.json')).bundle.windows.nsis.installMode, 'perMachine');
  for (const p of PAGES) {
    assert.match(read(p), /Program Files|administrat/i, p);
    assert.doesNotMatch(read(p), /ne demande pas de droits|compte seul|no admin(istrator)? rights/i, p);
  }
});

test('Documents : toutes les images et pages liées existent', () => {
  for (const p of ['README.md', 'README.fr.md']) {
    for (const m of read(p).matchAll(/(?:src="|href="|\]\()((?!https?:|#)[^")]+)/g)) assert.ok(fs.existsSync(m[1]), `${p} → ${m[1]}`);
  }
  for (const p of ['site/index.html', 'site/fr/index.html']) {
    for (const m of read(p).matchAll(/src="([^"]+)"/g)) {
      const f = path.posix.join(path.posix.dirname(p), m[1]).replace('site/img/', 'docs/screenshots/').replace('site/logo.svg', 'assets/logo.svg');
      assert.ok(fs.existsSync(f), `${p} → ${m[1]}`);
    }
  }
});
