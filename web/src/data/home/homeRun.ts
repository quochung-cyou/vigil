/**
 * Which recordings are the home run's, by their ids as vigil_wing_record
 * names them (code/crates/vigil-wing/src/output.rs): the wing's own id
 * (`WingMeta.id`) and one per apartment ("wing_night_apt-3"). Kept apart from
 * data/home/apartments, which loads the recordings, so the playback bar (on
 * every page) can tell a run's recordings without pulling that in.
 */
import type { WingApartment, WingRecording } from '@/data/contract';

/** Id of the showcase home run (`WingMeta.id`). */
export const HOME_RUN_ID = 'wing_night';

/** The apartment of `wing` a recording belongs to, if it is one of its run's. */
export function apartmentOf(
  wing: WingRecording,
  recordingId: string | null | undefined,
): WingApartment | undefined {
  const prefix = `${wing.meta.id}_`;
  if (!recordingId?.startsWith(prefix)) return undefined;
  const id = recordingId.slice(prefix.length);
  return wing.apartments.find((a) => a.id === id);
}
