// Панели: сценарий, стили, вид текста, параметры инструмента, лента страниц.

import { $, h, icon, S, api, toast, tried, clamp, texts, selected, styleOf, lookOf, fitOf, page, sorted, freeKey, hotKey, hotOf, keyText, withKey, saveSettings, saveTexts, reread, curRow, plural } from './state.js';
import { LOOK, WARPS, allFonts, autoMax, face, findFont } from './draw.js';
import { redraw, scene, forgetTexts } from './view.js';
import { newId, typerSize } from './script.js';
import { ACTIONS, bind, comboOf, keyName, keysOf, resetKeys, unbind } from './keys.js';
import * as W from './work.js';

// ---------- всплывающее окно ----------

const pop = $('#pop');
let popFrom = null;
export function closePop() {
  pop.hidden = true;
  pop.replaceChildren();
  popFrom = null;
}
/** Открывает содержимое у кнопки; at — элемент или точка {x, y}. */
export function openPop(at, ...kids) {
  if (popFrom && popFrom === at) return closePop();
  closePop();
  popFrom = at;
  pop.append(...kids.flat().filter(Boolean));
  pop.hidden = false;
  const r = at instanceof Element ? at.getBoundingClientRect() : { left: at.x, right: at.x, top: at.y, bottom: at.y };
  const [w, q] = [pop.offsetWidth, pop.offsetHeight];
  const below = r.bottom + 6 + q <= innerHeight - 8;
  pop.style.left = `${clamp(r.left, 8, innerWidth - w - 8)}px`;
  pop.style.top = `${clamp(below ? r.bottom + 6 : r.top - q - 6, 8, Math.max(8, innerHeight - q - 8))}px`;
}
addEventListener('pointerdown', (e) => {
  if (!pop.hidden && !pop.contains(e.target) && !(popFrom instanceof Element && popFrom.contains(e.target))) closePop();
}, true);

export const item = (text, act, { ico, note, on, cls = '' } = {}) =>
  h(`button.item${on ? '.on' : ''}${cls}`, { onclick: () => (closePop(), act()) }, ico && icon(ico), h('span', text), note && h('small', note));

// ---------- кирпичики ----------

const syncs = { look: [], opts: [] };
const paintRange = (e) => e.style.setProperty('--p', `${((e.value - e.min) / (e.max - e.min)) * 100}%`);

function slider(group, { label, min, max, step = 1, get, set, show = (v) => v, num = true, title }) {
  const e = h('input', { type: 'range', min, max, step, title, 'aria-label': label });
  const out = num ? h('input.num', { 'aria-label': `${label}, число`, inputMode: 'decimal' }) : h('output');
  const sync = () => {
    const v = get();
    if (document.activeElement !== e || !e.matches(':active')) e.value = v;
    paintRange(e);
    if (num && document.activeElement !== out) out.value = show(v);
    else if (!num) out.textContent = show(v);
  };
  e.oninput = () => (set(Number(e.value)), sync());
  if (num) {
    const take = () => {
      const v = Number(out.value.replace(',', '.').replace(/[^\d.\-]/g, ''));
      if (out.value.trim() && Number.isFinite(v)) set(clamp(v, min, Math.max(max, max * 4)));
    };
    out.onchange = () => (take(), sync());
    out.onkeydown = (q) => {
      if (q.key === 'Enter') out.blur();
      if (q.key === 'ArrowUp' || q.key === 'ArrowDown') {
        q.preventDefault();
        set(clamp(Math.round((get() + (q.key === 'ArrowUp' ? step : -step)) * 100) / 100, min, max * 4));
        out.value = show(get());
      }
    };
  }
  syncs[group].push(sync);
  return [label, e, out];
}

const look = () => {
  const t = selected()[0];
  return t ? lookOf(t) : { ...LOOK, ...styleOf(S.style).look };
};
function setLook(k, v) {
  W.setLook(k, v);
  if (!selected().length) {
    saveSettings();
    if (k === 'font' || k === 'bold' || k === 'italic' || k === 'caps') paint('styles', 'rows');
  }
  redraw();
  sync('look');
}
const sync = (g) => syncs[g].forEach((f) => f());

const lookRange = (label, k, min, max, step, extra = {}) =>
  h('div.f', slider('look', { label, min, max, step, get: () => look()[k], set: (v) => setLook(k, v), ...extra }));

function check(label, k, title) {
  const e = h('input', { type: 'checkbox', onchange: () => setLook(k, e.checked) });
  syncs.look.push(() => (e.checked = !!look()[k]));
  return h('label.check', { title }, e, label);
}
function toggle(content, k, title) {
  const e = h('button.icon.small', { title, onclick: () => setLook(k, !look()[k]) }, content);
  syncs.look.push(() => (e.classList.toggle('on', !!look()[k]), e.setAttribute('aria-pressed', !!look()[k])));
  return e;
}
function color(label, k, swatches = false) {
  const well = h('input', { type: 'color', 'aria-label': label, oninput: () => setLook(k, well.value) });
  const own = h('label.color', { title: 'Выбрать цвет' }, well);
  const marks = swatches ? S.settings.swatches.map((c) => h('button.color', { title: c, style: { background: c }, onclick: () => setLook(k, c) })) : [];
  syncs.look.push(() => {
    const v = look()[k];
    well.value = v;
    own.style.background = v;
    marks.forEach((m, i) => m.classList.toggle('on', S.settings.swatches[i] === v));
    own.classList.toggle('on', swatches && !S.settings.swatches.includes(v));
  });
  return h('div.f.wide', label, h('div.pair', ...marks, own));
}

// ---------- выбор шрифта ----------

export function pickFont(at, now, take) {
  let all = false;
  const q = h('input.txt', { placeholder: 'Найти шрифт', oninput: () => fill() });
  const list = h('div.fonts', { role: 'listbox' });
  const more = h('label.check', h('input', { type: 'checkbox', onchange: (e) => ((all = e.target.checked), fill()) }), 'Показать шрифты без русских букв');
  const seen = new IntersectionObserver((es) => es.forEach((e) => {
    if (!e.isIntersecting) return;
    seen.unobserve(e.target);
    $('span', e.target).style.fontFamily = face(e.target.dataset.f).css;
  }), { root: list });
  const recent = (S.settings.recentFonts || []).filter(findFont);
  function fill() {
    const s = q.value.trim().toLowerCase();
    const fit = allFonts().filter((f) => (all || f.cyrillic) && f.name.toLowerCase().includes(s));
    const rows = s ? fit : [...recent.map(findFont), ...fit.filter((f) => !recent.includes(f.name))];
    list.replaceChildren(...rows.slice(0, 400).map((f) => {
      const e = item(f.name, () => {
        S.settings.recentFonts = [f.name, ...recent.filter((n) => n !== f.name)].slice(0, 6);
        saveSettings();
        take(f.name);
      }, { on: f.name === now });
      e.dataset.f = f.name;
      seen.observe(e);
      return e;
    }));
    if (!rows.length) list.append(h('p', { style: { padding: '14px 10px' } }, 'Такого шрифта в Windows нет. Установите его и перезапустите программу.'));
  }
  openPop(at, h('div', { style: { padding: '6px 6px 0' } }, q, h('div', { style: { padding: '8px 2px 0' } }, more)), list);
  fill();
  q.focus();
}

// ---------- вид текста ----------

const blocks = {
  style: ['Стиль', () => [
    fontRow(),
    h('div.f', slider('look', {
      label: 'Размер', min: 0, max: 120, get: () => look().size, set: (v) => setLook('size', v), show: (v) => Math.round(v) || 'Авто',
      title: '0 — размер подбирается под бабл',
    })),
    lookRange('Ширина букв', 'width', 50, 150, 1, { show: (v) => `${v}%`, title: 'Меньше 100 — буквы у́же, как в фотошопе' }),
    h('div.tight', { style: { 'justify-content': 'space-between' } },
      h('div.seg', ...[['left', 'По левому краю'], ['center', 'По центру'], ['right', 'По правому краю']].map(([k, t]) => {
        const b = h('button', { title: t, onclick: () => setLook('align', k) }, icon(k));
        syncs.look.push(() => b.classList.toggle('on', look().align === k));
        return b;
      })),
      h('div.pair', { style: { gap: '3px' } }, toggle(h('b', 'Ж'), 'bold', 'Жирный'), toggle(h('i', 'К'), 'italic', 'Курсив'), toggle('АА', 'caps', 'Все прописные'))),
    lookRange('Межстрочный', 'lead', 0.6, 2, 0.02, { show: (v) => v.toFixed(2) }),
    lookRange('Межбуквенный', 'track', -12, 30, 0.5),
    check('Автоформа', 'shape', 'Строки повторяют форму бабла'),
    check('Висячая пунктуация', 'hang', 'Точки и кавычки не сбивают строку с середины'),
    warpRow(),
    lookRange('Сила', 'warpK', -100, 100, 1),
  ]],
  colors: ['Цвета', () => [
    color('Цвет', 'color', true),
    lookRange('Непрозр.', 'alpha', 0, 100, 1),
    check('Градиент', 'grad'),
    color('Второй цвет', 'color2'),
    lookRange('Угол', 'gradA', 0, 360, 5),
  ], (l) => l.grad || l.alpha < 100],
  stroke: ['Обводка', () => [
    lookRange('Толщина', 'stroke', 0, 30, 0.5), color('Цвет', 'strokeC', true),
    lookRange('Вторая', 'stroke2', 0, 30, 0.5), color('Её цвет', 'stroke2C', true),
  ], (l) => l.stroke > 0 || l.stroke2 > 0],
  shadow: ['Тень', () => [
    check('Включить тень', 'shadow'),
    lookRange('Вправо', 'shX', -40, 40, 1), lookRange('Вниз', 'shY', -40, 40, 1),
    lookRange('Размытие', 'shB', 0, 60, 1), lookRange('Непрозр.', 'shA', 0, 100, 1), color('Цвет', 'shC'),
  ], (l) => l.shadow],
  glow: ['Свечение', () => [
    lookRange('Размер', 'glow', 0, 60, 1), lookRange('Непрозр.', 'glowA', 0, 100, 1), color('Цвет', 'glowC'),
  ], (l) => l.glow > 0],
  filters: ['Фильтры', () => [
    lookRange('Размытие', 'blur', 0, 20, 0.2), lookRange('Движение', 'motion', 0, 80, 1), lookRange('Угол', 'motionA', 0, 180, 5),
  ], (l) => l.blur > 0 || l.motion > 0],
};

function fontRow() {
  const name = h('span');
  const b = h('button.fontpick', { title: 'Шрифт', onclick: () => pickFont(b, look().font, (f) => setLook('font', f)) }, name, icon('down'));
  syncs.look.push(() => {
    const f = look().font;
    name.textContent = findFont(f) ? f : `${f || 'Шрифт'} — не установлен`;
    name.style.fontFamily = face(f).css;
  });
  return b;
}
function warpRow() {
  const name = h('span');
  const b = h('button.pick', { onclick: () => openPop(b, ...Object.entries(WARPS).map(([k, t]) => item(t, () => setLook('warp', k), { on: look().warp === k }))) }, name, icon('down'));
  syncs.look.push(() => (name.textContent = WARPS[look().warp]));
  return h('div.f.wide', 'Деформация', b);
}

let builtFor = null;
function paintLook() {
  const box = $('#right');
  if (!builtFor) {
    syncs.look = [];
    builtFor = h('div');
    const open = S.settings.open;
    for (const [k, [title, body, used]] of Object.entries(blocks)) {
      const e = h(`section.block${open.includes(k) ? '.open' : ''}`,
        h('button', { onclick: () => {
          const on = e.classList.toggle('open');
          S.settings.open = on ? [...S.settings.open, k] : S.settings.open.filter((x) => x !== k);
          saveSettings();
        } }, h('span', title), icon('down')),
        h('div.body', body()));
      if (used) syncs.look.push(() => e.classList.toggle('used', !!used(look())));
      builtFor.append(e);
    }
    box.replaceChildren(h('div.who'), builtFor);
  }
  const list = selected();
  const who = $('.who', box);
  const key = list.map((t) => t.id).join();
  const t = list[0];
  const area = $('textarea', who);
  if (who.dataset.key === key && area === document.activeElement) {
    sync('look');
    return;
  }
  who.dataset.key = key;
  if (!t) {
    const s = styleOf(S.style);
    who.replaceChildren(h('h2', `Стиль «${s.name}»`), h('p', 'Правки меняют все реплики этого стиля.'));
  } else {
    const own = list.some((x) => Object.keys(x.look).length);
    const s = S.settings.styles.find((x) => x.id === t.style);
    who.replaceChildren(...[
      h('h2', list.length > 1 ? `Выделено: ${plural(list.length, 'реплика', 'реплики', 'реплик')}` : 'Реплика'),
      h('p', s ? `Стиль «${s.name}»${own ? ', изменён для этой реплики' : ''}` : 'Стиль удалён, вид сохранён'),
      list.length === 1 && h('textarea', { value: t.text, spellcheck: true, title: '**жирный**, *курсив*, Enter — своя строка', oninput: (e) => W.editText(e.target.value) }),
      own && s && h('div.tight',
        h('button.btn', { title: `Все реплики «${s.name}» станут такими`, onclick: () => (W.lookToStyle(t), saveSettings(), paint('look', 'styles', 'rows'), redraw()) }, 'Записать в стиль'),
        h('button.btn.quiet', { onclick: () => (W.change(() => list.forEach((x) => (x.look = {}))), paint('look'), redraw()) }, 'Как в стиле')),
    ].filter(Boolean));
  }
  sync('look');
}

// ---------- клавиши ----------

/** Клавиша действия или стиля: щёлкнули и нажали новую, Esc оставляет прежнюю, крестик убирает. */
function keyBox(name, to) {
  const now = () => (typeof to === 'string' ? keysOf(S.settings, to) : [to[hotKey()]].filter(Boolean));
  const b = h('button.key', { title: 'Щёлкните и нажмите новую клавишу', 'aria-label': `Клавиша: ${name}` });
  const off = h('button.icon.small', { title: 'Убрать клавишу', onclick: () => (unbind(S.settings, to, hotKey()), keysChanged()) }, icon('close'));
  const box = h('span.keybox', b, off);
  box.show = () => {
    b.classList.remove('on');
    b.textContent = now().map(keyName).join(', ') || 'Нет';
    off.style.visibility = now().length ? '' : 'hidden';
  };
  b.onclick = () => {
    b.classList.add('on');
    b.textContent = 'Нажмите клавишу';
    b.focus();
  };
  b.onblur = box.show;
  b.onkeydown = (e) => {
    if (!b.classList.contains('on')) return;
    e.preventDefault();
    e.stopPropagation();
    const c = comboOf(e);
    if (!c) return;
    if (/^(Shift\+)?(Arrow|Enter$|NumpadEnter$|Tab$)/.test(c)) return toast('Стрелки двигают текст, а Enter и Tab нужны кнопкам: занять их нельзя. Нажмите другую клавишу');
    if (c !== 'Escape') {
      const was = bind(S.settings, c, to, hotKey());
      if (was) toast(`Клавиша ${keyName(c)} была у «${was}», теперь у «${name}»`);
      keysChanged();
    }
    b.blur();
  };
  box.show();
  return box;
}
function keysChanged() {
  saveSettings();
  pop.querySelectorAll('.keybox').forEach((b) => b.show());
  paint('styles', 'rows', 'tools', 'opts', 'hint');
}
export function keysMenu(at) {
  const g = S.settings;
  const dir = g.folders.find((f) => f.id === g.folder);
  const row = (name, to) => h('div.keyrow', h('span', name), keyBox(name, to));
  openPop(at, h('div.form', h('h2', 'Клавиши'), h('p', 'Щёлкните по клавише и нажмите новую.'),
    h('div', ...Object.entries(ACTIONS).map(([id, [name]]) => row(name, id))),
    h('button.btn.quiet', { onclick: () => (resetKeys(g), keysChanged()) }, 'Вернуть обычные'),
    h('h2', dir ? `Стили папки «${dir.name}»` : 'Стили'),
    h('div', ...sorted().filter((s) => !dir || s.folder === dir.id).map((s) => row(s.name, s)))));
}

// ---------- стили ----------

function paintStyles() {
  const g = S.settings;
  const dir = g.folders.find((f) => f.id === S.settings.folder);
  $('#style-folder').replaceChildren(dir ? dir.name : 'Все', icon('down'));
  const all = sorted();
  const list = $('#style-list');
  const top = list.scrollTop;
  const make = (s) => {
    const l = { ...LOOK, ...s.look };
    const name = h('b', { style: { 'font-family': `${face(l.font).css}, var(--ui)`, 'font-weight': l.bold ? 700 : 400, 'font-style': l.italic ? 'italic' : 'normal', 'text-transform': l.caps ? 'uppercase' : 'none' } }, s.name);
    const e = h(`div.style${s.id === S.style ? '.on' : ''}`, {
      role: 'option', tabIndex: 0, 'aria-selected': s.id === S.style,
      onclick: () => W.setStyle(s.id), ondblclick: () => editStyle(e, s),
      onkeydown: (q) => q.key === 'Enter' && W.setStyle(s.id),
    }, name, s.prefixes[0] && h('em', { style: { '--c': s.tint }, title: 'Префикс в сценарии' }, s.prefixes[0]), hotOf(s) && h('kbd', keyName(hotOf(s))),
      h('button.icon.small', { title: 'Имя, шрифт, клавиша, префиксы', onclick: (q) => (q.stopPropagation(), editStyle(q.currentTarget, s)) }, icon('pen')));
    return e;
  };
  const out = [];
  const loose = all.filter((s) => !g.folders.some((f) => f.id === s.folder));
  if (dir) out.push(...all.filter((s) => s.folder === dir.id).map(make));
  else {
    out.push(...loose.map(make));
    for (const f of g.folders) out.push(h('div.dir', f.name), ...all.filter((s) => s.folder === f.id).map(make));
  }
  list.replaceChildren(...out);
  list.scrollTop = top;
}

function styleSaved() {
  saveSettings();
  reread();
  paint('styles', 'rows', 'look', 'hint');
  redraw();
}
function editStyle(at, s) {
  const g = S.settings;
  const r = at instanceof Element ? at.getBoundingClientRect() : null;
  const spot = r ? { x: r.left, y: r.bottom } : at;
  const font = h('button.fontpick', { title: 'Шрифт', onclick: () => {
    closePop();
    pickFont(spot, s.look.font, (f) => ((s.look.font = f), styleSaved(), editStyle(spot, s)));
  } }, h('span', { style: { 'font-family': face(s.look.font).css } }, s.look.font || 'Шрифт'), icon('down'));
  const size = h('input.num', { value: s.look.size || '', placeholder: 'Авто', inputMode: 'numeric', 'aria-label': 'Размер', title: 'Пусто — размер подбирается под бабл', oninput: () => {
    s.look.size = clamp(Math.round(Number(size.value.replace(',', '.'))) || 0, 0, 480);
    styleSaved();
  } });
  const key = keyBox(s.name, s);
  const name = h('input.txt', { value: s.name, 'aria-label': 'Имя стиля', oninput: () => ((s.name = name.value.trim() || 'Без имени'), styleSaved()) });
  const pre = h('textarea.txt', { value: s.prefixes.join('\n'), 'aria-label': 'Префиксы', oninput: () => ((s.prefixes = pre.value.split(/[\n;]/).map((x) => x.trim()).filter(Boolean)), styleSaved()) });
  const dir = h('button.pick', { onclick: () => {
    const next = [null, ...g.folders];
    s.folder = next[(next.findIndex((f) => (f?.id || '') === (s.folder || '')) + 1) % next.length]?.id || '';
    s.hotIn = undefined;
    if (s.folder) s.hotIn = freeKey(g, s.folder);
    key.show();
    dirName();
    styleSaved();
  } });
  const dirName = () => dir.replaceChildren(h('span', g.folders.find((f) => f.id === s.folder)?.name || 'Без папки'), icon('down'));
  dirName();
  const tint = h('input', { type: 'color', value: s.tint, oninput: () => ((s.tint = tint.value), (well.style.background = tint.value), styleSaved()) });
  const well = h('label.color', { style: { background: s.tint } }, tint);
  const main = h('input', { type: 'checkbox', checked: g.main === s.id, onchange: () => ((g.main = main.checked ? s.id : g.styles[0].id), styleSaved()) });
  openPop(at, h('div.form', name,
    h('div.f.wide', 'Шрифт', font), h('div.f.wide', 'Размер', size),
    h('div.f.wide', 'Клавиша', key),
    h('p', `Клавиша ставит этот стиль строке или выделенной реплике.${S.settings.folder ? ' Работает, пока открыта эта папка.' : ''}`),
    h('p', 'Префиксы: с чего начинается строка сценария, чтобы реплика взяла этот стиль. По одному на строку.'), pre,
    h('div.f.wide', 'Метка', well), h('div.f.wide', 'Папка', dir),
    h('label.check', main, 'Для реплик без префикса'),
    h('div.tight',
      h('button.btn.quiet', { onclick: () => (closePop(), addStyle(s)) }, 'Сделать копию'),
      h('button.btn.quiet.danger', { disabled: g.styles.length < 2, onclick: () => (closePop(), dropStyle(s)) }, 'Удалить'))));
  name.focus();
}
function addStyle(from) {
  const folder = S.settings.folder || from.folder;
  const s = { ...structuredClone(from), id: newId(), name: `${from.name} 2`, prefixes: [], folder, hot: freeKey(), hotIn: folder ? freeKey(S.settings, folder) : undefined };
  S.settings.styles.splice(S.settings.styles.indexOf(from) + 1, 0, s);
  // Строку и выделенную реплику не трогаем: новый стиль ещё не настроен.
  S.style = s.id;
  styleSaved();
  requestAnimationFrame(() => editStyle($('#style-list .on') || $('#style-add'), s));
}
function dropStyle(s) {
  const g = S.settings;
  const at = g.styles.indexOf(s);
  // Реплики этого стиля сохраняют вид.
  S.pages.forEach((p, i) => {
    const own = (p.texts || []).filter((t) => t.style === s.id);
    own.forEach((t) => (t.snap = { ...s.look }));
    if (own.length) saveTexts(i);
  });
  g.styles.splice(at, 1);
  if (g.main === s.id) g.main = g.styles[0].id;
  if (S.style === s.id) S.style = g.main;
  styleSaved();
  toast(`Стиль «${s.name}» удалён`, { act: ['Вернуть', () => (g.styles.splice(at, 0, s), styleSaved())], ms: 7000 });
}

const ask = (title, value, take) => (at) => {
  const e = h('input.txt', { value, onkeydown: (q) => q.key === 'Enter' && ok() });
  const ok = () => {
    const v = e.value.trim();
    closePop();
    if (v) take(v);
  };
  openPop(at, h('div.form', h('h2', title), e, h('button.btn', { onclick: ok }, 'Готово')));
  e.select();
};

$('#style-folder').onclick = (e) => openPop(e.currentTarget,
  item('Все', () => ((S.settings.folder = ''), styleSaved()), { on: !S.settings.folder }),
  ...S.settings.folders.map((f) => item(f.name, () => ((S.settings.folder = f.id), styleSaved()), { on: S.settings.folder === f.id, ico: 'folder' })));
$('#style-add').onclick = () => addStyle(styleOf(S.style));
$('#style-more').onclick = (e) => {
  const at = e.currentTarget;
  const g = S.settings;
  const dir = g.folders.find((f) => f.id === S.settings.folder);
  openPop(at,
    item('Новая папка', () => ask('Название папки', '', (name) => {
      const f = { id: newId(), name };
      g.folders.push(f);
      S.settings.folder = f.id;
      styleSaved();
    })(at), { ico: 'folder' }),
    dir && item(`Переименовать «${dir.name}»`, () => ask('Название папки', dir.name, (v) => ((dir.name = v), styleSaved()))(at), { ico: 'pen' }),
    dir && item(`Убрать папку «${dir.name}»`, () => {
      g.styles.forEach((s) => s.folder === dir.id && (s.folder = ''));
      g.folders = g.folders.filter((f) => f !== dir);
      S.settings.folder = '';
      styleSaved();
    }, { ico: 'trash', note: 'стили останутся' }),
    h('hr'),
    item('Взять из TyperTools в фотошопе', tried(typerStyles), { ico: 'sync' }),
    item('Импорт из файла TyperTools или TypeR', () => {
      const f = h('input', { type: 'file', accept: '.json', onchange: tried(async () => importStyles(JSON.parse(await f.files[0].text()))) });
      f.click();
    }, { ico: 'open', note: '.json' }),
    item('Сохранить стили в файл', tried(async () => {
      const to = await api('save-file', ['Стили Чистовика.json', JSON.stringify({ chistovik: 1, styles: g.styles, folders: g.folders, ignoreLinePrefixes: g.ignore }, null, 1)]);
      if (to) toast('Стили сохранены');
    }), { ico: 'save' }));
};

/** Стили прямо из установленного TyperTools; quiet — молчать, если его нет. */
export async function typerStyles(quiet) {
  const d = await api('typertools');
  if (d?.styles?.length) {
    S.settings.typer = true;
    importStyles(d);
  } else if (!quiet) toast('Стилей TyperTools на этом компьютере нет');
}

/** Библиотека TyperTools / TypeR или наша собственная. Стиль с тем же именем в той же папке обновляется. */
export function importStyles(d) {
  const src = d.styles || d.exportedStyles;
  if (!Array.isArray(src) || !src.length) throw new Error('В этом файле нет стилей TyperTools, TypeR или Чистовика.');
  const g = S.settings;
  const ids = new Map();
  const dirs = d.folders || (d.exportedStyles && d.name ? [{ id: 'one', name: d.name }] : []);
  for (const f of dirs) {
    const have = g.folders.find((x) => x.name === f.name) || { id: newId(), name: f.name || 'Папка' };
    if (!g.folders.includes(have)) g.folders.push(have);
    ids.set(f.id, have.id);
  }
  const lost = new Set();
  let fresh = 0;
  for (const s of src) {
    let l = s.look;
    if (!l) {
      const layer = s.textProps?.layerText || {};
      const q = layer.textStyleRange?.[0]?.textStyle || {};
      const par = layer.paragraphStyleRange?.[0]?.paragraphStyle || {};
      const f = findFont(q.fontPostScriptName) || allFonts().find((x) => x.family === q.fontName);
      if (!f) lost.add(q.fontPostScriptName || q.fontName || '?');
      const c = q.color || {};
      const hex = (v) => Math.round(clamp(v ?? 0, 0, 255)).toString(16).padStart(2, '0');
      const st = s.stroke;
      l = {
        ...typerSize(q, s.textProps?.typeUnit),
        font: f?.name || q.fontPostScriptName || '', bold: !!q.syntheticBold, italic: !!q.syntheticItalic,
        caps: /allCaps/i.test(q.fontCaps || ''), align: par.alignment || par.align || 'center',
        color: `#${hex(c.red)}${hex(c.green ?? c.grain)}${hex(c.blue)}`, track: Math.round((q.tracking || 0) / 5) / 2,
        ...(st?.enabled && st.size ? { stroke: st.size, strokeC: `#${hex(st.color?.r ?? st.color?.red ?? 255)}${hex(st.color?.g ?? st.color?.green ?? 255)}${hex(st.color?.b ?? st.color?.blue ?? 255)}` } : {}),
      };
    }
    const [name, folder] = [s.name || 'Стиль', ids.get(s.folder || (d.exportedStyles && 'one')) || ''];
    const old = g.styles.find((x) => x.name === name && x.folder === folder);
    if (old) {
      old.look = l;
      if (s.prefixes?.length) old.prefixes = s.prefixes;
      continue;
    }
    fresh++;
    g.styles.push({ id: newId(), name, folder, prefixes: s.prefixes || [], tint: s.prefixColor || s.tint || '#d8dadd', look: l, hot: freeKey(), hotIn: folder ? freeKey(g, folder) : undefined });
  }
  if (Array.isArray(d.ignoreLinePrefixes) && d.ignoreLinePrefixes.length) g.ignore = [...new Set([...g.ignore, ...d.ignoreLinePrefixes])];
  styleSaved();
  const again = src.length - fresh;
  toast(`${d.styles && !d.chistovik ? 'TyperTools: ' : ''}${[fresh && `добавлено ${plural(fresh, 'стиль', 'стиля', 'стилей')}`, again && `обновлено ${again}`].filter(Boolean).join(', ')}${lost.size ? `. Не установлены шрифты: ${[...lost].slice(0, 4).join(', ')}` : ''}`, { ms: 7000 });
}

// ---------- сценарий ----------

const TAIL = '<svg viewBox="0 0 23 19"><path d="M0 2C8 4 14 8 22 17 13 16 6 15 0 13Z"/><path d="M0 2C8 4 14 8 22 17 13 16 6 15 0 13"/></svg>';
let go = () => {};
export const setGo = (f) => (go = f);

/** Выбор стиля для одной строки сценария. */
function pickStyle(at, r, now) {
  openPop(at, r.own && item(r.prefix ? 'Снова по префиксу' : 'Снова обычный', () => W.setRowStyle(r.id, null), { ico: 'back' }), r.own && h('hr'),
    ...sorted().map((s) => item(s.name, () => W.setRowStyle(r.id, s.id), { on: s === now, note: hotOf(s) && keyName(hotOf(s)) })));
}

function paintRows() {
  const box = $('#rows');
  if (!$('#raw').hidden) return;
  if (!S.script.length) {
    box.replaceChildren(h('div.blank', h('b', 'Здесь будет перевод'), h('p', 'Скопируйте его и нажмите «Вставить текст». Одна строка — одна реплика.'), h('p', 'Строка «Страница 2» делит текст по страницам, «д:» или «м:» в начале выбирают стиль.')));
    return;
  }
  const out = S.rows.map((r) => {
    if (r.kind === 'blank') return null;
    if (r.kind === 'page') return h('div.row.page', `Страница ${r.page}`);
    if (r.kind === 'note') return h('div.row.note', h('i'), h('p', r.text));
    const cur = r.id === S.cur;
    const s = styleOf(r.set || r.style);
    const usual = s.id === S.settings.main;
    const l = { ...LOOK, ...s.look };
    const e = h(`div.row${cur ? '.cur' : ''}${r.at !== undefined ? '.done' : ''}`, {
      role: 'option', 'aria-selected': cur, title: r.at !== undefined ? `Уже стоит на странице ${r.at + 1}. Щелчок выберет её снова` : 'Щелчок выберет эту реплику',
      onclick: () => W.pick(r.id),
    }, h('i', String(r.n)), h('p', { style: { 'font-family': `${face(l.font).css}, var(--ui)`, 'text-transform': l.caps ? 'uppercase' : 'none', 'font-weight': l.bold ? 700 : 400, 'font-style': l.italic ? 'italic' : 'normal' } },
      h('button.tag', { title: `Стиль «${s.name}». Щелчок выберет другой для этой строки`, onclick: (ev) => (ev.stopPropagation(), pickStyle(ev.currentTarget, r, s)) }, h('u', { style: { background: s.tint } }), !usual && s.name), r.text,
      cur && r.at !== undefined && h('button.where', { onclick: (ev) => (ev.stopPropagation(), W.showPlaced(r, go)) }, `Показать на странице ${r.at + 1}`)));
    if (cur) e.insertAdjacentHTML('beforeend', TAIL);
    return e;
  }).filter(Boolean);
  const top = box.scrollTop;
  box.replaceChildren(...out);
  box.scrollTop = top;
  const cur = $('.cur', box);
  if (cur) {
    // Текущая реплика держится в верхней трети, чтобы было видно, что дальше.
    const y = cur.offsetTop - box.scrollTop;
    if (y < 30 || y > box.clientHeight * 0.62) box.scrollTo({ top: cur.offsetTop - box.clientHeight * 0.3, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
  }
}

// ---------- параметры инструмента ----------

export const TOOLS = {
  type: ['type', 'Текст', 'Щелчок по баблу ставит реплику, выбранную слева'],
  area: ['rect', 'Область', 'Выделить область для клина: потяните прямоугольник, буквы внутри сотрутся'],
  clean: ['clean', 'Ластик', 'Закрасьте лишнее, фон дорисует нейросеть'],
  back: ['back', 'Вернуть', 'Вернуть оригинал кистью'],
  paint: ['paint', 'Краска', 'Рисовать цветом. Alt и щелчок берёт цвет со страницы'],
  hand: ['hand', 'Рука', 'Двигать страницу'],
};
export function setTool(t) {
  S.tool = t;
  if (t !== 'type') S.sel = [];
  if (t !== 'type') S.armed = false;
  refreshTool();
}
export let refreshTool = () => paint('tools', 'opts', 'look', 'hint');

function seg(options, get, set) {
  const all = options.map(([k, label, ico, title]) => h('button', { title: title || label, onclick: () => (set(k), mark()) }, ico && icon(ico), !ico && label));
  const mark = () => all.forEach((b, i) => b.classList.toggle('on', options[i][0] === get()));
  mark();
  return h('div.seg', ...all);
}
function paintOpts() {
  const g = S.settings;
  syncs.opts = [];
  const opt = (o) => {
    const [label, a, b] = slider('opts', { num: false, ...o });
    return h('label.opt', { title: o.title }, label, a, b);
  };
  const fit = (label, k, min, max, show, title, step) => opt({ label, min, max, step, title, show, get: () => fitOf(selected()[0])[k], set: (v) => {
    W.setFit(k, v);
    if (!selected().length) saveSettings();
    sync('opts');
    paint('look');
    redraw();
  } });
  const brush = () => opt({ label: 'Кисть', min: 2, max: 160, get: () => g.brush, set: (v) => ((g.brush = v), saveSettings(), redraw()), show: (v) => `${v * 2} px`, title: ['smaller', 'bigger'].map(keyText).filter(Boolean).join(' и ') });
  const engine = () => h('div.opt', 'Чем чистить', seg([['auto', 'Авто', null, 'Ровный фон зальёт, рисунок дорисует LaMa'], ['fill', 'Заливка', null, 'Цветом вокруг'], ['lama', 'LaMa', null, 'Нейросеть дорисует фон']], () => g.engine, (k) => ((g.engine = k), saveSettings())));
  const list = {
    type: () => [
      fit('Заполнение', 'fill', 30, 100, (v) => `${v}%`, 'Какую часть бабла занимает текст'),
      fit('Макс. шрифт', 'max', 0, 120, (v) => (v ? `${Math.round(v)} px` : selected()[0]?.big ? 'Авто' : `Авто ${autoMax(page())}`), 'Крупнее этого текст не станет'),
      fit('Ширина', 'wide', 50, 140, (v) => `${v}%`, 'Уже — больше строк, шире — меньше', 5),
      fit('Переносы', 'hyph', 0, 4, (v) => v || 'Нет', 'Сколько слов можно перенести в одной реплике'),
      fit('Строк', 'lines', 0, 20, (v) => v || 'Авто', 'Сколько строк в реплике'),
      h('label.opt', { title: 'Рамка меняется со всех сторон сразу, как с зажатыми Alt и Shift' },
        h('input', { type: 'checkbox', checked: g.even, onchange: (e) => ((g.even = e.target.checked), saveSettings()) }), 'Alt + Shift всегда'),
    ],
    clean: () => [
      seg([['brush', 'Кисть', 'brush'], ['lasso', 'Лассо', 'lasso']], () => g.shape, (k) => ((g.shape = k), saveSettings(), paint('opts', 'hint'), redraw())),
      g.shape === 'brush' && brush(),
      engine(),
    ],
    area: () => [
      h('div.opt', 'Что стереть', seg([['letters', 'Только буквы', null, 'Рисунок внутри рамки останется'], ['all', 'Всё внутри', null, 'Рамка целиком станет фоном']], () => g.area, (k) => ((g.area = k), saveSettings(), paint('opts', 'hint')))),
      g.area === 'all' && engine(),
    ],
    back: () => [brush()],
    paint: () => {
      const e = h('input', { type: 'color', value: g.color, 'aria-label': 'Цвет кисти', oninput: () => ((g.color = e.value), saveSettings(), (own.style.background = e.value)) });
      const own = h('label.color', { style: { background: g.color }, title: 'Цвет кисти' }, e);
      return [brush(), h('div.opt', 'Цвет', own, ...['#ffffff', '#000000'].map((c) => h('button.color', { style: { background: c }, title: c, onclick: () => ((g.color = c), saveSettings(), paint('opts')) })))];
    },
    hand: () => [h('div.opt', 'Тяните страницу. Колесо листает, Ctrl и колесо меняют масштаб.')],
  };
  $('#opts').replaceChildren(...list[S.tool]().filter(Boolean));
  sync('opts');
}

function paintTools() {
  $('#tools').replaceChildren(...Object.entries(TOOLS).map(([k, [ico, name, title]]) => h(`button${k === S.tool ? '.on' : ''}`, { title: withKey(title, k), 'aria-pressed': k === S.tool, onclick: () => setTool(k) }, icon(ico), h('span', name))),
    h('hr'), h(`button${scene.numbers ? '.on' : ''}`, { title: withKey('Обвести найденные места и пронумеровать по порядку чтения', 'spots'), 'aria-pressed': scene.numbers, onclick: toggleSpots }, icon('spots'), h('span', 'Места')));
  $('#undo').title = withKey('Отменить', 'undo');
  $('#redo').title = withKey('Вернуть отменённое', 'redo');
  $('#compare').title = withKey('Показать оригинал, пока зажато', 'compare');
}
export function toggleSpots() {
  scene.numbers = !scene.numbers;
  paint('tools');
  redraw();
}

// ---------- подсказка ----------

function paintHint() {
  const box = $('#hint');
  const p = page();
  const hot = S.hover && p?.regions.find((r) => r.id === S.hover);
  const row = curRow();
  const q = (t) => h('q', t.length > 46 ? `${t.slice(0, 44).trim()}…` : t);
  let out = [];
  const del = keyText('remove') && `, ${keyText('remove')} — убрать`;
  if (S.compare) out = [`Это оригинальный скан${keyText('orig') && `. ${keyText('orig')} — вернуться к своей странице`}`];
  else if (S.reading) out = [typeof S.reading === 'string' ? `Читаю баблы: ${S.reading}` : 'Подбираю места по смыслу…'];
  else if (S.tool === 'type') {
    if (S.sel.length > 1) out = [`Стрелки двигают${del}`];
    else if (scene.edit) out = ['Печатайте. Enter — новая строка, Esc — готово'];
    else if (S.over && S.sel.includes(S.over)) out = [`Щелчок — править текст, потянуть — передвинуть${del}`];
    else if (S.sel.length) out = [`Рамка меняет и размер букв. Alt + Shift — со всех сторон${del}`];
    const swap = W.swaps(S.over ? texts().find((t) => t.id === S.over) : hot && W.textOf(hot));
    if (swap) out = ['Щелчок заменит текст на ', q(swap.text)];
    else if (hot && !W.textOf(hot)) {
      if (row) out = [hot.cleaned ? 'Щелчок поставит ' : 'Щелчок очистит и поставит ', q(row.text)];
      else out = [hot.cleaned ? 'Место уже чистое' : hot.kind === 'sfx' ? 'Щелчок сотрёт звук' : 'Щелчок очистит это место'];
    } else if (!S.sel.length) out = !p?.detected ? ['Ищу баблы…'] : row ? ['Щёлкните по баблу, туда встанет ', q(row.text)] : S.script.length ? ['Все реплики стоят. Любую строку слева можно выбрать снова'] : ['Щёлкните по баблу, чтобы очистить его'];
  } else if (S.tool === 'clean') out = hot && !hot.cleaned ? ['Щелчок очистит это место целиком'] : [{ brush: 'Проведите по лишнему и отпустите', lasso: 'Обведите лишнее' }[S.settings.shape]];
  else if (S.tool === 'area') out = [S.settings.area === 'all' ? 'Потяните рамку: всё внутри станет фоном' : 'Потяните рамку: буквы внутри сотрутся, рисунок останется'];
  else if (S.tool === 'back') out = ['Проведите там, где нужен оригинал'];
  else if (S.tool === 'paint') out = ['Рисуйте. Alt и щелчок берёт цвет со страницы'];
  box.replaceChildren(...out);
}

// ---------- лента страниц ----------

function paintStrip() {
  const box = $('#strip');
  if (box.children.length !== S.pages.length || box.dataset.id !== S.chapter.id) {
    box.dataset.id = S.chapter.id;
    box.replaceChildren(...S.pages.map((p, i) => h('button.leaf', { title: p.name, onclick: () => go(i) }, h('img', { loading: 'lazy', alt: '', draggable: false }), h('b', String(i + 1)), h('i'))));
    box.onwheel = (e) => {
      box.scrollLeft += e.deltaY + e.deltaX;
      e.preventDefault();
    };
  }
  [...box.children].forEach((e, i) => {
    const p = S.pages[i];
    const src = `/api/page/${i}/thumb?c=${S.chapter.id}&rev=${p.rev}`;
    const img = e.firstChild;
    if (img.getAttribute('src') !== src) img.src = src;
    e.classList.toggle('on', i === S.page);
    e.classList.toggle('busy', S.job === i);
    const dot = e.lastChild;
    const n = (p.texts || []).length;
    dot.hidden = !p.cleaned && !n;
    dot.className = n ? 'typed' : '';
    e.title = `${p.name}${n ? `, ${plural(n, 'реплика', 'реплики', 'реплик')}` : p.cleaned ? ', очищена' : ''}`;
  });
  const on = $('.on', box);
  if (on && box.dataset.at !== String(S.page)) {
    box.dataset.at = S.page;
    on.scrollIntoView({ inline: 'center', block: 'nearest' });
  }
}

function paintActs() {
  $('#undo').disabled = false;
  $('#undo').style.opacity = W.canUndo() ? 1 : 0.45;
  $('#redo').style.opacity = W.canRedo() ? 1 : 0.45;
  $('#compare').classList.toggle('on', S.compare);
}

const PARTS = { rows: paintRows, styles: paintStyles, look: paintLook, opts: paintOpts, tools: paintTools, hint: paintHint, strip: paintStrip };
const due = new Set();
let asked = false;
/** Перерисовывает названные панели разом в следующем кадре. */
export function paint(...what) {
  what.forEach((w) => due.add(w));
  if (asked) return;
  asked = true;
  requestAnimationFrame(() => {
    asked = false;
    const list = [...due];
    due.clear();
    if (!S.chapter) return;
    for (const w of list) PARTS[w]?.();
    paintActs();
  });
}
export const paintAll = () => paint(...Object.keys(PARTS));
W.setPanels((...what) => paint(...what));

export function fontsChanged() {
  forgetTexts();
  redraw();
  paint('rows', 'styles');
  sync('look');
}
