-- The life of a city without its governor, and what he missed

alter table cities
    add column governor_present boolean not null default false,
    -- When he left the last time, and how the city was. It goes on by itself for some time after this
    add column governor_left timestamptz,
    add column left_tick bigint not null default 0,
    add column left_population integer not null default 0,
    add column left_treasury integer not null default 0;

-- What a player would have been told if he had been connected, added up. It is shown once, when he comes back
create table missed (
    account bigint not null references accounts on delete cascade,
    kind smallint not null, -- see `MissedKind` in the protocol
    city bigint not null,
    resource smallint not null,
    battle bigint not null,
    times integer not null,
    quantity bigint not null,
    denarii bigint not null,
    primary key (account, kind, city, resource, battle)
);

-- A tribute is counted in months of the city that pays, which has none while it sleeps. `until` is only the limit
alter table tributes add column months_left integer not null default 720;
