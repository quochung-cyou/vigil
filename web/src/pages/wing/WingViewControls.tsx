import type { WingRecording } from '@/data/contract';
import { useWingViewStore, type WingViewMode } from '@/data/home/wingViewStore';
import { BodyStyleControl } from '@/scene/people/points/BodyStyleControl';
import { SegmentedControl } from '@/ui/SegmentedControl';
import styles from './wing.module.css';

/** Overview / follow the alarm, plus the chosen apartment while one is shown. */
export function WingViewControls({ wing }: { wing: WingRecording }) {
  const mode = useWingViewStore((s) => s.mode);
  const apartmentId = useWingViewStore((s) => s.apartmentId);
  const { setMode } = useWingViewStore.getState();
  const apt = wing.apartments.find((a) => a.id === apartmentId);
  const options: { value: WingViewMode; label: string }[] = [
    { value: 'overview', label: 'Overview' },
    { value: 'follow', label: 'Follow alarms' },
  ];
  if (apt) options.push({ value: 'apartment', label: apt.name });
  return (
    <div className={styles.controls}>
      <SegmentedControl<WingViewMode>
        label="Camera"
        value={mode}
        onChange={(m) => {
          if (m !== 'apartment') setMode(m);
        }}
        options={options}
      />
      <BodyStyleControl inline />
    </div>
  );
}
