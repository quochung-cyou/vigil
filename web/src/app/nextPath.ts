/**
 * Where to go after signing in (`?next=`): only a path inside this app
 * ("/pair?…", "/t/x/onboarding"), never another site. A value that is not
 * a plain app path is ignored, so a link cannot send someone elsewhere.
 */
export function safeNext(raw: string | null): string | null {
  if (!raw) return null;
  if (!raw.startsWith('/') || raw.startsWith('//')) return null;
  // No backslashes (some browsers read "/\x" as "//x"), no control characters, no scheme.
  if (raw.includes('\\') || [...raw].some((c) => c.charCodeAt(0) < 0x20)) return null;
  const path = raw.split(/[?#]/)[0] ?? '';
  if (path.includes(':')) return null;
  return raw;
}
