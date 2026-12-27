import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { THEMES } from '../apps/desktop/src/lib/ipcParsers.ts';
import { resolveTheme } from '../apps/desktop/src/lib/themeResolve.ts';

const css = readFileSync('apps/desktop/src/style.css', 'utf8');

test('every colour theme has a full palette in the stylesheet', () => {
  for (const theme of THEMES) {
    // dark is :root; light keeps the default blue accent.
    if (theme === 'system' || theme === 'dark' || theme === 'light') continue;
    const start = css.indexOf(`:root[data-theme='${theme}']`);
    assert.ok(start >= 0, theme);
    const block = css.slice(start, css.indexOf('}', start));
    for (const slot of ['0b0f19', '111827', '263244', '3b82f6', '2563eb', '19253b'])
      assert.match(block, new RegExp(`--c-${slot}:`), `${theme} ${slot}`);
  }
});

test('system follows the OS, other themes apply as chosen', () => {
  assert.equal(resolveTheme('system', true), 'dark');
  assert.equal(resolveTheme('system', false), 'light');
  for (const theme of THEMES.filter((t) => t !== 'system'))
    assert.equal(resolveTheme(theme, false), theme);
});
