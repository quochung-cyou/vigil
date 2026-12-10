/**
 * The devices the Hardware page's Inside panel offers (its "Device" control),
 * in their order. Each must have parts in the published assembly
 * (deviceOptions.test.ts). The walker hitch kit went with the walker-delivery
 * descope (2026-11-15): vigil-hw no longer exports it, so it is not offered.
 */
export type DeviceId = 'robot' | 'room-node' | 'ceiling-radar' | 'pendant';

export const DEVICE_OPTIONS: readonly { value: DeviceId; label: string }[] = [
  { value: 'robot', label: 'Robot' },
  { value: 'room-node', label: 'Room node' },
  { value: 'ceiling-radar', label: 'Ceiling radar' },
  { value: 'pendant', label: 'Pendant' },
];
