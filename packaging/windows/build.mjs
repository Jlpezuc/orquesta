// Empaqueta Orquesta para Windows: Electron + núcleo (orquesta-core.exe) en un instalador NSIS (por usuario, sin
// administrador) y un .zip portable. Se ejecuta en Windows (o con Wine) después de `cargo build --release`:
//
//   node packaging/windows/build.mjs            # → packaging/windows/stage/dist/Orquesta-Setup-<versión>.exe
//
// Variables: ORQUESTA_CORE_EXE (ruta del binario del núcleo; por defecto target/release/orquesta.exe).
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../..');
const stage = path.join(here, 'stage');
const core = process.env.ORQUESTA_CORE_EXE || path.join(root, 'target/release/orquesta.exe');
if (!fs.existsSync(core)) throw new Error(`falta ${core}: ejecuta «cargo build --release» primero`);

const run = (cmd, args, opts = {}) => {
  console.log('>', cmd, args.join(' '));
  execFileSync(cmd, args, { stdio: 'inherit', shell: process.platform === 'win32' && /^(npm|npx)$/.test(cmd), ...opts });
};

fs.rmSync(stage, { recursive: true, force: true });
fs.mkdirSync(path.join(stage, 'build'), { recursive: true });
for (const f of ['main.js', 'preload.js']) fs.copyFileSync(path.join(root, 'electron', f), path.join(stage, f));
// versión del instalador = la del núcleo (Cargo.toml)
const version = /^version\s*=\s*"([^"]+)"/m.exec(fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8'))[1];
const pkg = JSON.parse(fs.readFileSync(path.join(here, 'package.json'), 'utf8'));
pkg.version = version;
fs.writeFileSync(path.join(stage, 'package.json'), JSON.stringify(pkg, null, 2));
fs.copyFileSync(core, path.join(stage, 'orquesta-core.exe'));
// ícono: el mismo que dibuja el núcleo
run(core, ['icon', path.join(stage, 'build', 'icon.ico')]);

run('npm', ['install', '--no-audit', '--no-fund'], { cwd: stage });
run('npx', ['electron-builder', '--win', '--x64', '--publish', 'never'], { cwd: stage, env: { ...process.env, CSC_IDENTITY_AUTO_DISCOVERY: 'false' } });
console.log('\nListo:', fs.readdirSync(path.join(stage, 'dist')).filter((f) => /\.(exe|zip)$/.test(f)).join(', '));
