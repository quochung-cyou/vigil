/**
 * Labels in the building, through the stage kit's one label layer
 * (scene/labels): each apartment's number above its door with the headline
 * of its open alarm episode, as the room node recorded it
 * (data/home/episodes; tone and caption, never colour alone), and the names of the
 * shared rooms while the camera frames the whole floor. The layer keeps them
 * out of the panels' measured insets and lets an open alarm win a slot
 * (visual-audit item 15: no badges over panels).
 */
import { memo, useMemo } from 'react';
import type { AlarmEpisode, SpaceRole, WingApartment, WingRecording } from '@/data/contract';
import { homeEpisodes, mostUrgentAt, openHeadlineOf } from '@/data/home/episodes';
import { useWingViewStore } from '@/data/home/wingViewStore';
import { usePlaybackTime } from '@/data/store/hooks';
import { EVENT_KIND_LABEL } from '@/dashboard/alarms/severity';
import { centroid } from '@/lib/geometry2d';
import type { Vec2 } from '@/lib/vec';
import { StageLabel, type LabelTone } from '@/scene/labels/LabelLayer';

/** Height of the door labels above the floor, metres. */
const DOOR_LABEL_Z = 2.7;
/** Room names float above head height, so they never sit on a person [D]. */
const ROOM_LABEL_Z = 1.9;

const ROOM_NAME: Partial<Record<SpaceRole, string>> = {
  Lounge: 'Lounge',
  Dining: 'Dining',
  NurseStation: 'Nurse station',
  StaffRoom: 'Staff room',
  Utility: 'Utility',
  Entrance: 'Entrance',
};

function DoorLabel({ apt, episodes }: { apt: WingApartment; episodes: readonly AlarmEpisode[] }) {
  const t = usePlaybackTime(1);
  const head = openHeadlineOf(episodes, apt.residentId, t);
  const tone: LabelTone = !head ? 'default' : head.severity === 'Alarm' ? 'alert' : 'accent';
  return (
    <StageLabel
      position={[apt.door[0], apt.door[1], DOOR_LABEL_Z]}
      title={`Room ${apt.number}`}
      caption={head ? EVENT_KIND_LABEL[head.kind] : apt.name}
      tone={tone}
      priority={head ? (head.severity === 'Alarm' ? 4 : 3) : 1}
    />
  );
}

export const HomeLabels = memo(function HomeLabels({ wing }: { wing: WingRecording }) {
  const episodes = useMemo(() => homeEpisodes(wing), [wing]);
  const rooms = useMemo(
    () =>
      wing.spaces
        .filter((s) => s.apartmentId === null && ROOM_NAME[s.role] && s.roomId !== 'corridor')
        .flatMap((s) => {
          const room = wing.layout.rooms.find((r) => r.id === s.roomId);
          return room ? [{ id: room.id, name: room.name || (ROOM_NAME[s.role] ?? ''), at: centroid(room.polygon) }] : [];
        }),
    [wing],
  );
  return (
    <>
      {wing.apartments.map((apt) => (
        <DoorLabel key={apt.id} apt={apt} episodes={episodes} />
      ))}
      <RoomNames rooms={rooms} episodes={episodes} />
    </>
  );
});

/**
 * Names of the shared rooms, only while the camera frames the whole floor
 * (overview, or follow with nothing to follow): zoomed into an apartment
 * they would only clutter the view.
 */
function RoomNames({ rooms, episodes }: { rooms: readonly { id: string; name: string; at: Vec2 }[]; episodes: readonly AlarmEpisode[] }) {
  const t = usePlaybackTime(1);
  const mode = useWingViewStore((s) => s.mode);
  const wholeFloor = mode === 'overview' || (mode === 'follow' && mostUrgentAt(episodes, t) === null);
  if (!wholeFloor) return null;
  return (
    <>
      {rooms.map((r) => (
        <StageLabel key={r.id} position={[r.at[0], r.at[1], ROOM_LABEL_Z]} title={r.name} tone="muted" priority={0} />
      ))}
    </>
  );
}
