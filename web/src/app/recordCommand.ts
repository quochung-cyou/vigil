/**
 * How to (re)generate the replayed recordings, shown when one is missing. Run from `web/`.
 * One run of the whole home writes them all (the wing's night, each apartment's night
 * with its perception); the site gets their gzip copies.
 */
export const RECORD_COMMAND =
  'cd ../code && cargo run --release -p vigil-wing --bin vigil_wing_record -- --date 2026-11-11 --out-dir target/home --site-dir ../web/public/recordings';
