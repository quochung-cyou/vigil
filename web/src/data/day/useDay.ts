import { useEffect } from 'react';
import { assetUrl } from '@/data/config';
import { useDayStore } from './dayStore';

/** The 24-hour day file, loaded on first use. */
export function useDay() {
  const status = useDayStore((s) => s.status);
  const day = useDayStore((s) => s.day);
  const error = useDayStore((s) => s.error);
  const load = useDayStore((s) => s.load);
  useEffect(() => {
    void load(assetUrl('recordings/day.json'));
  }, [load]);
  return { status, day, error };
}
