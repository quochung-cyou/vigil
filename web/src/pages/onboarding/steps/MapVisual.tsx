/**
 * Beside the mapping and review steps: the apartment in view as its robot
 * mapped it, or the home's miniature while no apartment has a map. In the
 * review step objects can be picked (`?obj=`), and the task column shows
 * what the robot measured of the one picked.
 */
import { useSearchParams } from 'react-router';
import { HomeMiniature } from '../HomeMiniature';
import type { Wizard } from '../useWizard';
import { ApartmentMap } from './ApartmentMap';
import { useMapInView } from './mapInView';

export function MapVisual({ w, caption, pick }: { w: Wizard; caption: string; pick: boolean }) {
  const { apartment } = useMapInView(w);
  const [params, setParams] = useSearchParams();
  if (!w.site) return null;
  if (!apartment || !(apartment.draftMap ?? apartment.map))
    return <HomeMiniature w={w} site={w.site} caption={caption} />;
  const select = (id: string) => {
    const p = new URLSearchParams(params);
    p.set('obj', id);
    setParams(p, { replace: true });
  };
  return (
    <ApartmentMap
      w={w}
      a={apartment}
      selected={pick ? params.get('obj') : null}
      onSelect={pick ? select : undefined}
      caption={
        pick
          ? `${apartment.label}: amber objects are the ones the robot is not sure of. Click one to see what it measured.`
          : `${apartment.label} as its robot mapped it. Drag to turn it; scroll to zoom.`
      }
    />
  );
}
