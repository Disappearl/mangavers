// Проверка окна на стенде:
//   node tools/check-window.mjs <папка стенда> <папка с главой> [папка для снимков]
//   node tools/check-window.mjs <папка стенда> <папка с главой> <папка для снимков> <папка выпуска>   обновление по сети
//   то же со словом github вместо папки выпуска: настоящее обновление с GitHub, в стенде версия старше выложенной
// В стенде нужны две версии, current.txt указывает на старшую из них после первого шага. Окно открывается на скрытом столе.
import { spawn } from 'node:child_process';
import { cpSync, existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { execFileSync } from 'node:child_process';

const [home, pages, shots, release] = process.argv.slice(2);
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const PORT = 9341;
const current = join(home, 'app', 'current.txt');
const cores = () => execFileSync('powershell', ['-NoProfile', '-Command', "Get-CimInstance Win32_Process -Filter \"Name='chistovik-core.exe'\" | ForEach-Object { \"$($_.ProcessId) $($_.ExecutablePath)\" }"], { encoding: 'utf8' })
  .split(/\r?\n/).filter((l) => l.toLowerCase().includes(home.replaceAll('/', '\\').toLowerCase()));
let bad = 0;
const ok = (name, v, more = '') => (console.log(`${v ? 'да ' : 'НЕТ'} ${name} ${more}`), v || bad++);

// Вместо GitHub отдаём выпуск сами; сначала — с испорченным архивом.
let spoiled = true;
const real = release === 'github';
const github = release && !real && createServer((q, r) => {
  const b = readFileSync(join(release, q.url.slice(1)));
  if (spoiled && q.url.endsWith('.zip')) b[b.length >> 1] ^= 255;
  r.end(b);
}).listen(9342, '127.0.0.1');
const hidden = spawn('powershell', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', join(import.meta.dirname, 'run-hidden.ps1'), '-Command', `"${join(home, 'Чистовик.exe')}"`, '-WorkDir', home, '-TimeoutSec', '85'],
  { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, ...(github && { CHISTOVIK_UPDATES: 'http://127.0.0.1:9342' }) }, stdio: 'inherit' });
let ended = false;
hidden.on('exit', () => (ended = true));

async function until(f, ms = 15000) {
  const t = Date.now();
  while (Date.now() - t < ms) {
    const v = await Promise.resolve().then(f).catch(() => null);
    if (v) return v;
    await sleep(120);
  }
  return null;
}
let ws, n = 0;
const waits = new Map();
async function attach() {
  const t = await until(async () => (await (await fetch(`http://127.0.0.1:${PORT}/json`)).json()).find((x) => x.type === 'page' && x.url.includes('127.0.0.1')), 25000);
  if (!t) throw new Error('окно не появилось');
  ws = new WebSocket(t.webSocketDebuggerUrl);
  await new Promise((yes, no) => ((ws.onopen = yes), (ws.onerror = no)));
  ws.onmessage = (m) => { const d = JSON.parse(m.data); waits.get(d.id)?.(d); waits.delete(d.id); };
}
const send = (method, params = {}) => new Promise((yes) => { const id = ++n; waits.set(id, yes); ws.send(JSON.stringify({ id, method, params })); setTimeout(() => yes({}), 8000); });
const js = async (code) => (await send('Runtime.evaluate', { expression: `(async () => (${code}))()`, awaitPromise: true, returnByValue: true })).result?.result?.value;
const shot = async (name) => { const r = await send('Page.captureScreenshot'); if (r.result && shots) writeFileSync(join(shots, name), Buffer.from(r.result.data, 'base64')); };
const state = () => js("fetch('/api/state').then(r => r.json()).then(s => ({ v: s.version, id: s.chapter?.id, port: location.port, texts: s.chapter?.pages.flatMap(p => p.texts || []).length, toast: document.querySelector('#toasts').textContent }))");

/** Закрывает окно, как человек крестиком Windows. Реплики не сохранены в файл, поэтому программа сначала спросит. */
async function quit() {
  // Окно версии 0.1.0 само не спрашивает, там вопрос задаёт крестик в шапке.
  const close = () => js(process.env.CLOSE_BY === 'x' ? "(document.querySelector('#win [data-w=close]').click(), 1)" : "(window.__TAURI__.window.getCurrentWindow().close(), 1)");
  const asks = () => js("!!document.querySelector('#sure')?.open");
  await close();
  ok('перед закрытием спросила', await until(asks, 6000));
  await shot('6-sure.png');
  await sleep(5000);
  ok('ждёт ответа, а не закрывается сама', !ended && (await asks()));
  await js("([...document.querySelectorAll('#sure button')].at(-1).click(), 1)");
  await sleep(400);
  ok('«Остаться» оставляет окно', !ended && !(await asks()));
  await close();
  await until(asks, 6000);
  await js("([...document.querySelectorAll('#sure button')].at(-2).click(), 1)");
}

const T0 = Date.now();
await attach();
ok('окно открылось', true, `${Date.now() - T0} мс`);
await until(() => js("!!document.querySelector('.balloon')"));
ok('кнопки окна видны', await js("!document.querySelector('#win').hidden"));
await shot('1-start.png');
await js(`chistovik.drop([${JSON.stringify(pages)}])`);
ok('глава открылась брошенной папкой', await until(async () => (await state())?.id));
await js("(() => { document.querySelector('#edit').click(); document.querySelector('#raw').value = 'Первая реплика\\nВторая реплика'; document.querySelector('#edit').click(); return 1 })()");
await until(() => js("fetch('/api/state').then(r => r.json()).then(s => s.chapter.pages[0].detected)"));
await js("(document.querySelector('#auto-place').click(), 1)");
// Проверочные строки к странице не относятся, поэтому раскладываем по порядку: кнопкой в вопросе о моделях или в сообщении.
await until(async () => (await js("(() => { const b = [...document.querySelectorAll('#sure[open] button, #toasts button')].find((x) => x.textContent.includes('по порядку')); b?.click(); return !!b })()")) || (await state())?.texts === 2, 12000);
await until(async () => (await state())?.texts === 2);
const one = await state();
ok('реплики расставлены', one.texts === 2);
await shot('2-chapter.png');

if (release) {
  const want = real ? (await (await fetch('https://github.com/Disappearl/mangavers/releases/latest/download/update.json')).json()).version : JSON.parse(readFileSync(join(release, 'update.json'), 'utf8')).version;
  const pill = () => js("document.querySelector('#update').textContent");
  ok('кнопка обновления появилась сама', (await until(async () => (await pill()).includes(want), 12000)), await pill());
  await shot('4-pill.png');
  if (github) {
    await js("(document.querySelector('#update').click(), 1)");
    const no = await until(async () => { const s = await state(); return /целиком|изменился/.test(s?.toast) && s; }, 15000);
    ok('испорченный архив отклонён', no?.v === one.v, no?.toast);
    spoiled = false;
  }
  await until(() => js("!document.querySelector('#update').disabled"));
  const from = Date.now();
  await js("(document.querySelector('#update').click(), 1)");
  const done = await until(async () => { const s = await state(); return s?.v === want && s.id && s; }, 40000);
  ok('скачано, подпись сошлась, программа перешла', done?.id === one.id && done?.texts === 2, `${Date.now() - from} мс, стало ${done?.v}`);
  await quit();
  await until(() => ended, 12000);
  if (github) github.close();
  console.log(bad ? `Не прошло: ${bad}` : 'Всё прошло');
  process.exit(bad ? 1 : 0);
}

// Другие версии стенда: VERSIONS=0.2.0,0.1.2 — с какой начали и на какую перейти.
const versions = (process.env.VERSIONS || '0.1.0,0.1.1').split(',');
let t = Date.now();
writeFileSync(current, versions[1]);
const two = await until(async () => { const s = await state(); return s?.v === versions[1] && s.id && s; }, 20000);
ok('перешла на новую версию, не закрываясь', two, `${Date.now() - t} мс, было ${one.v}, стало ${two?.v}`);
ok('та же глава и те же реплики', two?.id === one.id && two?.texts === 2 && two?.port !== one.port);
await until(async () => (await state())?.toast.includes('Обновлено'), 3000);
ok('сообщение об обновлении', (await state())?.toast.includes('Обновлено'), (await state())?.toast);
await shot('3-updated.png');
ok('старый движок закрыт', (await until(() => cores().length === 1, 6000)), cores().join(' | '));

cpSync(join(home, 'app', versions[1], 'ui'), join(home, 'app', '0.1.9', 'ui'), { recursive: true });
writeFileSync(join(home, 'app', '0.1.9', 'chistovik-core.exe'), 'не программа');
writeFileSync(current, '0.1.9');
const three = await until(async () => { const s = await state(); return s?.toast.includes('не запустилась') && s; }, 20000);
ok('сломанное обновление не роняет программу', three?.v === versions[1] && three.id === one.id, three?.toast);
ok('current.txt вернулся', readFileSync(current, 'utf8') === versions[1]);
rmSync(join(home, 'app', '0.1.9'), { recursive: true, force: true });

// Чистим места и ждём автозаписи: сбой не должен стоить готового клина.
const look = (layer = 'clean') => js("fetch('/api/state').then((r) => r.json()).then(async (s) => { const p = s.chapter.pages[0]; const b = new Uint8Array(await (await fetch(`/api/page/0/tile?layer=LAYER&x=0&y=0&w=${p.w}&h=${Math.min(p.h, 900)}&rev=${p.rev}&c=${s.chapter.id}&z=${Math.random()}`)).arrayBuffer()); return b.reduce((a, v, i) => (a * 31 + v) % 1000003, 7) })".replace('LAYER', layer));
const raw = await look('orig');
await js("fetch('/api/state').then((r) => r.json()).then((s) => fetch('/api/page/0/clean?engine=auto&c=' + s.chapter.id, { method: 'POST', body: JSON.stringify(s.chapter.pages[0].regions.filter((r) => r.kind !== 'sfx').map((r) => r.id)) })).then((r) => r.status)");
const washed = await look();
await sleep(4500);

const pid = cores()[0]?.split(' ')[0];
t = Date.now();
if (pid) process.kill(Number(pid));
const four = await until(async () => { const s = await state(); return s?.port !== two?.port && s?.id && s; }, 20000);
ok('после сбоя движка глава на месте', four?.id === one.id && four?.texts === 2, `${Date.now() - t} мс`);
const kept = await look();
ok('и клин тоже', washed !== raw && kept === washed, `до ${raw}, клин ${washed}, после сбоя ${kept}`);

ok('кнопка «развернуть» разрешена', (await js("window.__TAURI__.window.getCurrentWindow().toggleMaximize().then(() => 'ok', (e) => String(e))")) === 'ok');
await sleep(500);
await quit();
t = Date.now();
ok('окно закрылось', await until(() => ended, 12000), `${Date.now() - t} мс`);
ok('движок закрылся', cores().length === 0);
ok('место окна запомнено', existsSync(join(home, 'data', 'window.json')) || 'развёрнутое окно место не пишет');
console.log(bad ? `Не прошло: ${bad}` : 'Всё прошло');
process.exit(bad ? 1 : 0);
