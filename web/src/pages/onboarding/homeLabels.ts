/**
 * Apartment names for the home step: new apartments continue the home's
 * numbering under the name the manager chose ("Room 9", "Room 10", ...).
 */

/** Labels for `count` new apartments continuing the home's numbering ("Room 9", "Room 10", …). */
export function nextLabels(existing: readonly string[], prefix: string, count: number): string[] {
  const p = prefix.trim();
  const re = new RegExp(`^${p.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\s*(\\d+)$`, 'i');
  const used = existing
    .map((l) => re.exec(l.trim())?.[1])
    .filter((n): n is string => n !== undefined);
  const start = used.reduce((m, n) => Math.max(m, Number(n)), 0) + 1;
  return Array.from({ length: count }, (_, i) => `${p} ${start + i}`);
}
