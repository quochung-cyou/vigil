/** A recording's ceiling-camera clips (`renders/stream/<recording id>/stream.json`, `streamPathFor`), loaded once per URL if present. */
import { createManifestStore } from './manifestStore';
import { parseStream } from './streamManifest';

export const useStreamStore = createManifestStore(parseStream);
