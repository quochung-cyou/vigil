/** Static batching: draw static subtrees as a few merged meshes. */
export { StaticBatch } from './StaticBatch';
export {
  bakeGeometry,
  batchKey,
  buildBatches,
  buildLodBatches,
  flipWinding,
  forEachBatchable,
  type Batches,
  type LodBatches,
} from './staticBatch';
export { BatchLodContext } from './lodContext';
export { chooseLevel, FLOOR_LOD, pxPerMetre, type LodConfig } from './lod';
export { reducedGeometry, ReducedGeometryCache, type DetailLevel } from './lodGeometry';
export { geometryTriangles, meshTriangles, sceneTriangles, statsRows, type CategoryStats } from './sceneStats';
