/** Each kind of Vigil device in plain words, with its icon (vigil-contract DeviceKind). */
import type { DeviceKind } from '@/data/contract';
import type { IconName } from '@/ui/icons/glyphs';

export const KIND_WORDS: Record<DeviceKind, { name: string; icon: IconName; what: string }> = {
  Gateway: {
    name: 'Gateway',
    icon: 'cloud',
    what: 'One for the whole home. The other devices reach Vigil Cloud through it.',
  },
  Robot: { name: 'Robot', icon: 'robot', what: 'Maps the apartment, then checks on the resident.' },
  RoomNode: {
    name: 'Room sensor',
    icon: 'sensor',
    what: 'On the ceiling: notices falls, getting out of bed and breathing.',
  },
  Pendant: {
    name: 'Call pendant',
    icon: 'bell',
    what: 'Optional: the resident presses it to call for help.',
  },
  // Parts of the room sensor (vigil-contract DeviceKind): never paired on their own.
  CeilingRadar: {
    name: 'Ceiling radar',
    icon: 'sensor',
    what: 'Part of the room sensor, above the bed; it pairs with it.',
  },
  EcallReceiver: {
    name: 'Call receiver',
    icon: 'bell',
    what: 'Part of the room sensor; it pairs with it.',
  },
};
