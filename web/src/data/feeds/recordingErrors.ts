export type RecordingErrorKind = 'not-found' | 'network' | 'invalid' | 'version';

/** Why a recording could not be used; `kind` lets the UI explain what to do next. */
export class RecordingError extends Error {
  readonly kind: RecordingErrorKind;
  readonly url: string | null;

  constructor(kind: RecordingErrorKind, message: string, url: string | null = null) {
    super(message);
    this.name = 'RecordingError';
    this.kind = kind;
    this.url = url;
  }
}

export function isRecordingError(error: unknown): error is RecordingError {
  return error instanceof RecordingError;
}
