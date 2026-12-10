/**
 * Which device of the standard installation an id names. A single-apartment
 * recording uses the installation's own ids (`ceiling-node-1`, `robot`); apartment
 * N of a home run renames them `ceiling-node-N` and `robot-N` (vigil-world
 * `world::device_id`). Code that means "the robot" or "the room node" asks here
 * instead of comparing ids.
 *
 * Interim: this reads the role from the id scheme. HARDWARE's hardware-9a
 * (2ee26cb) writes each device's `kind` (vigil_hw::devices) into a recording's
 * `devices`, so the regenerated recordings carry it. Queued right after the
 * stage-1 landing: this takes the recording's device records and reads `kind`,
 * and the id patterns go. Every caller then needs those records in scope, and
 * the QNX HIL's pinned night predates `kind`.
 */
export type DeviceRole = 'ceiling-node' | 'robot';

/** The role of a device id (a sensor's `device`, an event's `source`), or null (staff-app, …). */
export function deviceRole(id: string): DeviceRole | null {
  if (/^ceiling-node-\d+$/.test(id)) return 'ceiling-node';
  if (/^robot(?:-\d+)?$/.test(id)) return 'robot';
  return null;
}
