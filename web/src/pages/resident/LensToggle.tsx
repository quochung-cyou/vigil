/**
 * Care staff or family: two lenses of the one resident view (docs/SITE_MAP.md).
 * Switching keeps the moment; the URL carries the lens (`?lens=family`).
 */
import { useSearchParams } from 'react-router';
import { RESIDENT_LENSES, type ResidentLens } from '@/app/paths';
import { usePlaybackStore } from '@/data/store/playbackStore';
import { SegmentedControl } from '@/ui/SegmentedControl';

const LABEL: Record<ResidentLens, string> = { staff: 'Care staff', family: 'Family' };

export function LensToggle({ lens }: { lens: ResidentLens }) {
  const [params, setParams] = useSearchParams();
  return (
    <SegmentedControl<ResidentLens>
      label="Who is looking"
      size="sm"
      value={lens}
      onChange={(next) => {
        const q = new URLSearchParams(params);
        if (next === 'family') q.set('lens', 'family');
        else q.delete('lens');
        q.set('t', usePlaybackStore.getState().t.toFixed(1));
        setParams(q, { replace: true });
      }}
      options={RESIDENT_LENSES.map((l) => ({ value: l, label: LABEL[l] }))}
    />
  );
}
