-- Insights: what each room node reports (live status card, finished nights)
-- and the care-plan suggestions the cloud computes over a resident's nights
-- (vigil-insights). Resident and apartment ids in the stored documents are
-- the cloud's own; the devices never know who lives in the apartment.

create table status_cards (
    apartment_id uuid primary key references apartments (id) on delete cascade,
    tenant_id uuid not null references tenants (id) on delete cascade,
    card jsonb not null,
    at timestamptz not null
);

create table night_reports (
    tenant_id uuid not null references tenants (id) on delete cascade,
    apartment_id uuid not null references apartments (id) on delete cascade,
    resident_id uuid not null references residents (id),
    night text not null check (night ~ '^\d{4}-\d{2}-\d{2}$'),
    summary jsonb not null,
    timeline jsonb not null,
    at timestamptz not null,
    primary key (resident_id, night)
);

create table risk_suggestions (
    id text primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    resident_id uuid not null references residents (id),
    suggestion jsonb not null,
    created_at timestamptz not null
);

do $$
declare t text;
begin
    foreach t in array array['status_cards', 'night_reports', 'risk_suggestions']
    loop
        execute format('alter table %I enable row level security', t);
        execute format('alter table %I force row level security', t);
        execute format('create policy tenant_isolation on %I using (tenant_id = current_tenant()) '
                       'with check (tenant_id = current_tenant())', t);
    end loop;
end $$;
