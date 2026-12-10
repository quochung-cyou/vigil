import { useEffect, useState, type ReactNode } from 'react';
import { createMaterials, disposeMaterials } from './materials';
import { MaterialsContext } from './materialsContext';

/** Creates the material library for one canvas and disposes it on unmount. */
export function MaterialsProvider({ children }: { children: ReactNode }) {
  const [library] = useState(createMaterials);
  useEffect(() => () => disposeMaterials(library), [library]);
  return <MaterialsContext.Provider value={library}>{children}</MaterialsContext.Provider>;
}
