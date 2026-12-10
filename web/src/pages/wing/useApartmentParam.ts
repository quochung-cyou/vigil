import { useEffect } from 'react';
import { useSearchParams } from 'react-router';
import type { WingRecording } from '@/data/contract';
import { useWingViewStore } from '@/data/home/wingViewStore';
import { APARTMENT_PARAM, apartmentNamed } from '@/app/paths';

/**
 * `?apt=` of a care-home link (app/paths): the building opens on that
 * apartment, named by id ("apt-3") or number ("3"), as the Ward's `?room=`
 * once opened zoomed into a room. Applied once the wing is loaded and
 * whenever the link changes; the visitor's choices afterwards are theirs.
 */
export function useApartmentParam(wing: WingRecording | null): void {
  const [params] = useSearchParams();
  const asked = params.get(APARTMENT_PARAM);
  useEffect(() => {
    if (!wing || asked === null) return;
    const id = apartmentNamed(wing, asked);
    if (id) useWingViewStore.getState().selectApartment(id);
  }, [wing, asked]);
}
