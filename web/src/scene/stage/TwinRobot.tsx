/** The robot in the twin, posed from the feed, with its head radar while it checks the resident. */
import type { StaticWorld } from '@/data/feeds/Feed';
import { isRobotSensor } from '@/data/store/selectors';
import { useSceneFrame } from '@/scene/frame/sceneFrameContext';
import { Robot } from '@/scene/robot/Robot';
import { poseFromState, type Scalar } from '@/scene/robot/robotPose';
import { HeadRadar } from '@/scene/sensors/HeadRadar';

/** What a page changes on the twin's robot: its exploded view (the System page opens it). */
export interface TwinRobotExtras {
  explode?: Scalar;
}

export function TwinRobot({
  world,
  sensors,
  explode,
}: { world: StaticWorld; sensors: boolean } & TwinRobotExtras) {
  const frame = useSceneFrame();
  const radar = world.sensors.find((s) => isRobotSensor(s) && s.kind === 'Radar60GHz');
  return (
    <Robot
      spec={world.robot}
      explode={explode}
      pose={() => {
        const robot = frame.current?.robot;
        return robot ? poseFromState(robot) : null;
      }}
      headChildren={
        radar ? (
          // Mounted for the session; the sensors layer only shows or hides it.
          <group visible={sensors}>
            <HeadRadar sensor={radar} />
          </group>
        ) : null
      }
    />
  );
}
