/** The organisation menu's width (OrgSwitcher.module.css `.menu`) and its gap to the button and the viewport's edges. */
export const MENU_WIDTH = 280;
export const MENU_GAP = 8;

export interface AnchorBox {
  top: number;
  right: number;
  bottom: number;
  left: number;
}

/**
 * Where the organisation menu opens, in viewport px: beside its button where it fits there (the
 * rail), else under it, kept inside the viewport (the button spans a phone's menu sheet).
 */
export function menuPlace(
  anchor: AnchorBox,
  viewportWidth: number,
  width = MENU_WIDTH,
  gap = MENU_GAP,
): { top: number; left: number } {
  if (anchor.right + gap + width + gap <= viewportWidth) {
    return { top: anchor.top, left: anchor.right + gap };
  }
  const left = Math.max(gap, Math.min(anchor.left, viewportWidth - width - gap));
  return { top: anchor.bottom + gap, left };
}
