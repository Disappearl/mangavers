// Клавиши: что можно назначить, как называется сочетание и кому оно принадлежит. Проверяется тестами без окна.
// Сочетание — строка вида «Ctrl+Shift+KeyZ»: по месту клавиши, а не по букве, чтобы работало в любой раскладке.

/** Действие: [название, обычные клавиши]. */
export const ACTIONS = {
  type: ['Текст', ['KeyV', 'KeyT']],
  area: ['Область', ['KeyR']],
  clean: ['Ластик', ['KeyB']],
  back: ['Вернуть', ['KeyE']],
  paint: ['Краска', ['KeyP']],
  hand: ['Рука', ['KeyH']],
  pan: ['Рука, пока зажата', ['Space']],
  smaller: ['Кисть меньше', ['BracketLeft']],
  bigger: ['Кисть больше', ['BracketRight']],
  orig: ['Оригинальный скан', ['KeyG']],
  compare: ['Оригинал, пока зажата', ['KeyQ']],
  spots: ['Найденные места', ['KeyN']],
  fit: ['Страница целиком', ['Digit0']],
  full: ['Масштаб 100%', ['Digit1']],
  closer: ['Крупнее', ['Ctrl+Equal', 'Ctrl+Shift+Equal']],
  farther: ['Мельче', ['Ctrl+Minus']],
  next: ['Следующая страница', ['PageDown']],
  prev: ['Прошлая страница', ['PageUp']],
  undo: ['Отменить', ['Ctrl+KeyZ']],
  redo: ['Вернуть отменённое', ['Ctrl+Shift+KeyZ', 'Ctrl+KeyY']],
  copy: ['Копия реплики', ['Ctrl+KeyD']],
  all: ['Выделить все реплики', ['Ctrl+KeyA']],
  remove: ['Убрать реплику', ['Delete', 'Backspace']],
  paste: ['Вставить сценарий', ['Ctrl+KeyV']],
  save: ['Сохранить', ['Ctrl+KeyS']],
  load: ['Загрузить', ['Ctrl+KeyO']],
};
/** Клавиши, которые достаются стилям сами. */
export const STYLE_KEYS = [...'1234567890'].map((d) => `Alt+Digit${d}`);
/** У стиля две клавиши: для списка «Все» и для своей папки. */
const SETS = ['hot', 'hotIn'];

/** Сочетание из нажатия; пусто, пока зажаты одни Ctrl, Alt и Shift. */
export function comboOf(e) {
  if (!e.code || /^(Control|Shift|Alt|Meta)/.test(e.code)) return '';
  // Alt с цифровым блоком набирает знаки по коду: Alt+0151 — это тире, а не клавиши стилей.
  const code = e.altKey ? e.code : e.code.replace(/^Numpad(\d)$/, 'Digit$1').replace('NumpadAdd', 'Equal').replace('NumpadSubtract', 'Minus');
  return `${e.ctrlKey || e.metaKey ? 'Ctrl+' : ''}${e.altKey ? 'Alt+' : ''}${e.shiftKey ? 'Shift+' : ''}${code}`;
}

const NAMES = { Space: 'Пробел', BracketLeft: '[', BracketRight: ']', Semicolon: ';', Quote: "'", Comma: ',', Period: '.', Slash: '/', Backslash: '\\', Backquote: '`', Minus: '-', Equal: '=', PageUp: 'Page Up', PageDown: 'Page Down' };
export const keyName = (combo) => combo.replace(/[^+]+$/, (k) => NAMES[k] || k.replace(/^(Key|Digit)/, ''));

export const keysOf = (g, id) => g.keys[id] || ACTIONS[id][1];

/** Забирает сочетание у всех, с кем спорит to — действие (имя) или стиль. Возвращает прежних хозяев. */
function free(g, combo, to, set) {
  const was = [];
  for (const id of Object.keys(ACTIONS)) {
    const own = keysOf(g, id);
    if (id === to || !own.includes(combo)) continue;
    g.keys[id] = own.filter((k) => k !== combo);
    was.push(ACTIONS[id][0]);
  }
  for (const s of g.styles) {
    for (const k of SETS) {
      // В каждой папке клавиши свои, поэтому стиль спорит только с соседями по списку.
      const near = typeof to === 'string' || (k === set && (set === 'hot' || s.folder === to.folder));
      if (s === to || s[k] !== combo || !near) continue;
      s[k] = '';
      was.push(s.name);
    }
  }
  return was.join('», «');
}
/** Назначает сочетание действию или стилю (set — какую из двух клавиш стиля). */
export function bind(g, combo, to, set) {
  const was = free(g, combo, to, set);
  if (typeof to === 'string') g.keys[to] = [combo];
  else to[set] = combo;
  return was;
}
/** Пустая строка, а не пропуск: иначе при запуске программа решит, что клавиши ещё не раздавали. */
export function unbind(g, to, set) {
  if (typeof to === 'string') g.keys[to] = [];
  else to[set] = '';
}
/** Возвращает действиям обычные клавиши; стили, занявшие их, остаются без клавиши. */
export function resetKeys(g) {
  g.keys = {};
  for (const id of Object.keys(ACTIONS)) for (const k of ACTIONS[id][1]) free(g, k, id);
}
/** До 0.2.4 клавиша стиля хранилась одной цифрой. */
export function upgradeKeys(g) {
  for (const s of g.styles) for (const k of SETS) if (/^\d$/.test(s[k])) s[k] = `Alt+Digit${s[k]}`;
}
