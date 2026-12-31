import test from 'node:test';
import assert from 'node:assert/strict';
import { ACTIONS, bind, comboOf, keyName, keysOf, resetKeys, unbind, upgradeKeys } from '../ui/keys.js';

const press = (code, ...mods) => comboOf({ code, ctrlKey: mods.includes('c'), altKey: mods.includes('a'), shiftKey: mods.includes('s') });
const settings = () => ({ keys: {}, styles: [{ name: 'Диалог', folder: '', hot: '1' }, { name: 'Крик', folder: 'm', hot: '7', hotIn: '1' }, { name: 'Шёпот', folder: 'm', hotIn: '2' }] });

test('сочетание читается с клавиатуры и называется по-человечески', () => {
  assert.equal(press('ControlLeft', 'c'), '');
  assert.deepEqual([press('KeyZ', 'c', 's'), press('Numpad0'), press('NumpadAdd', 'c')], ['Ctrl+Shift+KeyZ', 'Digit0', 'Ctrl+Equal']);
  // Alt+0151 набирает тире и не должен задевать Alt+0 и Alt+1.
  assert.deepEqual(['Numpad0', 'Numpad1'].map((c) => press(c, 'a')), ['Alt+Numpad0', 'Alt+Numpad1']);
  assert.deepEqual(['Alt+Digit3', 'Ctrl+KeyD', 'Space', 'Ctrl+Equal', 'F5'].map(keyName), ['Alt+3', 'Ctrl+D', 'Пробел', 'Ctrl+=', 'F5']);
});

test('обычные клавиши действий не повторяются', () => {
  const all = Object.values(ACTIONS).flatMap(([, k]) => k);
  assert.equal(new Set(all).size, all.length);
});

test('у клавиши один хозяин, а у папки стилей свои клавиши', () => {
  const g = settings();
  upgradeKeys(g);
  const [say, yell, hush] = g.styles;
  assert.deepEqual([say.hot, yell.hotIn], ['Alt+Digit1', 'Alt+Digit1']);
  // Внутри папки клавиша переходит к соседу, в общем списке остаётся.
  assert.equal(bind(g, 'Alt+Digit1', hush, 'hotIn'), 'Крик');
  assert.deepEqual([say.hot, yell.hotIn, hush.hotIn], ['Alt+Digit1', '', 'Alt+Digit1']);
  // Действие забирает её отовсюду, стиль — у действия.
  assert.equal(bind(g, 'Alt+Digit1', 'clean'), 'Диалог», «Шёпот');
  assert.deepEqual([say.hot, hush.hotIn, keysOf(g, 'clean')], ['', '', ['Alt+Digit1']]);
  assert.equal(bind(g, 'Delete', yell, 'hot'), 'Убрать реплику');
  assert.deepEqual(keysOf(g, 'remove'), ['Backspace']);
  unbind(g, 'clean');
  assert.deepEqual(keysOf(g, 'clean'), []);
  // Убранная клавиша переживает запись в файл: по ней видно, что раздавать заново не надо.
  unbind(g, hush, 'hotIn');
  assert.equal(JSON.parse(JSON.stringify(hush)).hotIn, '');
  resetKeys(g);
  assert.deepEqual([keysOf(g, 'clean'), keysOf(g, 'remove'), yell.hot], [['KeyB'], ['Delete', 'Backspace'], '']);
});
