/**
 * Severity and event kinds → status tone and wording. Responses that end a
 * risk (staff arrived, resolved) read as good; raised risks use warning or
 * critical; everything else stays neutral.
 */
import type { CareEvent, EventKind, Severity } from '@/data/contract';
import { deviceRole } from '@/data/devices/deviceIds';
import type { Tone } from '@/ui/status';

export const SEVERITY_LABEL: Record<Severity, string> = {
  Info: 'Info',
  Alert: 'Alert',
  Alarm: 'Alarm',
};

export function severityTone(severity: Severity): Tone {
  switch (severity) {
    case 'Alarm':
      return 'critical';
    case 'Alert':
      return 'warning';
    case 'Info':
      return 'neutral';
  }
}

const GOOD_KINDS: ReadonlySet<EventKind> = new Set<EventKind>([
  'StaffArrived',
  'Resolved',
  'RobotBroughtAid',
  'PendantHeardAgain',
  'CareProvisioned',
]);

/** Tone of one event in a feed: severity first, positive outcomes in good. */
export function eventTone(event: CareEvent): Tone {
  if (event.severity === 'Info' && GOOD_KINDS.has(event.kind)) return 'good';
  return severityTone(event.severity);
}

export const EVENT_KIND_LABEL: Record<EventKind, string> = {
  StateChanged: 'State',
  SittingOnBedEdge: 'Bed edge',
  BedExit: 'Bed exit',
  WalkingWithoutAid: 'Walking without aid',
  AidOutOfReach: 'Aid out of reach',
  Fall: 'Fall',
  LongBathroomStay: 'Long bathroom stay',
  RobotDispatched: 'Robot dispatched',
  RobotArrived: 'Robot arrived',
  RobotBroughtAid: 'Aid delivered',
  RobotBreathingCheck: 'Breathing check',
  StaffAcknowledged: 'Acknowledged',
  StaffArrived: 'Staff arrived',
  Resolved: 'Resolved',
  RobotDepthCheck: 'Depth check',
  RobotCameraOpened: 'Camera opened',
  RobotCameraClosed: 'Camera closed',
  AtApartmentDoor: 'At the door',
  LeftApartment: 'Left the apartment',
  ECall: 'E-Call',
  ECallCancelled: 'E-Call cancelled',
  PendantNotHeard: 'Pendant not heard',
  PendantHeardAgain: 'Pendant heard again',
  PendantLowBattery: 'Pendant battery low',
  AudioCallOpened: 'Audio call opened',
  AudioCallClosed: 'Audio call closed',
  RobotStoodDown: 'Robot stood down',
  RobotSafetyStop: 'Robot safety stop',
  CareNotProvisioned: 'Care plan not provisioned',
  CareProvisioned: 'Care plan provisioned',
};

/** Source ids → readable names. Unknown sources are shown as they are. */
export function sourceLabel(source: string): string {
  if (deviceRole(source) === 'robot') return 'Robot';
  if (source === 'staff-app') return 'Staff app';
  if (source.startsWith('ceiling-node')) return 'Ceiling node';
  return source;
}
