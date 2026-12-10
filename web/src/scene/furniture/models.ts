import type { ComponentType } from 'react';
import type { FurnitureKind } from '@/data/contract';
import { Armchair } from './Armchair';
import { Bed } from './Bed';
import { DiningChair } from './DiningChair';
import { FloorLamp } from './FloorLamp';
import type { ModelProps } from './modelProps';
import { Nightstand } from './Nightstand';
import { Plant } from './Plant';
import { RobotDock } from './RobotDock';
import { Sink } from './Sink';
import { Sofa } from './Sofa';
import { Table } from './Table';
import { Toilet } from './Toilet';
import { Walker } from './Walker';
import { Wardrobe } from './Wardrobe';
import { Wheelchair } from './Wheelchair';

/** One model per kind; TypeScript keeps this exhaustive when the contract adds a kind. */
export const FURNITURE_MODELS: Record<FurnitureKind, ComponentType<ModelProps>> = {
  Bed,
  Nightstand,
  Armchair,
  Wheelchair,
  Walker,
  Wardrobe,
  Table,
  DiningChair,
  Sofa,
  Toilet,
  Sink,
  Plant,
  FloorLamp,
  RobotDock,
};

/** Kinds the perception model reports as objects (shown with a detection cuboid). */
export const DETECTED_KINDS: ReadonlySet<FurnitureKind> = new Set<FurnitureKind>([
  'Bed',
  'Armchair',
  'Wheelchair',
  'Walker',
  'Sofa',
  'Toilet',
  'DiningChair',
]);
