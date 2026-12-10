/**
 * Perception: what the room node's camera model sees and how well, every
 * number from the scorer (perception/report.json, synced by
 * tools/perception/sync_web.py), the night's own perception file and its
 * timing file (the latency over the night). Opens on the night's fall as
 * the camera saw it, then the headline care events, frame-level scores and
 * the model. The real-video result (RealData), the re-score (Rescore), the
 * validation rounds (Validation) and the bathroom notes (OpenGaps) are
 * internal records and are not shown here.
 */
import { useMemo } from 'react';
import type { PerceptionRecording, PerceptionTiming } from '@/data/contract';
import {
  usePerceptionScores,
  useWorldPerception,
  useWorldPerceptionTiming,
} from '@/data/perception/stores';
import type { PerceptionScores } from '@/data/perception/scores';
import { frameLatencies } from '@/data/perception/timing';
import { useStreamStore } from '@/data/renders/streamStore';
import { useFeedStore } from '@/data/store/feedStore';
import { formatCount } from './perceptionView';
import { PageLoading } from '@/app/PageLoading';
import { EmptyState } from '@/ui/EmptyState';
import { PageGrid, PageLayout } from '@/pages/PageLayout';
import { cameraFrameSize } from '@/dashboard/apartment/pov/overlayGeometry';
import { Headline } from './Headline';
import { HeroCamera } from './HeroCamera';
import { ModelCard } from './ModelCard';
import { PostureConfusion } from './PostureConfusion';
import { IouByClass, LatencyCharts, VariantScoresChart } from './ScoreCharts';
import { confusionView, firstMoment, headline, latencyView, variantViews } from './perceptionView';
import styles from './perception.module.css';

/** Night latency histogram bin width, milliseconds. */
const LATENCY_BIN_MS = 10;
const SYNC_COMMAND = 'python3 tools/perception/sync_web.py';

function build(scores: PerceptionScores, night: PerceptionRecording, timing: PerceptionTiming) {
  const views = variantViews(scores);
  const ms = frameLatencies(night, timing);
  const head = headline(scores, views, night, ms);
  return {
    views,
    head,
    shipped: views.indexOf(head.variant),
    confusion: confusionView(scores.eval.postureClasses, head.variant.scores),
    latency: latencyView(ms, LATENCY_BIN_MS),
    moment: firstMoment(night.frames),
  };
}

type View = { ok: true; data: ReturnType<typeof build> } | { ok: false; error: string };

/** The page's derived view; a missing piece in the files is an error shown as such. */
function useView(
  scores: PerceptionScores | null,
  night: PerceptionRecording | null,
  timing: PerceptionTiming | null,
): View | null {
  return useMemo(() => {
    if (!scores || !night || !timing) return null;
    try {
      return { ok: true, data: build(scores, night, timing) };
    } catch (e) {
      return { ok: false, error: e instanceof Error ? e.message : String(e) };
    }
  }, [scores, night, timing]);
}

export function PerceptionPage() {
  const scores = usePerceptionScores();
  const night = useWorldPerception();
  const timing = useWorldPerceptionTiming();
  const startClockS = useFeedStore((s) => s.world?.meta.startClockS ?? 0);
  const stream = useStreamStore((s) => s.manifest);
  const view = useView(scores.manifest, night.recording, timing.timing);

  if (scores.status === 'absent') {
    return (
      <EmptyState
        icon="eye"
        title="The perception scores are not in this build"
        code={SYNC_COMMAND}
      >
        Run this from the repository root, then reload.
      </EmptyState>
    );
  }
  if (scores.status === 'error') {
    return (
      <EmptyState
        icon="eye"
        title="The perception scores could not be read"
        code={scores.error ?? ''}
      />
    );
  }
  if (night.status === 'absent' || night.status === 'error') {
    return (
      <EmptyState
        icon="eye"
        title="The night's perception is not available"
        code={night.error ?? undefined}
      >
        The page scores the camera model on the recording the site plays.
      </EmptyState>
    );
  }
  if (timing.status === 'absent' || timing.status === 'error') {
    return (
      <EmptyState
        icon="eye"
        title="The night's perception timing is not available"
        code={timing.error ?? undefined}
      >
        The latency figures are read from the timing file beside the night's perception.
      </EmptyState>
    );
  }
  if (!view || !scores.manifest || !night.recording) {
    return <PageLoading label="Loading the perception scores" />;
  }
  if (!view.ok) {
    return <EmptyState icon="eye" title="The perception scores are incomplete" code={view.error} />;
  }

  const s = scores.manifest;
  const n = night.recording;
  const { views, head, shipped, confusion, latency, moment } = view.data;
  let cameraHeight: number | null = null;
  if (stream) {
    try {
      cameraHeight = cameraFrameSize(n.spec, stream).height;
    } catch {
      cameraHeight = null;
    }
  }
  return (
    <div className={styles.backdrop}>
      <PageLayout
        eyebrow="Room-node camera"
        heading="What the camera sees"
        lead={`VigilNet ${head.variant.label}: ${formatCount(Number(n.spec.params))} parameters, one CPU thread, ${n.spec.rateHz} frames a second. Scored on simulated frames it never trained on; ground truth only grades.`}
      >
        <PageGrid columns="2-1">
          {moment ? (
            <HeroCamera
              night={n}
              timing={timing.timing}
              moment={moment}
              startClockS={startClockS}
            />
          ) : (
            <EmptyState compact icon="eye" title="Nobody left the bed in this recording" />
          )}
          <Headline data={head} cpu={s.eval.cpu} />
        </PageGrid>
        <PageGrid columns="1-1">
          <div className={styles.panel}>
            <IouByClass views={views} shipped={shipped} />
          </div>
          <div className={styles.panel}>
            <VariantScoresChart views={views} shipped={shipped} />
          </div>
        </PageGrid>
        <PageGrid columns="1-1">
          <div className={styles.panel}>
            <PostureConfusion view={confusion} variant={head.variant.label} />
          </div>
          <div className={`${styles.panel} ${styles.stack}`}>
            <LatencyCharts
              views={views}
              shipped={shipped}
              night={latency}
              cpu={s.eval.cpu}
              binMs={LATENCY_BIN_MS}
            />
          </div>
        </PageGrid>
        <PageGrid>
          <ModelCard spec={s.eval.spec} scores={s} views={views} cameraHeight={cameraHeight} />
        </PageGrid>
      </PageLayout>
    </div>
  );
}
