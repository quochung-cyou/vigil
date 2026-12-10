import { postureSourceKind } from '@/data/home/wingDerive';
import { Badge } from '@/ui/Badge';

/**
 * What fed the room nodes' care engines in this recording, said plainly:
 * the camera perception model, or the simulator's true states
 * (meta.postureSource).
 */
export function PostureSourceBadge({ source }: { source: string }) {
  const kind = postureSourceKind(source);
  return kind === 'camera' ? (
    <Badge tone="good" size="sm" title={source}>
      Posture: camera perception
    </Badge>
  ) : (
    <Badge tone="neutral" size="sm" title={source}>
      Posture: simulator truth
    </Badge>
  );
}
