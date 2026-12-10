/** What the user has selected: a resident (dashboard focus) and a device (3D + devices page). */
import { create } from 'zustand';

export interface SelectionState {
  /** Explicitly selected resident; null means "the first resident in the feed". */
  residentId: string | null;
  deviceId: string | null;
  selectResident: (id: string | null) => void;
  selectDevice: (id: string | null) => void;
}

export const useSelectionStore = create<SelectionState>()((set) => ({
  residentId: null,
  deviceId: null,
  selectResident: (residentId) => set({ residentId }),
  selectDevice: (deviceId) => set((s) => ({ deviceId: s.deviceId === deviceId ? null : deviceId })),
}));
