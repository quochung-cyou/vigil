/**
 * The home being set up, in 3D, beside every step: the organisation page's
 * miniature (scene/tenant) in its onboarding light: dark while set up,
 * amber while its map is reviewed and it is commissioned, lit once live.
 * An apartment is a block unless it has an imported floor plan (the only
 * map format the miniature draws so far, careHomes.ts).
 */
import { useMemo } from 'react';
import { useNavigate } from 'react-router';
import type { SiteView } from '@/data/contract';
import { useHomes } from '@/pages/tenants/useHomes';
import { ONBOARDING_LENS } from '@/scene/tenant/careHomes';
import { CareHomesScene } from '@/scene/tenant/CareHomesScene';
import type { Wizard } from './useWizard';
import styles from './Wizard.module.css';

export function HomeMiniature({
  w,
  site,
  caption,
}: {
  w: Wizard;
  site: SiteView;
  caption: string;
}) {
  const list = useMemo(() => [site], [site]);
  const homes = useHomes(w.org, list, ONBOARDING_LENS);
  const empty = w.apartments.length === 0;
  const navigate = useNavigate();
  return (
    <figure className={styles.visual}>
      <div className={styles.stage}>
        {empty ? (
          <p className={styles.stageEmpty}>Your home appears here as you add apartments.</p>
        ) : (
          <CareHomesScene
            homes={homes}
            card
            onSelect={(id) => void navigate(`/t/${w.org.slug}/s/${id}`)}
            label={`${site.name} as Vigil knows it so far: one block per apartment, lit by how far each is set up`}
          />
        )}
      </div>
      <figcaption className={styles.caption}>{caption}</figcaption>
    </figure>
  );
}
