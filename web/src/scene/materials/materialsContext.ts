import { createContext, useContext } from 'react';
import type { MaterialLibrary } from './materials';

export const MaterialsContext = createContext<MaterialLibrary | null>(null);

/** The canvas's shared materials. Must be used under <MaterialsProvider>. */
export function useMaterials(): MaterialLibrary {
  const library = useContext(MaterialsContext);
  if (!library) throw new Error('useMaterials() must be used inside <MaterialsProvider>.');
  return library;
}
