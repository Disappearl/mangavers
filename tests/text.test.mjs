import test from 'node:test';
import assert from 'node:assert/strict';
import { parse, reconcile, markup, halves, glue, typerSize, pin, unpin, rowsOf, SHY } from '../ui/script.js';
import { atoms, breaks, fit, shapeOf, stretch, widthIn } from '../ui/fit.js';

const rows = (t) => t.split('\n').map((raw, i) => ({ id: `r${i}`, raw }));
const styles = [
  { id: 'say', prefixes: ['д:'] },
  { id: 'yell', prefixes: ['к:', '!:'], folder: 'loud' },
  { id: 'also', prefixes: ['к:'], folder: 'loud' },
];

test('сценарий разбирается по правилам TyperTools', () => {
  const r = parse(rows('Page 1\nд: Привет.\n## заметка\n// И тебе.\n\nк:Стой!\nПросто.\nСтраница 2\n//: Эй'), { styles, folders: [{ id: 'loud' }] });
  assert.deepEqual(r.map((x) => x.kind), ['page', 'line', 'note', 'line', 'blank', 'line', 'line', 'page', 'line']);
  assert.deepEqual(r.filter((x) => x.kind === 'line').map((x) => [x.n, x.text, x.style, x.page]), [
    [1, 'Привет.', 'say', 1],
    [2, 'И тебе.', 'say', 1],
    [3, 'Стой!', 'yell', 1],
    [4, 'Просто.', null, 1],
    [5, 'Эй', 'yell', 2],
  ]);
});

test('префикс снимается только с начала строки', () => {
  const [r] = parse(rows('д: он сказал д: и ушёл'), { styles });
  assert.equal(r.text, 'он сказал д: и ушёл');
});

test('страница — это строка целиком, а не слово в реплике', () => {
  assert.equal(parse(rows('Страница 5 вырвана!'))[0].kind, 'line');
  assert.equal(parse(rows('--- 12 стр. ---'))[0].page, 12);
});

test('правка сценария не рвёт связь реплик', () => {
  const old = rows('а\nб\nв\nг');
  const next = reconcile(old, 'а\nновая\nб\nв поправлена\nг\n\n');
  assert.deepEqual(next.map((r) => r.raw), ['а', 'новая', 'б', 'в поправлена', 'г']);
  assert.deepEqual([next[0].id, next[2].id, next[3].id, next[4].id], ['r0', 'r1', 'r2', 'r3']);
  assert.ok(!['r0', 'r1', 'r2', 'r3'].includes(next[1].id));
});

test('стиль строки важнее префикса и переживает правку сценария', () => {
  const own = rows('д: Раз\nДва\n// Три\nЧетыре');
  own[1].style = 'yell';
  own[3].style = 'нет такого';
  const say = (list) => parse(list, { styles, folders: [{ id: 'loud' }] }).map((r) => [r.text, r.style, !!r.own]);
  assert.deepEqual(say(own), [['Раз', 'say', false], ['Два', 'yell', true], ['Три', 'yell', false], ['Четыре', null, false]]);
  const next = reconcile(own, 'новая\nд: Раз\nДва!\n// Три\nЧетыре');
  assert.deepEqual(say(next).slice(0, 3), [['новая', null, false], ['Раз', 'say', false], ['Два!', 'yell', true]]);
});

test('размер и ширина букв берутся из TyperTools', () => {
  assert.deepEqual(typerSize({ size: 30, horizontalScale: 85, verticalScale: 110 }, 'pixelsUnit'), { size: 33, width: 77 });
  assert.deepEqual(typerSize({ size: 30 }, 'pixelsUnit'), { size: 30, width: 100 });
  // Пункты зависят от разрешения файла, такой размер подбираем сами.
  assert.deepEqual(typerSize({ size: 30, horizontalScale: 90 }, 'pointsUnit'), { size: 0, width: 90 });
  assert.deepEqual(typerSize({}, 'pixelsUnit'), { size: 0, width: 100 });
});

test('звёздочки дают начертание, одиночные остаются', () => {
  const { s, f } = markup('я **сам** *так* 5*3');
  assert.deepEqual([s, f], ['я сам так 5*3', [0, 0, 1, 1, 1, 0, 2, 2, 2, 0, 0, 0, 0]]);
});

test('перенос не отрывает мягкий знак и куски короче трёх букв', () => {
  for (const w of ['иномирная', 'осторожнее', 'большинство', 'подъезд', 'потрясающе', 'майонез']) {
    for (const k of breaks(w)) {
      assert.ok(k >= 3 && w.length - k >= 3, w);
      assert.ok(!/^[ьъй]/.test(w.slice(k)), `${w.slice(0, k)}-${w.slice(k)}`);
      assert.ok(/[аеёиоуыэюя]/.test(w.slice(0, k)) && /[аеёиоуыэюя]/.test(w.slice(k)));
    }
  }
  assert.ok(breaks('иномирная').length > 1);
  for (const w of ['ещё', 'похуже', 'зелень']) assert.deepEqual(breaks(w), [], w);
  const at = (w) => breaks(w).map((k) => `${w.slice(0, k)}-${w.slice(k)}`);
  for (const good of ['импорт-ный', 'сес-тра', 'сей-час', 'заце-пило', 'сердеч-ный', 'позд-ний', 'рас-плата', 'быс-трее', 'верх-ний']) assert.ok(at(good.replace('-', '')).includes(good), good);
  assert.ok(!at('импортный').includes('импор-тный'));
});

const lay = (s, box, opt = {}) => {
  const A = atoms(s, (a, b) => (b - a) * 0.55, opt.soft || 0);
  const r = fit(A, { wide: (a, b) => widthIn(box, a, b), height: box.h, cap: 0.7, lead: 1, space: 0.3, hyphen: 0.3, round: !box.shape, ...opt });
  let i = 0;
  return { ...r, text: r.ends.map((e) => { const a = A[i].from; i = e + 1; return s.slice(a, A[e].to) + (A[e].after === 'soft' ? '-' : ''); }) };
};

test('в овале крайние строки не длиннее средних', () => {
  const oval = Array.from({ length: 32 }, (_, i) => { const t = (i + 0.5) / 16 - 1; const v = Math.sqrt(1 - t * t); return [-v, v]; });
  const r = lay('Мы в иномирной зоне. Здесь опасно громко говорить.', { w: 200, h: 200, shape: oval }, { max: 60 });
  const len = r.text.map((t) => t.length);
  assert.ok(r.text.length >= 4 && !r.over);
  // Буква туда-сюда глазу не видна.
  assert.ok(Math.max(...len.slice(1, -1)) + 1 >= Math.max(len[0], len.at(-1)), r.text.join('|'));
  assert.equal(r.text.join(' '), 'Мы в иномирной зоне. Здесь опасно громко говорить.');
});

test('короткая реплика не раздувается больше предела, длинная ужимается', () => {
  const box = { w: 160, h: 90, shape: null };
  assert.equal(lay('Тсс!', box, { max: 24 }).size, 24);
  const long = lay('Извините! Я буду осторожнее, обещаю, больше никогда так не сделаю, честное слово!', box, { max: 24 });
  assert.ok(long.size < 24 && long.size > 8 && !long.over);
});

test('реплика сразу встаёт ровной формой', () => {
  const box = (w, h) => ({ w, h, shape: null });
  const form = (s, b, opt) => lay(s, b, { max: 34, soft: 1, ...opt }).text.join('|');
  // Без столбика по слову, без висячих «я», «и», «не» и без переноса, когда слово и так влезает.
  assert.equal(form('Сейчас у нас проблема похуже.', box(240, 220)), 'Сейчас у нас|проблема|похуже.');
  assert.equal(form('Вот и меня зацепило.', box(200, 140)), 'Вот и меня|зацепило.');
  assert.equal(form('Прости. Я не хотел.', box(230, 200)), 'Прости.|Я не хотел.');
  assert.equal(form('Они идут сюда... Их много.', box(210, 260)), 'Они идут|сюда...|Их много.');
  assert.equal(form('Ну и что?', box(200, 300)), 'Ну и что?');
  // «кто-то» и «всё-таки» не рвутся на огрызок.
  assert.ok(!/-\|то/.test(form('Там точно кто-то есть', box(150, 260))));
  // Чем меньше переносов разрешено, тем меньше их и есть.
  for (const soft of [0, 1, 2]) assert.ok((form('Удивительно осторожное предупреждение', box(90, 260), { soft }).match(/-/g) || []).length <= soft);
});

test('буквы не меняются от того, что их нынешний размер стал пределом', () => {
  // Так бывает, когда рамку взяли за край и вернули обратно.
  for (const s of ['Сейчас у нас проблема похуже.', 'Да ладно, расслабься, всё будет хорошо, я же обещал.', 'Я же просил тебя не вмешиваться в это дело!']) {
    const box = { w: 150, h: 260, shape: null };
    const a = lay(s, box, { max: 34, soft: 1 });
    const b = lay(s, box, { max: a.size, soft: 1 });
    assert.deepEqual([b.size, b.text], [a.size, a.text]);
  }
});

test('перенос даёт больший кегль в узком бабле', () => {
  const box = { w: 80, h: 220, shape: null };
  const a = lay('Осторожнее, предупреждение!', box, { max: 40 });
  const b = lay('Осторожнее, предупреждение!', box, { max: 40, soft: 2 });
  assert.ok(b.size > a.size * 1.15, `${a.size} ${b.size}`);
  assert.ok(b.text.some((t) => t.endsWith('-')));
});

test('число строк, свои переносы и слишком большой кегль', () => {
  const box = { w: 300, h: 200, shape: null };
  assert.equal(lay('раз два три четыре пять', box, { lines: 3 }).text.length, 3);
  assert.deepEqual(lay('раз два\nтри', box).text, ['раз два', 'три']);
  assert.equal(lay('раз два три', { w: 40, h: 20, shape: null }, { size: 50 }).over, true);
});

test('хвостик бабла не считается местом для текста', () => {
  const spans = [...Array(20).fill([10, 110]), ...Array(20).fill([50, 60])];
  const s = shapeOf({ kind: 'bubble', text: [30, 20, 90, 80], area: [0, 0, 120, 160], top: 0, step: 4, spans });
  assert.equal(Math.round(s.y), 40);
  assert.equal(Math.round(s.x), 60);
  assert.ok(s.w <= 100 && s.h <= 80);
});

test('белое поле страницы над баблом не считается баблом', () => {
  const spans = [...Array(4).fill([0, 200]), [100, 100], ...Array(30).fill([40, 160]), [100, 100], ...Array(4).fill([0, 200])];
  const s = shapeOf({ kind: 'bubble', text: [70, 40, 130, 120], area: [0, 0, 200, 160], top: 0, step: 4, spans });
  assert.ok(s.h > 100 && s.h < 122 && s.w <= 120, JSON.stringify([s.x, s.y, s.w, s.h]));
});

test('тире не начинает строку', () => {
  const cut = (t) => atoms(t, (a, b) => b - a, false).map((a) => t.slice(a.from, a.to));
  assert.deepEqual(cut('Кто может — собирайте раненых'), ['Кто', 'может —', 'собирайте', 'раненых']);
  assert.deepEqual(cut('— Привет.\n– Да - нет'), ['— Привет.', '– Да -', 'нет']);
});

test('реплика на два бабла делится, а кусок без места остаётся с соседом', () => {
  assert.deepEqual(halves('Как только он будет у меня, / Никто мне не указ!'), ['Как только он будет у меня,', 'Никто мне не указ!']);
  assert.deepEqual(halves('24/7 и/или так'), ['24/7 и/или так']);
  const [a, b, c] = ['a', 'b', 'c'];
  const bits = [{ row: a, text: '1' }, { row: a, text: '2' }, { row: b, text: '3' }, { row: b, text: '4' }, { row: c, text: '5' }];
  assert.deepEqual(glue(bits, new Map([[0, 'x'], [1, 'y'], [3, 'z']])), [
    { row: a, text: '1', spot: 'x' }, { row: a, text: '2', spot: 'y' }, { row: b, text: '3 4', spot: 'z' },
  ]);
  assert.deepEqual(glue(bits.slice(0, 2), new Map([[0, 'x']])), [{ row: a, text: '1 2', spot: 'x' }]);
});

test('строки закрепляются такими, какими видны, и отпускаются обратно', () => {
  const text = 'Я **не** вернулась кто-то *тут*';
  const box = { w: 5, h: 30 };
  const { s } = markup(text);
  const A = atoms(s, (a, b) => (b - a) * 0.55, 3);
  // Каждый кусок своей строкой: пробел, перенос слова и собственный дефис.
  const all = pin(text, A.map((a) => ({ from: a.from, to: a.to, soft: a.after === 'soft' })));
  assert.equal(all, `Я \n**не** \nвер${SHY}\nну${SHY}\nлась \nкто-\nто \n*тут*`);
  assert.equal(unpin(all), text);
  assert.equal(rowsOf(`${all}\n\n`), 8);
  // Пустая строка посередине остаётся строкой, хвост из пустых — нет.
  assert.deepEqual([lay('Так\n\nвот\n\n', { ...box, w: 100 }).text, rowsOf('Так\n\nвот\n\n')], [['Так', '', 'вот'], 3]);
  // Разбил на три строки — их и будет три, даже если просили одну.
  assert.equal(lay('Так\nкорабль\nПьеру', { ...box, w: 100 }, { lines: 1 }).ends.length, 3);
});

test('рамка тянется за край, с Shift, с Alt и с обеими', () => {
  const box = { w: 100, h: 200 };
  const pull = (side, q, keep, mid) => {
    const { w, h, mx, my, least, most } = stretch(box, side, q, keep, mid);
    // До тысячных; + 0 убирает минус ноль.
    return [w, h, mx, my, least, most].map((v) => Math.round(v * 1000) / 1000 + 0);
  };
  // Правый край внутрь на 20: левый стоит, середина уходит влево, буквы меньше.
  assert.deepEqual(pull('e', [30, 0]), [80, 200, -10, 0, 0.8, 0.8]);
  // Левый край внутрь — зеркально.
  assert.deepEqual(pull('w', [-30, 0]), [80, 200, 10, 0, 0.8, 0.8]);
  // Shift: вторая сторона идёт следом. Alt: середина на месте, край уходит с двух сторон.
  assert.deepEqual(pull('e', [30, 0], true), [80, 160, -10, 0, 0.8, 0.8]);
  assert.deepEqual(pull('e', [30, 0], false, true), [60, 200, 0, 0, 0.6, 0.6]);
  assert.deepEqual(pull('se', [25, 50], true, true), [50, 100, 0, 0, 0.5, 0.5]);
  // Растянули одну сторону: свой размер букв прежний, подобранный может подрасти.
  assert.deepEqual(pull('s', [0, 200]), [100, 300, 0, 50, 1, 1.225]);
  // Край не выворачивается наизнанку.
  assert.deepEqual(pull('e', [-400, 0]).slice(0, 2), [14, 200]);
  assert.deepEqual(pull('nw', [400, 400], true).slice(0, 2), [14, 28]);
});
