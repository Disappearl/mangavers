// Выкладывает собранный выпуск на GitHub: node tools/publish.mjs
// Сначала: node tools/build.mjs --release "что нового", node tools/setup.mjs и запись изменений в git.
// Файлы выпуска едут внутри метки, поэтому основная ветка не растёт, а вход нужен только обычный, для git push.
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, rmSync } from 'node:fs';
import { join, resolve } from 'node:path';

const root = resolve(import.meta.dirname, '..');
const index = join(root, '.git', 'index-release');
const git = (a, env) => execFileSync('git', a, { cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'inherit'], env: { ...process.env, ...env } }).trim();
const stop = (text) => (console.error(text), process.exit(1));

const version = readFileSync(join(root, 'core', 'Cargo.toml'), 'utf8').match(/^version = "(.+)"/m)[1];
const files = ['Chistovik-setup.exe', 'chistovik-update.zip', 'update.json'].map((f) => [f, join(root, 'dist', version, f)]);
if (!files.every(([, f]) => existsSync(f))) stop(`Нет собранного выпуска ${version}: node tools/build.mjs --release "что нового", затем node tools/setup.mjs`);
if (git(['status', '--porcelain'])) stop('Есть незаписанные изменения, сначала запишите их в git.');
const tag = `v${version}`;
if (git(['tag', '-l', tag])) stop(`Метка ${tag} уже есть.`);

const env = { GIT_INDEX_FILE: index };
rmSync(index, { force: true });
git(['read-tree', 'HEAD'], env);
for (const [name, file] of files) git(['update-index', '--add', '--cacheinfo', `100644,${git(['hash-object', '-w', '--no-filters', file])},release/${name}`], env);
const commit = git(['commit-tree', git(['write-tree'], env), '-p', 'HEAD', '-m', `Выпуск ${version}`]);
rmSync(index, { force: true });
git(['tag', tag, commit]);
git(['push', '--atomic', 'origin', 'HEAD:main', tag]);
console.log(`Отправлено: ${tag}. GitHub соберёт страницу выпуска примерно за минуту.`);
