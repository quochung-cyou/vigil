-- Sensor registration: what the cloud keeps from a robot's map document at
-- upload, so a map view places the surveyed sensors without parsing the
-- whole document again (the document itself stays as uploaded).
--
-- registration: the document's SiteRegistration (how the robot's map sits
--   on the site plan), null while it is not placed. A floor plan is drawn
--   in the site plan's own frame and has none.
-- mapped_sensors: the document's own RegisteredSensor list (the robot's
--   registrations), [] for a floor plan.
--
-- The sensor placement item is now the installer's typed survey
-- (SensorPlacementValue). One recorded before as a free report stays in the
-- history, superseded, and the item is open again.
--
-- Both tables force row-level security, which applies to their owner too:
-- the backfill lifts it for this transaction only, and puts it back.
--
-- Not yet run against existing rows: the tests migrate empty databases, and
-- production had 0 site maps and 0 commissioning items at the last
-- pre-check. The pre-check before the deploy that applies this re-counts
-- both (vigil_cloud schema --counts).

alter table site_maps add column if not exists registration jsonb;
alter table site_maps add column if not exists mapped_sensors jsonb not null default '[]';

alter table site_maps no force row level security;
update site_maps
   set registration = nullif(document::jsonb -> 'registration', 'null'::jsonb),
       mapped_sensors = coalesce(document::jsonb -> 'sensors', '[]'::jsonb)
 where format = 'vigil-sitemap/1';
alter table site_maps force row level security;

alter table commissioning_items no force row level security;
update commissioning_items set superseded = true
 where category = 'SensorPlacement' and not superseded and not (value ? 'headingDeg');
alter table commissioning_items force row level security;
