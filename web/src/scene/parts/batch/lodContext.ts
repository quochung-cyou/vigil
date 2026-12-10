/**
 * Distance level of detail for every StaticBatch below a provider. Scenes
 * that show many rooms from far (the care-home wing) provide a LodConfig;
 * everywhere else (the twin, the ward) there is no provider and batches draw
 * full detail only, exactly as before.
 */
import { createContext } from 'react';
import type { LodConfig } from './lod';

export const BatchLodContext = createContext<LodConfig | null>(null);
