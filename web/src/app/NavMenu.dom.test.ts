// @vitest-environment jsdom
/**
 * The rail's items on a phone (NavMenu): shut at rest, opened and shut by the menu button, shut by
 * Escape (focus back on the button) unless the Escape is the organisation menu's, and shut when a
 * page opens. The CSS that shows them only below 600 px is NavRail.module.css's
 * (web/tools/lib/navBreakpoint.test.mjs); the layout probe measures both layouts.
 */
import { act, createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { createMemoryRouter, Link, RouterProvider } from 'react-router';
import { afterEach, describe, expect, it } from 'vitest';
import { NavMenu } from './NavMenu';

// React's act() outside a test library.
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const container = document.createElement('div');
document.body.append(container);
const root = createRoot(container);

afterEach(() => act(() => root.render(null)));

// The shell stays mounted while its pages change, as AppShell does.
function Shell() {
  return createElement(
    NavMenu,
    null,
    createElement(Link, { to: '/system' }, 'System'),
    createElement(Link, { to: '/' }, 'Care home'),
    createElement('div', { role: 'menu' }, createElement('button', { type: 'button' }, 'Demo')),
  );
}

const Page = () => null;

function mount() {
  const router = createMemoryRouter(
    [
      {
        path: '/',
        Component: Shell,
        children: [
          { index: true, Component: Page },
          { path: 'system', Component: Page },
        ],
      },
    ],
    { initialEntries: ['/'] },
  );
  act(() => root.render(createElement(RouterProvider, { router })));
  const button = container.querySelector('button[aria-controls]') as HTMLButtonElement;
  const items = document.getElementById(button.getAttribute('aria-controls') ?? '');
  return { router, button, items };
}

const escape = (target: EventTarget) =>
  act(() => {
    target.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  });

describe("the rail's items on a phone", () => {
  it('are shut at rest, named by the button that opens them', () => {
    const { button, items } = mount();
    expect(button.textContent).toBe('Menu');
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(items?.textContent).toContain('System');
    expect(items?.hasAttribute('data-open')).toBe(false);
  });

  it('open and shut from the button', () => {
    const { button, items } = mount();
    act(() => button.click());
    expect(button.getAttribute('aria-expanded')).toBe('true');
    expect(items?.hasAttribute('data-open')).toBe(true);
    act(() => button.click());
    expect(button.getAttribute('aria-expanded')).toBe('false');
  });

  it("shut on Escape, back on the button, but not on the organisation menu's Escape", () => {
    const { button, items } = mount();
    act(() => button.click());
    escape(items?.querySelector('[role="menu"] button') as HTMLElement);
    expect(button.getAttribute('aria-expanded')).toBe('true');
    escape(document.body);
    expect(button.getAttribute('aria-expanded')).toBe('false');
    expect(document.activeElement).toBe(button);
  });

  it('shut when a page opens, the one in view too', () => {
    const { router, button } = mount();
    act(() => button.click());
    act(() => (container.querySelector('a[href="/system"]') as HTMLAnchorElement).click());
    expect(router.state.location.pathname).toBe('/system');
    // The same button: the shell was not mounted again.
    expect(container.querySelector('button[aria-controls]')).toBe(button);
    expect(button.getAttribute('aria-expanded')).toBe('false');
    act(() => button.click());
    act(() => (container.querySelector('a[href="/system"]') as HTMLAnchorElement).click());
    expect(router.state.location.pathname).toBe('/system');
    expect(button.getAttribute('aria-expanded')).toBe('false');
  });
});
