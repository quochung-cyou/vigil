/**
 * A hardware export's text (vigil-hw) as the site shows it, without the
 * design-review notes it keeps for the record: an open item's marker
 * ("(open)", "(open: Neck lift mechanism)"), what waits on a later layout
 * ("… until the pendant board is laid out") and a part's sourcing note
 * ("Source: Digi-Key …"). Every design fact and its [D] mark stays. A text
 * that is only a pending note ("allocation: pendant enclosure pending")
 * leaves no fact, so it gives '' and the caller shows no line. Pure.
 */
export function shownDesignText(s: string): string {
  if (/^\s*[\w -]+:\s*[\w -]*\bpending\s*$/i.test(s)) return '';
  return s
    .replace(/\s*Source: .*$/s, '')
    .replace(/\s*\(open(?::[^)]*)?\)/g, '')
    .replace(
      /\s+until (?:layout places|the [\w-]+ board is laid out|their drawings are laid out)[^;,)[\]]*?(\s*)(?=[;,)[\]]|$)/g,
      '$1',
    )
    .trim();
}
