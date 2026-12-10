-- Vigil Cloud schema, version 1.
--
-- Two kinds of tables:
-- * global: tenants, accounts, memberships, sessions and the factory device
--   registry (access-control metadata, looked up before a tenant is known);
-- * tenant data: every other table carries tenant_id and is under row-level
--   security, FORCEd so the owning role is subject to it too. A request sees
--   only the rows of the tenant its transaction set with
--   set_config('vigil.tenant', <uuid>, true); with none set it sees nothing.
--
-- Times are timestamptz, always written from the service's clock (never
-- now() in SQL), so a replayed night and its exported snapshot are exact.

create function current_tenant() returns uuid
language sql stable
as $$ select nullif(current_setting('vigil.tenant', true), '')::uuid $$;

-- ---- global ---------------------------------------------------------------

create table tenants (
    id uuid primary key,
    slug text not null unique check (slug ~ '^[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])?$'),
    name text not null check (length(name) between 1 and 120),
    demo boolean not null default false,
    -- Storage limitation (GDPR Art. 5(1)(e)): care data older than this is deleted.
    retention_days integer not null default 365 check (retention_days between 1 and 3650),
    created_at timestamptz not null
);

create table accounts (
    id uuid primary key,
    email text not null unique check (email = lower(email) and email like '%_@_%'),
    display_name text not null check (length(display_name) between 1 and 80),
    password_hash text not null,
    created_at timestamptz not null
);

create table memberships (
    tenant_id uuid not null references tenants (id) on delete cascade,
    account_id uuid not null references accounts (id) on delete cascade,
    role text not null check (role in ('Admin', 'Nurse', 'Family')),
    resident_id uuid,
    created_at timestamptz not null,
    primary key (tenant_id, account_id),
    check ((role = 'Family') = (resident_id is not null))
);

create table sessions (
    token_sha256 bytea primary key,
    account_id uuid not null references accounts (id) on delete cascade,
    created_at timestamptz not null,
    expires_at timestamptz not null
);

-- Written by the factory (vigil_cloud factory register) when a device is
-- built: its factory identity, the claim code printed on its label, and,
-- once claimed, the tenant it belongs to and its current credential.
create table device_registry (
    serial text primary key check (serial ~ '^[A-Z0-9-]{4,32}$'),
    kind text not null check (kind in ('RoomNode', 'Robot', 'Gateway', 'Pendant')),
    model text not null,
    factory_secret_sha256 bytea not null,
    claim_code_hash text not null,
    failed_claims integer not null default 0,
    manufactured_at timestamptz not null,
    tenant_id uuid references tenants (id),
    device_id uuid,
    credential_sha256 bytea unique,
    credential_issued_at timestamptz
);

-- ---- tenant data ----------------------------------------------------------

create table sites (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    name text not null check (length(name) between 1 and 120),
    timezone text not null,
    created_at timestamptz not null
);

create table units (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    site_id uuid not null references sites (id) on delete cascade,
    name text not null check (length(name) between 1 and 80),
    created_at timestamptz not null
);

create table apartments (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    site_id uuid not null references sites (id) on delete cascade,
    unit_id uuid not null references units (id) on delete cascade,
    label text not null check (length(label) between 1 and 80),
    position integer not null,
    created_at timestamptz not null,
    unique (unit_id, label)
);

create table devices (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    serial text not null unique references device_registry (serial),
    kind text not null,
    model text not null,
    site_id uuid not null references sites (id),
    apartment_id uuid references apartments (id),
    state text not null check (state in ('Claimed', 'Active', 'Retired')),
    firmware text,
    os text,
    claimed_at timestamptz not null,
    claimed_by uuid not null,
    last_seen_at timestamptz,
    -- Highest uplink sequence number accepted from this source (store-and-forward resends repeat).
    last_seq bigint not null default 0,
    check ((kind = 'Gateway') = (apartment_id is null))
);

create table residents (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    apartment_id uuid not null references apartments (id),
    pseudonym text not null unique,
    label text not null check (length(label) between 1 and 80),
    uses_walking_aid boolean not null,
    fall_risk text not null check (fall_risk in ('Low', 'Medium', 'High')),
    admitted_at timestamptz not null,
    discharged_at timestamptz
);
create unique index residents_one_per_apartment on residents (apartment_id) where discharged_at is null;

create table site_maps (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    apartment_id uuid not null references apartments (id) on delete cascade,
    version integer not null check (version >= 1),
    status text not null check (status in ('Draft', 'Confirmed', 'Superseded')),
    source text not null check (source in ('RobotMapping', 'FloorPlanImport')),
    format text not null,
    document text not null,
    sha256 text not null,
    bytes integer not null,
    uploaded_by text not null,
    created_at timestamptz not null,
    confirmed_at timestamptz,
    confirmed_by uuid,
    unique (apartment_id, version)
);

create table zones (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    map_id uuid not null references site_maps (id) on delete cascade,
    position integer not null,
    kind text not null,
    label text not null,
    polygon jsonb not null,
    confirmed boolean not null default false
);

create table alarms (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    site_id uuid not null references sites (id),
    apartment_id uuid not null references apartments (id),
    resident_id uuid references residents (id),
    opened_at timestamptz not null,
    closed_at timestamptz
);
create unique index alarms_one_open_per_apartment on alarms (apartment_id) where closed_at is null;

create table events (
    id bigint generated always as identity primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    site_id uuid not null references sites (id),
    apartment_id uuid not null references apartments (id),
    resident_id uuid references residents (id),
    origin text not null check (origin in ('Device', 'Staff')),
    source text not null,
    kind text not null,
    severity text not null check (severity in ('Info', 'Alert', 'Alarm')),
    message text not null,
    state text,
    device_t double precision,
    at timestamptz not null,
    received_at timestamptz not null,
    alarm_id uuid references alarms (id),
    actor_account uuid
);
create index events_by_apartment on events (apartment_id, at);
create index events_by_alarm on events (alarm_id, at);

create table breathing (
    id bigint generated always as identity primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    apartment_id uuid not null references apartments (id),
    device_id uuid not null references devices (id),
    device_t double precision not null,
    at timestamptz not null,
    rate_bpm real not null,
    quality real not null,
    distance_m real not null
);
create index breathing_by_apartment on breathing (apartment_id, at);

create table robot_status (
    id bigint generated always as identity primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    device_id uuid not null references devices (id),
    device_t double precision not null,
    at timestamptz not null,
    mode text not null,
    light text not null,
    towing boolean not null,
    shutter_open boolean,
    battery_pct real
);
create index robot_status_by_device on robot_status (device_id, at);

-- The change feed dashboards poll (GET .../changes?after=<seq>). Each change
-- is written in the transaction that made it; the per-tenant counter row is
-- locked by that transaction until it commits, so a tenant's sequence
-- numbers become visible in order and a reader never skips one.
create table change_counters (
    tenant_id uuid primary key references tenants (id) on delete cascade,
    seq bigint not null default 0
);

create table changes (
    tenant_id uuid not null references tenants (id) on delete cascade,
    seq bigint not null,
    resident_id uuid,
    at timestamptz not null,
    message jsonb not null,
    primary key (tenant_id, seq)
);

create table audit_log (
    id bigint generated always as identity primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    at timestamptz not null,
    actor text not null,
    action text not null,
    target text not null
);

-- The audit log is append-only.
create function audit_log_append_only() returns trigger
language plpgsql
as $$ begin raise exception 'audit_log is append-only'; end $$;
create trigger audit_log_no_update before update on audit_log
    for each row execute function audit_log_append_only();
create trigger audit_log_no_delete before delete on audit_log
    for each row when (current_setting('vigil.tenant_delete', true) is distinct from 'on')
    execute function audit_log_append_only();

-- Row-level security on every tenant table.
do $$
declare t text;
begin
    foreach t in array array['sites', 'units', 'apartments', 'devices', 'residents', 'site_maps',
                             'zones', 'alarms', 'events', 'breathing', 'robot_status', 'audit_log',
                             'change_counters', 'changes']
    loop
        execute format('alter table %I enable row level security', t);
        execute format('alter table %I force row level security', t);
        execute format('create policy tenant_isolation on %I using (tenant_id = current_tenant()) '
                       'with check (tenant_id = current_tenant())', t);
    end loop;
end $$;
