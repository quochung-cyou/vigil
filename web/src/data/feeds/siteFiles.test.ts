import { afterEach, describe, expect, it, vi } from 'vitest';
import type { SiteFileEntry } from '@/data/contract';
import { entrySourceSha256, fetchSiteFiles, parseSiteFiles, recordingFileNames } from './siteFiles';

const FULL = 'a'.repeat(64); // the run's full JSON
const SITE = 'b'.repeat(64); // its keyframed site copy
const OTHER = 'c'.repeat(64);

const entry = (over: Partial<SiteFileEntry> = {}): SiteFileEntry => ({
  sha256: SITE,
  jsonBytes: 1000,
  generator: 'vigil-wing 0.1.0',
  command: 'vigil_wing_record',
  commit: 'f6b47c4',
  inputs: {},
  ...over,
});

/** The site folder's manifest as update_manifest writes it. */
const manifest = (files: Record<string, SiteFileEntry>) => ({
  about: 'Every generated file in this folder',
  files,
});

const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), { status, headers: { 'content-type': 'application/json' } });

async function gzip(text: string): Promise<Uint8Array<ArrayBuffer>> {
  const stream = new Blob([text]).stream().pipeThrough(new CompressionStream('gzip'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

/** Serve `routes` (URL suffix -> response) as the global fetch; anything else is 404. */
function serve(routes: Record<string, () => Response>) {
  const fetchMock = vi.fn((url: string) => {
    const hit = Object.keys(routes).find((suffix) => url.endsWith(suffix));
    return Promise.resolve(hit ? routes[hit]!() : new Response('', { status: 404 }));
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe('site files manifest', () => {
  it('reads the entries by file name', () => {
    const files = parseSiteFiles(
      manifest({ 'wing_night_apt-1.json.gz': entry({ sourceSha256: FULL }) }),
    );
    expect(files.get('wing_night_apt-1.json.gz')?.sourceSha256).toBe(FULL);
  });

  it("reads an entry without a commit (a draft run's): no reader needs it", () => {
    // A draft run's entry ("draft": true, no commit) never reaches the site (vigil-contract
    // publish_refusal); the readers here use sha256 and sourceSha256 alone.
    const draft: SiteFileEntry = {
      sha256: SITE,
      jsonBytes: 1000,
      sourceSha256: FULL,
      generator: 'vigil-wing 0.1.0',
      command: 'vigil_wing_record --draft',
      draft: true,
      inputs: {},
    };
    const got = parseSiteFiles(manifest({ 'wing_night_apt-1.json.gz': draft })).get(
      'wing_night_apt-1.json.gz',
    );
    expect(got?.commit).toBeUndefined();
    expect(got?.draft).toBe(true);
    expect(entrySourceSha256(got!)).toBe(FULL);
    expect(parseSiteFiles(manifest({ 'a.json': entry() })).get('a.json')?.draft).toBeUndefined();
  });

  it('refuses a manifest whose hashes are not sha256', () => {
    expect(() => parseSiteFiles(manifest({ 'x.json.gz': entry({ sha256: 'site' }) }))).toThrow(
      /sha256/,
    );
    expect(() =>
      parseSiteFiles(manifest({ 'x.json.gz': entry({ sourceSha256: 'full' }) })),
    ).toThrow(/sourceSha256/);
    expect(() => parseSiteFiles({ about: 'x' })).toThrow(/no files/);
  });

  it("names a reduced copy's source, and a full file itself", () => {
    expect(entrySourceSha256(entry({ sourceSha256: FULL }))).toBe(FULL);
    expect(entrySourceSha256(entry({ sha256: FULL }))).toBe(FULL);
  });

  it('treats a missing manifest as listing nothing', async () => {
    const answer = (r: Response) => () => Promise.resolve(r);
    expect((await fetchSiteFiles(answer(new Response('', { status: 404 })))).size).toBe(0);
    const spa = new Response('<html>', { headers: { 'content-type': 'text/html' } });
    expect((await fetchSiteFiles(answer(spa))).size).toBe(0);
    await expect(fetchSiteFiles(answer(new Response('', { status: 500 })))).rejects.toThrow(
      /HTTP 500/,
    );
  });

  it('reads a gzip manifest', async () => {
    const gz = await gzip(JSON.stringify(manifest({ 'wing_night.json.gz': entry() })));
    const files = await fetchSiteFiles(() => Promise.resolve(new Response(gz)));
    expect(files.has('wing_night.json.gz')).toBe(true);
  });

  it("looks a recording up by its site copy's name first", () => {
    expect(recordingFileNames('wing_night_apt-1')).toEqual([
      'wing_night_apt-1.json.gz',
      'wing_night_apt-1.json',
    ]);
  });
});

describe('requireMadeFrom', () => {
  it('accepts a file made from the full JSON behind the site copy, and only that', async () => {
    serve({
      'recordings/manifest.json': () =>
        json(manifest({ 'wing_night_apt-1.json.gz': entry({ sourceSha256: FULL }) })),
    });
    const { requireMadeFrom } = await import('./siteFiles');
    await expect(requireMadeFrom('wing_night_apt-1', FULL, 'the cloud')).resolves.toBeUndefined();
    // The site copy's own hash is not the run's: the old check compared against it.
    await expect(requireMadeFrom('wing_night_apt-1', SITE, 'the cloud')).rejects.toThrow(
      /made from recording b{12}/,
    );
  });

  it('refuses a recording the manifest does not list', async () => {
    serve({ 'recordings/manifest.json': () => json(manifest({})) });
    const { requireMadeFrom } = await import('./siteFiles');
    await expect(requireMadeFrom('night_bed_exit', FULL, 'the robot stream')).rejects.toThrow(
      /not in recordings\/manifest.json/,
    );
  });

  it('fetches the manifest once for every check', async () => {
    const fetchMock = serve({
      'recordings/manifest.json': () => json(manifest({ 'day.json': entry({ sha256: FULL }) })),
    });
    const { requireMadeFrom } = await import('./siteFiles');
    await requireMadeFrom('day', FULL, 'a');
    await requireMadeFrom('day', FULL, 'b');
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});

describe('requireListed', () => {
  it("is the manifest's sha256 of a listed file's JSON (the site copy's, not the run's)", async () => {
    serve({
      'recordings/manifest.json': () =>
        json(manifest({ 'wing_night_apt-3.json.gz': entry({ sourceSha256: FULL }) })),
    });
    const { requireListed } = await import('./siteFiles');
    await expect(requireListed('wing_night_apt-3.json.gz', 'the night')).resolves.toBe(SITE);
  });

  it('refuses a file the manifest does not list', async () => {
    serve({ 'recordings/manifest.json': () => json(manifest({})) });
    const { requireListed } = await import('./siteFiles');
    await expect(
      requireListed('wing_night_apt-3.json.gz', "The apartment's recording"),
    ).rejects.toThrow(
      /The apartment's recording: wing_night_apt-3.json.gz is not in recordings\/manifest.json/,
    );
  });
});

describe('siteRecordingName', () => {
  it("names the site's own recordings and nothing else", async () => {
    const { siteRecordingName } = await import('./siteFiles');
    const { assetUrl } = await import('@/data/config');
    expect(siteRecordingName(assetUrl('recordings/wing_night_apt-1.json.gz'))).toBe(
      'wing_night_apt-1.json.gz',
    );
    expect(siteRecordingName(assetUrl('recordings/manifest.json'))).toBeNull();
    expect(siteRecordingName(assetUrl('recordings/sub/x.json'))).toBeNull();
    expect(siteRecordingName(assetUrl('renders/stream/x/stream.json'))).toBeNull();
    expect(siteRecordingName('https://example.org/recordings/x.json')).toBeNull();
  });
});

describe('the robot stream store', () => {
  const stream = (recordingSha256: string) => ({
    format: 'vigil-robot-stream/1',
    recording: 'wing_night_apt-3',
    recordingSha256,
    depthPeriodS: 0.2,
    depthRangeM: [0.3, 4],
    depth: null,
    silhouette: null,
    head: null,
    cloud: null,
    notes: [],
  });

  async function loadWith(recordingSha256: string) {
    serve({
      'recordings/wing_night_apt-3_robot.json': () => json(stream(recordingSha256)),
      'recordings/manifest.json': () =>
        json(manifest({ 'wing_night_apt-3.json.gz': entry({ sourceSha256: FULL }) })),
    });
    const { useRobotStreamStore } = await import('@/dashboard/apartment/pov/robotStream');
    useRobotStreamStore.getState().load('wing_night_apt-3', true);
    await vi.waitFor(() => expect(useRobotStreamStore.getState().status).not.toBe('loading'));
    return useRobotStreamStore.getState();
  }

  it('shows a stream made from the run behind the site copy', async () => {
    const s = await loadWith(FULL);
    expect(s.error).toBeNull();
    expect(s.status).toBe('ready');
  });

  it('refuses a stream made from another run', async () => {
    const s = await loadWith(OTHER);
    expect(s.status).toBe('error');
    expect(s.error).toMatch(/robot stream was made from recording c{12}/);
  });
});
