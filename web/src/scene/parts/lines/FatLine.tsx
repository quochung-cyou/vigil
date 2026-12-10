/**
 * A static screen-space-width line (three-stdlib Line2). Use instead of
 * drei's <Line>, whose cleanup disposes the material whenever the points
 * prop changes, so three.js deletes and recompiles the shader program on
 * the next frame (and a new points array is made on every parent render).
 * Here the material lives as long as the component and the geometry is
 * rebuilt only when the coordinates themselves change.
 */
import { useEffect, useLayoutEffect, useMemo } from 'react';
import { Line2, LineGeometry } from 'three-stdlib';
import { useLineMaterial, type LineStyle } from './lineMaterial';
import { flatPositions, pointsKey, type LinePoint } from './linePositions';

export interface FatLineProps extends LineStyle {
  points: readonly LinePoint[];
  renderOrder?: number;
  visible?: boolean;
}

export function FatLine({ points, renderOrder = 0, visible = true, ...style }: FatLineProps) {
  const material = useLineMaterial(style);
  const key = pointsKey(points);
  const geometry = useMemo(() => {
    const g = new LineGeometry();
    g.setPositions(flatPositions(points));
    return g;
    // Rebuilt when the coordinate values change, not when the array identity does.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);
  useEffect(() => () => geometry.dispose(), [geometry]);
  // The geometry is attached below (before the first frame) and swapped when the points change.
  const line = useMemo(() => new Line2(undefined, material), [material]);
  useLayoutEffect(() => {
    line.geometry = geometry;
    if (style.dashed) line.computeLineDistances();
  }, [line, geometry, style.dashed]);
  return <primitive object={line} renderOrder={renderOrder} visible={visible} />;
}
