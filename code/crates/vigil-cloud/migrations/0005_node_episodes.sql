-- Alarm episodes belong to the room node (vigil_care::episode, the one
-- lifecycle). The cloud stops grouping events into alarms. It keeps:
--
-- episodes: the latest record each room node reported (`UplinkBody::Episode`),
--   keyed for good by the node's serial, its boot (counter and nonce) and the
--   episode's id in that boot; `changes` is the stage, severity and headline
--   after every report that moved them, at the report's time (AlarmChange),
--   which is how a reader shows the alarm as it stood at any instant.
-- node_commands: each staff action as the signed command the cloud sent down
--   to the room node (NodeCommandBody + Ed25519 signature) and the node's
--   answer (CommandOutcome; null while it is on its way).
-- device_registry.claim_generation: per serial, one more at every claim,
--   never reset (not even when an erased organisation releases the device);
--   devices.claim_generation: the generation of that claim. Commands carry it,
--   so a room node refuses an earlier owner's commands.
-- devices.command_seq: the last command seq issued in that claim. A claim
--   inserts a new devices row, so the counter starts again from 1 with every
--   new generation, as the node expects.
--
-- Staff actions no longer write events, so the events columns only they
-- used go, with the old alarm tables.

drop index if exists events_by_alarm;
alter table events drop column if exists alarm_id;
alter table events drop column if exists origin;
alter table events drop column if exists actor_account;
drop table if exists post_fall_records;
drop table if exists alarms;

alter table device_registry add column if not exists claim_generation bigint not null default 0;
-- Devices claimed before this migration are their serial's first claim.
update device_registry set claim_generation = 1 where tenant_id is not null and claim_generation = 0;
alter table devices add column if not exists claim_generation bigint not null default 1 check (claim_generation >= 1);
alter table devices add column if not exists command_seq bigint not null default 0;

create table episodes (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    site_id uuid not null references sites (id) on delete cascade,
    apartment_id uuid not null references apartments (id) on delete cascade,
    -- The resident admitted when the cloud first heard of it.
    resident_id uuid references residents (id),
    -- The room node's serial.
    source text not null,
    boot bigint not null check (boot >= 0),
    boot_nonce text not null check (boot_nonce ~ '^[0-9a-f]{16}$'),
    node_id bigint not null check (node_id >= 0),
    -- The AlarmEpisode as the node last reported it.
    record jsonb not null,
    -- Wall time of the node's t = 0 (ms since the Unix epoch), from the report's uplink.
    t0_ms bigint not null,
    opened_at timestamptz not null,
    resolved_at timestamptz,
    changes jsonb not null default '[]'::jsonb,
    updated_at timestamptz not null,
    unique (tenant_id, source, boot, boot_nonce, node_id)
);
create index episodes_by_apartment on episodes (apartment_id, opened_at);
create index episodes_by_site on episodes (site_id, opened_at);
create index episodes_open on episodes (site_id) where resolved_at is null;

create table node_commands (
    tenant_id uuid not null references tenants (id) on delete cascade,
    -- vigil_contract::valid_command_id: 1 to 128 bytes of printable ASCII.
    id text not null check (octet_length(id) between 1 and 128 and id ~ '^[ -~]+$'),
    episode_id uuid not null references episodes (id) on delete cascade,
    device_id uuid not null references devices (id) on delete cascade,
    seq bigint not null check (seq >= 1),
    action text not null check (action in ('Acknowledge', 'Arrive', 'Resolve')),
    -- The NodeCommandBody as signed, and its signature (base64url).
    body jsonb not null,
    sig text not null,
    actor text not null,
    -- The carer's note with a resolution; it stays in the cloud.
    note text,
    issued_at timestamptz not null,
    expires_at timestamptz not null,
    outcome jsonb,
    answered_at timestamptz,
    primary key (tenant_id, id),
    unique (device_id, seq)
);
create index node_commands_by_episode on node_commands (episode_id, seq);
create index node_commands_pending on node_commands (device_id, seq) where outcome is null;

do $$
declare t text;
begin
    foreach t in array array['episodes', 'node_commands']
    loop
        execute format('alter table %I enable row level security', t);
        execute format('alter table %I force row level security', t);
        execute format('create policy tenant_isolation on %I using (tenant_id = current_tenant()) '
                       'with check (tenant_id = current_tenant())', t);
    end loop;
end $$;
