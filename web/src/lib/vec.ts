/**
 * Tuple vectors as they appear in the contract JSON.
 * `Vec2` is a floor-plan point `[x, y]`; `Vec3` is a world point `[x, y, z]`
 * (x east, y north, z up, metres). Scene (three.js, y-up) vectors live in
 * `@/scene/coords` only.
 */
export type Vec2 = [number, number];
export type Vec3 = [number, number, number];
