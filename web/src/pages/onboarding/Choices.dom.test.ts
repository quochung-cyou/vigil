// @vitest-environment jsdom
/**
 * A choice row in a document: its question is the radio group's accessible
 * name, and a stable `data-choice` name (when given) is what tools select it
 * by (web/tools/onboard_walkthrough.mjs: the care plan's door rule), so the
 * question can be reworded without breaking them.
 */
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it } from 'vitest';
import { Choices } from './Choices';

// React's act() outside a test library.
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);

afterEach(() => act(() => root.render(null)));

const yesNo = [
  { value: true, label: 'Yes' },
  { value: false, label: 'No' },
];

describe('a choice row in a document', () => {
  it('is found by its stable name, and named for people by its question', () => {
    let chosen: boolean | null = null;
    act(() =>
      root.render(
        createElement(Choices<boolean>, {
          id: 'door-rule',
          label: 'Leaving the apartment at night',
          options: yesNo,
          value: null,
          onChange: (v: boolean) => {
            chosen = v;
          },
        }),
      ),
    );
    const group = container.querySelector('[data-choice="door-rule"]');
    expect(group?.getAttribute('role')).toBe('radiogroup');
    expect(group?.getAttribute('aria-label')).toBe('Leaving the apartment at night');
    const yes = [...(group?.querySelectorAll('[role="radio"]') ?? [])].find(
      (b) => b.textContent === 'Yes',
    );
    expect(yes?.getAttribute('aria-checked')).toBe('false');
    act(() => (yes as HTMLButtonElement | undefined)?.click());
    expect(chosen).toBe(true);
  });

  it('carries no stable name unless given one', () => {
    act(() =>
      root.render(
        createElement(Choices<boolean>, {
          label: 'Care monitoring',
          options: yesNo,
          value: null,
          onChange: () => {},
        }),
      ),
    );
    expect(container.querySelector('[role="radiogroup"]')?.hasAttribute('data-choice')).toBe(false);
  });
});
