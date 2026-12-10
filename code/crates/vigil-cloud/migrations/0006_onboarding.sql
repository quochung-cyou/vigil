-- Onboarding: the care home's address, the Carer role, and invitations.
--
-- invites: an admin invites someone by e-mail, who may not have an account
--   yet. Global like memberships (the invitee opens the link before any
--   organisation is known), always read and written with its tenant_id;
--   deleted with its organisation. The token is shown once; only its
--   SHA-256 is kept.

alter table sites add column if not exists address text
    check (address is null or length(address) between 1 and 200);

alter table memberships drop constraint if exists memberships_role_check;
alter table memberships add constraint memberships_role_check
    check (role in ('Admin', 'Nurse', 'Carer', 'Family'));

create table invites (
    id uuid primary key,
    tenant_id uuid not null references tenants (id) on delete cascade,
    email text not null check (email = lower(email) and email like '%_@_%'),
    role text not null check (role in ('Admin', 'Nurse', 'Carer', 'Family')),
    resident_id uuid,
    token_sha256 bytea not null unique,
    -- `account:<id>` of the admin who invited.
    created_by text not null,
    created_at timestamptz not null,
    expires_at timestamptz not null,
    accepted_at timestamptz,
    accepted_by text,
    revoked_at timestamptz,
    check ((role = 'Family') = (resident_id is not null))
);
create index invites_by_tenant on invites (tenant_id, created_at);
