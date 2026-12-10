/** Visual gains of the physics view; both are labelled wherever they are drawn. */

/** The chest point cloud rises by breathM × this (a 6 mm breath is invisible at room scale). */
export const BREATH_EXAGGERATION = 8;

/** The floating trace draws this many metres of height per metre of chest motion (6 mm → 18 cm). */
export const TRACE_GAIN = 30;

/** Seconds of history in the floating trace. */
export const TRACE_WINDOW_S = 20;
