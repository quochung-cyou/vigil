-- Commissioning and the post-fall record.
--
-- commissioning_items: one row per supplied value of a data category
-- (DataCategory in vigil-contract cloud.rs) for one scope (site, apartment,
-- resident, device or release). A newer value for the same category and
-- scope supersedes the older one; sign-off is per value.
-- post_fall_records: the checks staff recorded when resolving a fall.

create table commissioning_items (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    site_id uuid not null references sites (id) on delete cascade,
    category text not null,
    scope_id text not null,
    value jsonb not null,
    value_sha256 text not null,
    source text not null,
    collected_at timestamptz not null,
    signed_off_by text,
    signed_off_at timestamptz,
    superseded boolean not null default false
);
create unique index commissioning_current on commissioning_items (site_id, category, scope_id) where not superseded;

create table post_fall_records (
    alarm_id uuid primary key references alarms (id) on delete cascade,
    tenant_id uuid not null references tenants (id) on delete cascade,
    checks jsonb not null,
    recorded_by text not null,
    recorded_at timestamptz not null
);

do $$
declare t text;
begin
    foreach t in array array['commissioning_items', 'post_fall_records']
    loop
        execute format('alter table %I enable row level security', t);
        execute format('alter table %I force row level security', t);
        execute format('create policy tenant_isolation on %I using (tenant_id = current_tenant()) '
                       'with check (tenant_id = current_tenant())', t);
    end loop;
end $$;
