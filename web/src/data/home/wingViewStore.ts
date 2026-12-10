/** How the wing page frames the floor: the whole wing, the newest alarm, or one apartment. */
import { create } from 'zustand';

export type WingViewMode = 'overview' | 'follow' | 'apartment';

export interface WingViewState {
  mode: WingViewMode;
  /** The apartment shown in 'apartment' mode. */
  apartmentId: string | null;
  setMode: (mode: Exclude<WingViewMode, 'apartment'>) => void;
  selectApartment: (apartmentId: string) => void;
}

export const useWingViewStore = create<WingViewState>()((set) => ({
  mode: 'follow',
  apartmentId: null,
  setMode: (mode) => set({ mode, apartmentId: null }),
  selectApartment: (apartmentId) => set({ mode: 'apartment', apartmentId }),
}));
