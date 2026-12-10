/**
 * Whether resolving a call needs the post-fall checks (NICE QS86 statements
 * 4–6): its episode raised a fall, whatever its headline (`AlarmView.fell`,
 * read off the room node's raises). The room node refuses to resolve such an
 * episode without them (vigil-care `Episode::fell`, `resolve_refusal`), so
 * the staff app's form follows the raises, never the headline (ledger N-62).
 */
import type { AlarmView } from '@/data/contract';

export function needsPostFallChecks(alarm: Pick<AlarmView, 'fell' | 'headlineKind'>): boolean {
  return alarm.fell;
}
