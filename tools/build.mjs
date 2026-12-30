// Сборка «Чистовика».
//   node tools/build.mjs            собрать и положить в «Программа»; открытая программа сама перейдёт на новую версию
//   node tools/build.mjs --ui       только интерфейс: открытая программа обновит страницу за секунду
//   node tools/build.mjs --release "что нового"   ещё и подписанное обновление для GitHub в dist/
//   --to <папка>                    другое место вместо «Программа»
import { execFileSync } from 'node:child_process';
import { copyFileSync, cpSync, existsSync, linkSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const after = (k) => (args.includes(k) ? args[args.indexOf(k) + 1] : undefined);
const home = resolve(after('--to') || join(root, 'Программа'));
const app = join(home, 'app');
const now = join(app, 'current.txt');
const toml = join(root, 'core', 'Cargo.toml');
const notes = after('--release');
// Выпуск увидят все: пути с именем пользователя в нём не нужны. У такой сборки своя папка, чтобы обычная не начиналась с нуля.
const target = join(root, 'target', ...(notes ? ['public'] : []));
const env = notes ? { ...process.env, CARGO_TARGET_DIR: target, CARGO_ENCODED_RUSTFLAGS: [[homedir(), '~'], [root, '.']].map(([a, b]) => `--remap-path-prefix=${a}=${b}`).join('\x1f') } : process.env;
const run = (cmd, a) => execFileSync(cmd, a, { cwd: root, env, stdio: ['ignore', 'pipe', 'inherit'], encoding: 'utf8' });

if (args.includes('--ui')) {
  const v = readFileSync(now, 'utf8').trim();
  cpSync(join(root, 'ui'), join(app, v, 'ui'), { recursive: true });
  console.log(`Интерфейс ${v} обновлён`);
  process.exit();
}

let version = readFileSync(toml, 'utf8').match(/^version = "(.+)"/m)[1];
// Занятую версию не перезаписываем: она может быть открыта прямо сейчас.
while (existsSync(join(app, version))) version = version.replace(/\d+$/, (n) => Number(n) + 1);
writeFileSync(toml, readFileSync(toml, 'utf8').replace(/^version = ".+"/m, `version = "${version}"`));
run('cargo', ['build', '--release', '-p', 'core', '-p', 'shell', '--bins']);

const built = join(target, 'release');
/** Большие неизменные файлы — жёсткой ссылкой, чтобы не держать их на диске дважды. */
const place = (from, to) => {
  if (existsSync(to) && statSync(to).size === statSync(from).size) return;
  rmSync(to, { force: true });
  try {
    linkSync(from, to);
  } catch {
    copyFileSync(from, to);
  }
};
for (const dir of ['models', 'runtime']) {
  mkdirSync(join(home, dir), { recursive: true });
  for (const f of readdirSync(join(root, dir))) if (statSync(join(root, dir, f)).isFile()) place(join(root, dir, f), join(home, dir, f));
}
const pack = (dir) => {
  mkdirSync(dir, { recursive: true });
  copyFileSync(join(built, 'chistovik-core.exe'), join(dir, 'chistovik-core.exe'));
  copyFileSync(join(built, 'chistovik.exe'), join(dir, 'shell.exe'));
  cpSync(join(root, 'ui'), join(dir, 'ui'), { recursive: true });
};
pack(join(app, version));
try {
  copyFileSync(join(built, 'chistovik.exe'), join(home, 'Чистовик.exe'));
} catch (e) {
  if (!existsSync(join(home, 'Чистовик.exe'))) throw e;
  console.log('Окно открыто: его файл заменит сам движок новой версии, новое окно будет со следующего запуска.');
}
for (const f of ['README.md', 'ЛИЦЕНЗИИ.md']) if (existsSync(join(root, f))) copyFileSync(join(root, f), join(home, f));
// Последним: это знак открытой программе, что новая версия целая.
writeFileSync(now, version);
console.log(`Готово: ${version} в ${home}`);

if (notes) {
  const name = homedir().split(/[\\/]/).pop().toLowerCase();
  if (['chistovik-core.exe', 'chistovik.exe'].some((f) => readFileSync(join(built, f), 'latin1').toLowerCase().includes(`users\\${name}`))) throw new Error('В сборке остались пути с именем пользователя, выпуск не собран.');
  const dist = join(root, 'dist', version);
  rmSync(dist, { recursive: true, force: true });
  pack(join(dist, 'files'));
  const zip = join(dist, 'chistovik-update.zip');
  // Системный tar Windows умеет zip.
  execFileSync(join(process.env.SystemRoot, 'System32', 'tar.exe'), ['-a', '-cf', zip, '-C', join(dist, 'files'), 'chistovik-core.exe', 'shell.exe', 'ui']);
  writeFileSync(join(dist, 'update.json'), run('cargo', ['run', '--release', '-q', '-p', 'core', '--example', 'key', '--', 'sign', version, zip, notes]));
  rmSync(join(dist, 'files'), { recursive: true, force: true });
  console.log(`Обновление: ${dist}\nВыложить: node tools/publish.mjs`);
}
