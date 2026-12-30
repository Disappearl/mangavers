// Установщик одним файлом: node tools/setup.mjs → dist/<версия>/Chistovik-setup.exe (русские имена файлов GitHub в выпусках портит)
// Собирает нынешнюю версию из core/Cargo.toml отдельно от «Программа» и без путей с именем пользователя: файл пойдёт другим людям.
import { execFileSync } from 'node:child_process';
import { appendFileSync, copyFileSync, cpSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const target = join(root, 'target', 'public');
const env = { ...process.env, CARGO_TARGET_DIR: target, CARGO_ENCODED_RUSTFLAGS: [[homedir(), '~'], [root, '.']].map(([a, b]) => `--remap-path-prefix=${a}=${b}`).join('\x1f') };
execFileSync('cargo', ['build', '--release', '-p', 'core', '-p', 'shell', '-p', 'setup', '--bins'], { cwd: root, env, stdio: 'inherit' });

const version = readFileSync(join(root, 'core', 'Cargo.toml'), 'utf8').match(/^version = "(.+)"/m)[1];
const exe = (n) => join(target, 'release', `${n}.exe`);
const user = homedir().split(/[\\/]/).pop().toLowerCase();
for (const n of ['chistovik-core', 'chistovik', 'setup']) if (readFileSync(exe(n), 'latin1').toLowerCase().includes(`users\\${user}`)) throw new Error(`В ${n}.exe остались пути с именем пользователя.`);

const dist = join(root, 'dist', version);
const files = join(dist, 'setup-files');
rmSync(files, { recursive: true, force: true });
const app = join(files, 'app', version);
mkdirSync(app, { recursive: true });
mkdirSync(join(files, 'runtime'));
copyFileSync(exe('chistovik-core'), join(app, 'chistovik-core.exe'));
copyFileSync(exe('chistovik'), join(app, 'shell.exe'));
cpSync(join(root, 'ui'), join(app, 'ui'), { recursive: true });
copyFileSync(exe('chistovik'), join(files, 'Чистовик.exe'));
copyFileSync(exe('setup'), join(files, 'Удалить.exe'));
for (const f of readdirSync(join(root, 'runtime'))) copyFileSync(join(root, 'runtime', f), join(files, 'runtime', f));
for (const f of ['README.md', 'ЛИЦЕНЗИИ.md']) copyFileSync(join(root, f), join(files, f));
writeFileSync(join(files, 'app', 'current.txt'), version);

const zip = join(dist, 'setup.zip');
execFileSync(join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-a', '-cf', zip, '--options', 'zip:hdrcharset=UTF-8', '-C', files, ...readdirSync(files)]);
const out = join(dist, 'Chistovik-setup.exe');
copyFileSync(exe('setup'), out);
appendFileSync(out, readFileSync(zip));
rmSync(files, { recursive: true, force: true });
rmSync(zip);
console.log(`Готово: ${out}, ${Math.round(statSync(out).size / 1048576)} МБ`);
