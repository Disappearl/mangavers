// Правка текста прямо на странице: печатает невидимое поле, а курсор и выделение рисуем поверх настоящих букв.

import { $, h, texts, lookOf } from './state.js';
import { picture, local, redraw, scene } from './view.js';
import { change, select, refresh, removeSelected } from './work.js';
import { markup, pin, rowsOf, SHY } from './script.js';

const field = h('textarea.pen', { 'aria-label': 'Текст реплики', spellcheck: false });
$('#well').append(field);
let timer = 0;
let beat = 0;

const now = () => texts().find((t) => t.id === scene.edit?.id);
const plan = () => picture(now()).pic?.layout;
/** Где на строке l стоит буква k. */
const across = (L, l, k) => l.x + L.width(l.from, Math.max(l.from, k)) * L.size;

/** Открывает правку. Строки закрепляются такими, какими видны: дальше их разбивает человек. */
export function edit(t, pt) {
  select([t.id]);
  const L = picture(t).pic?.layout;
  field.value = L ? pin(t.text, L.lines) : t.text;
  scene.edit = { id: t.id, text: field.value, draw };
  clearInterval(timer);
  timer = setInterval(redraw, 265);
  caret(pt);
  refresh('hint');
}

/** Ставит курсор под мышь; more — тянет выделение от прежнего места. */
export function caret(pt, more) {
  const L = plan();
  let i = 0;
  if (L) {
    const { at } = markup(field.value);
    const [x, y] = local(now(), pt);
    const off = (l) => Math.abs(y - l.y + (L.cap * L.size) / 2);
    const l = L.lines.reduce((a, b) => (off(b) < off(a) ? b : a));
    let k = l.from;
    while (k < l.to && (across(L, l, k) + across(L, l, k + 1)) / 2 < x) k++;
    i = k < l.to || l.from === l.to ? at[k] : at[k - 1] + 1;
  }
  const from = !more ? i : field.selectionDirection === 'backward' ? field.selectionEnd : field.selectionStart;
  field.focus({ preventScroll: true });
  field.setSelectionRange(Math.min(from, i), Math.max(from, i), i < from ? 'backward' : 'forward');
  redraw();
}

/** Выделяет слово у курсора. */
export function word() {
  const [v, i] = [field.value, field.selectionStart];
  field.setSelectionRange(i - v.slice(0, i).match(/[\p{L}\p{N}]*$/u)[0].length, i + v.slice(i).match(/^[\p{L}\p{N}]*/u)[0].length);
}

function draw(ctx, px) {
  const t = now();
  const L = plan();
  const v = field.value;
  const { at } = markup(v);
  const [a, b] = [field.selectionStart, field.selectionEnd];
  /** Место в поле → номер видимой буквы. */
  const nth = (i) => at.filter((q) => q < i).length;
  const tall = L ? L.cap * L.size : t.h / 3;
  if (a !== b) {
    ctx.fillStyle = 'rgba(21,146,201,.35)';
    for (const l of L?.lines || []) {
      const [p, q] = [Math.max(nth(a), l.from), Math.min(nth(b), l.to)];
      if (p < q) ctx.fillRect(across(L, l, p), l.y - tall * 1.25, across(L, l, q) - across(L, l, p), tall * 1.5);
    }
    return;
  }
  if (Math.floor((performance.now() - beat) / 530) % 2) return;
  const n = v.slice(0, a).split('\n').length - 1;
  let [x, y] = [0, tall / 2];
  if (L?.lines[n]) [x, y] = [across(L, L.lines[n], nth(a)), L.lines[n].y];
  else if (L) {
    // Новая строка внизу: букв в ней ещё нет.
    x = { left: L.x0, right: L.x1 }[lookOf(t).align] || 0;
    y = L.lines.at(-1).y + (n - L.lines.length + 1) * L.lead * L.size;
  }
  for (const [color, w] of [['#fff', 4], ['#111', 1.8]]) {
    ctx.strokeStyle = color;
    ctx.lineWidth = w * px;
    ctx.beginPath();
    ctx.moveTo(x, y - tall * 1.2);
    ctx.lineTo(x, y + tall * 0.2);
    ctx.stroke();
  }
}

field.addEventListener('beforeinput', (e) => {
  const [v, a, b] = [field.value, field.selectionStart, field.selectionEnd];
  const cut = `${SHY}\n`;
  if (e.inputType === 'insertLineBreak' && /\p{L}$/u.test(v.slice(0, a)) && /^\p{L}/u.test(v.slice(b))) {
    // Разбили слово: это перенос, ему нужен знак.
    e.preventDefault();
    document.execCommand('insertText', false, cut);
  }
  if (a !== b) return;
  // Печатают после знака переноса: буквы встают перед ним.
  if (e.inputType === 'insertText' && e.data !== cut && a && v.slice(a - 1, a + 1) === cut) field.setSelectionRange(a - 1, a - 1);
  const from = { deleteContentBackward: a - 2, deleteContentForward: v[a - 1] === SHY ? a - 1 : a }[e.inputType];
  if (from >= 0 && v.slice(from, from + 2) === cut) {
    // Склеили слово обратно: знак уходит вместе с разрывом.
    e.preventDefault();
    field.setSelectionRange(from, from + 2);
    document.execCommand('delete');
  }
});
field.addEventListener('input', () => {
  const t = now();
  if (!t) return;
  scene.edit.text = field.value;
  change(() => Object.assign(t, { text: field.value, fit: { ...t.fit, lines: rowsOf(field.value) } }), 'text');
  refresh('look', 'opts');
});
field.addEventListener('blur', () => {
  // Ушли в другое окно Windows: вернутся — продолжат.
  if (!scene.edit || document.activeElement === field) return;
  const t = now();
  clearInterval(timer);
  scene.edit = null;
  if (t && !t.text.trim()) {
    select([t.id]);
    removeSelected();
  }
  refresh('hint');
});
document.addEventListener('selectionchange', () => {
  if (!scene.edit) return;
  beat = performance.now();
  redraw();
});
