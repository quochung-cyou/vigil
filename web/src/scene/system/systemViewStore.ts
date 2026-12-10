/**
 * What the System page is looking at and what the pointer is on, shared by
 * the 3D stage and the panels (the panel shows the hovered process, flow or
 * part with its timing and evidence).
 */
import { create } from 'zustand';
import type { FocusId } from '@/data/system/systemFocus';

/** "process:<computer>:<id>", "flow:<id>", "part:<device>:<part>", "focus:<FocusId>". */
export type HoverId = string;

interface SystemViewState {
  focus: FocusId;
  hovered: HoverId | null;
  /** The last thing hovered, kept after the pointer leaves so the panel does not flicker away. */
  inspected: HoverId | null;
  setFocus: (focus: FocusId) => void;
  setHovered: (id: HoverId | null) => void;
}

export const useSystemView = create<SystemViewState>()((set) => ({
  focus: 'apartment',
  hovered: null,
  inspected: null,
  setFocus: (focus) => set({ focus }),
  setHovered: (hovered) => set((s) => ({ hovered, inspected: hovered ?? s.inspected })),
}));
