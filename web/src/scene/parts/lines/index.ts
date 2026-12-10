/** Fat (screen-space width) lines that never recompile shaders or allocate per frame. */
export { FatLine, type FatLineProps } from './FatLine';
export { DynamicFatLine, type DynamicFatLineProps, type DynamicLineHandle } from './DynamicFatLine';
export { applyLineStyle, useLineMaterial, type LineStyle } from './lineMaterial';
export { flatPositions, pointsKey, writeSegments, type LinePoint } from './linePositions';
