import type { LightMode, RobotMode } from '@/data/contract';

export const ROBOT_MODE_LABEL: Record<RobotMode, string> = {
  Docked: 'Docked',
  Navigating: 'On the way',
  FetchingAid: 'Bringing the walker',
  AtBedside: 'At the bedside',
  Responding: 'With the resident',
  Waiting: 'Waiting nearby',
  Returning: 'Returning to dock',
};

export const LIGHT_LABEL: Record<LightMode, string> = {
  Off: 'Light off',
  AmberPath: 'Amber path light',
  Attention: 'Attention light',
  Talking: 'Talking',
};
