/** Every furniture model is drawn in its canonical frame from these three sizes (metres). */
export interface ModelProps {
  /** Across the front. */
  w: number;
  /** Front (−y) to back (+y). */
  d: number;
  /** Height. */
  h: number;
}
