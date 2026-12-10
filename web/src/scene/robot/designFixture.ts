/**
 * The shipped hardware export, for tests: the robot drawn in tests is the
 * design the website publishes (public/hardware/robot.json), not a hand-made
 * fixture.
 */
import robotText from '../../../public/hardware/robot.json?raw';
import type { HardwareExport, RobotGeometry } from '@/data/contract';
import { parseHardware } from '@/data/hardware/hardwareExport';

export const designHardware: HardwareExport = parseHardware(JSON.parse(robotText) as unknown);
export const designGeometry: RobotGeometry = designHardware.geometry;
