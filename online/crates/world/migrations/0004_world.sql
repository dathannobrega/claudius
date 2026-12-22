-- Raised whenever somebody takes over the stage: whatever an earlier owner still had in flight is refused
alter table stages add column epoch bigint not null default 0;
-- Set when the simulation of the stage cannot go on, for the operator
alter table stages add column failure text;
alter table stages add column failed_at timestamptz;

-- The worker crashed again and again while applying this input: it never happened
alter table journal add column quarantined boolean not null default false;

-- Events whose rules failed again and again. Their effects are missing, somebody must look at them
create table failed_events (
    id bigint generated always as identity primary key,
    kind smallint not null,
    stage bigint not null,
    city bigint not null references cities,
    tick bigint not null,
    seq integer not null,
    event bytea not null, -- postcard
    error text not null,
    failed_at timestamptz not null default now()
);

-- What the simulation says about a map and a seed, so that it is asked only once
create table lands (
    map text not null,
    map_hash bigint not null,
    seed integer not null,
    sim_build text not null,
    produces smallint[] not null,
    coastal boolean not null,
    primary key (map, seed)
);

-- Everything needed to simulate a finished battle again
create table battle_replays (
    battle bigint primary key,
    city bigint not null references cities,
    sim_build text not null,
    base_tick bigint not null,
    base bytea not null, -- zstd
    inputs bytea not null, -- postcard of [(tick, input)], zstd
    final_tick bigint not null,
    final_hash bigint not null,
    finished_at timestamptz not null default now()
);
create index on battle_replays (finished_at);
