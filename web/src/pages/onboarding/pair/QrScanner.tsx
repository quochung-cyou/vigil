/**
 * Scan a device sticker with this phone's or laptop's camera. The rear
 * camera where there is one; frames are read about seven times a second
 * [D] (enough to feel instant, light on a phone's battery) until a Vigil
 * label is in view. Other QR codes are named as such and scanning goes on.
 * The camera is released as soon as the scanner closes.
 */
import { useEffect, useRef, useState } from 'react';
import { parseClaimQr, type ClaimLabel } from '../claimQr';
import { cameraErrorWords, frameReader } from './qrDecoder';
import styles from '../Wizard.module.css';

const FRAME_MS = 150;

type Phase =
  { kind: 'starting' } | { kind: 'scanning'; other: boolean } | { kind: 'error'; words: string };

export function QrScanner({
  onLabel,
  onClose,
}: {
  onLabel: (label: ClaimLabel) => void;
  onClose: () => void;
}) {
  const video = useRef<HTMLVideoElement>(null);
  const [phase, setPhase] = useState<Phase>({ kind: 'starting' });
  const found = useRef(onLabel);
  useEffect(() => {
    found.current = onLabel;
  }, [onLabel]);

  useEffect(() => {
    let stream: MediaStream | null = null;
    let timer: ReturnType<typeof setTimeout> | null = null;
    let stopped = false;
    const start = async () => {
      if (!navigator.mediaDevices?.getUserMedia) {
        setPhase({ kind: 'error', words: cameraErrorWords(new DOMException('', 'NotFoundError')) });
        return;
      }
      try {
        stream = await navigator.mediaDevices.getUserMedia({
          video: { facingMode: { ideal: 'environment' } },
          audio: false,
        });
        if (stopped) return;
        const v = video.current;
        if (!v) return;
        v.srcObject = stream;
        await v.play();
        const { read } = await frameReader();
        if (stopped) return;
        setPhase({ kind: 'scanning', other: false });
        const tick = async () => {
          if (stopped) return;
          const text = await read(v).catch(() => null);
          if (stopped) return;
          if (text) {
            const label = parseClaimQr(text);
            if (label) {
              found.current(label);
              return;
            }
            setPhase({ kind: 'scanning', other: true });
          }
          timer = setTimeout(() => void tick(), FRAME_MS);
        };
        void tick();
      } catch (e) {
        if (!stopped) setPhase({ kind: 'error', words: cameraErrorWords(e) });
      }
    };
    void start();
    return () => {
      stopped = true;
      if (timer) clearTimeout(timer);
      stream?.getTracks().forEach((t) => t.stop());
    };
  }, []);

  return (
    <div className={styles.scanner}>
      <div className={styles.viewfinder}>
        <video ref={video} className={styles.video} muted playsInline aria-label="Camera view" />
        <div className={styles.frame} aria-hidden />
        <p className={styles.scanHint} role="status">
          {phase.kind === 'starting'
            ? 'Opening the camera…'
            : phase.kind === 'error'
              ? phase.words
              : phase.other
                ? 'That QR code is not a Vigil sticker. Point at the sticker on the device.'
                : 'Point the camera at the QR code on the device’s sticker.'}
        </p>
      </div>
      <button type="button" className={styles.secondary} onClick={onClose}>
        Close the camera
      </button>
    </div>
  );
}
