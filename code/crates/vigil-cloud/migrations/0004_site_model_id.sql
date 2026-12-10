-- The site model's id for each apartment: the id the home's one site config
-- gives it (for the Demo tenant the simulated apartment, e.g. apt-3). It is
-- the one link from a cloud apartment to its 3D Twin and to the building's
-- rooms; nothing else matches apartments by label or position.

alter table apartments add column if not exists site_model_id text;

create unique index if not exists apartments_site_model_id
    on apartments (site_id, site_model_id)
    where site_model_id is not null;
