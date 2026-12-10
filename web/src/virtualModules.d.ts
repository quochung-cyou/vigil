/**
 * Modules the build generates (web/vite/*). The shape mirrors
 * web/vite/componentStatus.ts (that file runs in node, so the app cannot import it).
 */
declare module 'virtual:component-status' {
  /** Mirrors ComponentStatus in web/vite/componentStatus.ts. */
  const status: {
    checked: boolean;
    rows: { area: string; status: string; crates: string[] }[];
    binaries: Record<string, string>;
    crates: string[];
  };
  export default status;
}
