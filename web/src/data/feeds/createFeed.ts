import type { FeedConfig } from '@/data/config';
import type { Feed } from './Feed';
import { ReplayFeed } from './ReplayFeed';
import { requireListed, siteRecordingName } from './siteFiles';

/**
 * The recorded scenario. There is no live 3D stream: in the product no
 * images or body poses leave a site; live care data (events, alarms,
 * breathing, device health) comes from Vigil Cloud's change feed
 * (data/api), not from this feed.
 *
 * A site recording plays only as recordings/manifest.json lists it (its
 * JSON's sha256); a VITE_VIGIL_RECORDING_URL outside the site's recordings is
 * the developer's own file and plays as it is.
 */
export function createFeed(config: FeedConfig): Feed {
  const name = siteRecordingName(config.recordingUrl);
  return new ReplayFeed({
    source: config.recordingUrl,
    expectedSha256: name ? () => requireListed(name, 'The recording') : undefined,
  });
}
