/**
 * The fat-line material and its style. One LineMaterial lives as long as
 * the component that owns it, and styling it never forces a shader
 * recompile unless `dashed` actually changes (three-stdlib's setter flags
 * that case only). Do not toggle `toneMapped` on a live line: three.js
 * builds a separate program for it; draw two lines and switch `visible`.
 */
import { useThree } from '@react-three/fiber';
import { useEffect, useLayoutEffect, useMemo } from 'react';
import { NormalBlending, type Blending, type ColorRepresentation } from 'three';
import { LineMaterial } from 'three-stdlib';

export interface LineStyle {
  color?: ColorRepresentation;
  /** Width in CSS pixels. */
  lineWidth?: number;
  opacity?: number;
  transparent?: boolean;
  toneMapped?: boolean;
  dashed?: boolean;
  dashSize?: number;
  gapSize?: number;
  depthWrite?: boolean;
  depthTest?: boolean;
  blending?: Blending;
}

/** Apply a style to a line material in place. */
export function applyLineStyle(material: LineMaterial, style: LineStyle): void {
  material.color.set(style.color ?? '#ffffff');
  material.linewidth = style.lineWidth ?? 1;
  material.opacity = style.opacity ?? 1;
  material.transparent = style.transparent ?? false;
  material.toneMapped = style.toneMapped ?? true;
  material.dashed = style.dashed ?? false;
  material.dashSize = style.dashSize ?? 1;
  material.gapSize = style.gapSize ?? 1;
  material.depthWrite = style.depthWrite ?? true;
  material.depthTest = style.depthTest ?? true;
  material.blending = style.blending ?? NormalBlending;
}

/**
 * A LineMaterial for the component's lifetime, restyled on every render
 * (uniform writes only) and sized to the canvas. Disposed on unmount only.
 */
export function useLineMaterial(style: LineStyle): LineMaterial {
  const material = useMemo(() => new LineMaterial(), []);
  const width = useThree((s) => s.size.width);
  const height = useThree((s) => s.size.height);
  useLayoutEffect(() => {
    applyLineStyle(material, style);
  });
  useLayoutEffect(() => {
    material.resolution.set(width, height);
  }, [material, width, height]);
  useEffect(() => () => material.dispose(), [material]);
  return material;
}
