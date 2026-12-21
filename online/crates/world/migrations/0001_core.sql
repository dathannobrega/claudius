create table accounts (
    id bigint generated always as identity primary key,
    public_key bytea not null unique,
    name text not null,
    name_key text not null unique, -- lower case, so names that look the same cannot coexist
    created_at timestamptz not null default now(),
    banned boolean not null default false
);

create table slots (
    id integer primary key,
    name text not null,
    x smallint not null,
    y smallint not null,
    map text not null,
    seed integer not null,
    produces smallint[] not null,
    coastal boolean not null
);

create table cities (
    id bigint generated always as identity primary key,
    slot integer not null unique references slots,
    owner bigint not null references accounts,
    name text not null,
    founded_at timestamptz not null default now(),
    population integer not null default 0,
    treasury integer not null default 0,
    shield_until timestamptz,
    siege_window_start smallint not null default 1140, -- minutes after midnight UTC
    siege_window_changed_at timestamptz,
    battle bigint -- not null while besieged: the city itself is frozen
);
create index on cities (owner);

-- Whatever is being simulated. kind 0: a city, id = cities.id. kind 1: a battle, id = battles.id
create table stages (
    kind smallint not null,
    id bigint not null,
    city bigint not null references cities, -- where a battle takes place
    -- Recovery must simulate at least up to here: events up to this tick already had their effects
    confirmed_tick bigint not null default 0,
    primary key (kind, id)
);

create table snapshots (
    kind smallint not null,
    stage bigint not null,
    tick bigint not null,
    sim_build text not null,
    data bytea not null, -- zstd
    created_at timestamptz not null default now(),
    primary key (kind, stage, tick),
    foreign key (kind, stage) references stages on delete cascade
);

-- Every input of every stage since its last snapshot, written before it is applied
create table journal (
    kind smallint not null,
    stage bigint not null,
    tick bigint not null,
    idx integer not null,
    input bytea not null,
    primary key (kind, stage, tick, idx),
    foreign key (kind, stage) references stages on delete cascade
);

-- Inputs that the empire wants applied to a stage. Moved to the journal by the stage, exactly once
create table inbox (
    id bigint generated always as identity primary key,
    kind smallint not null,
    stage bigint not null,
    input bytea not null,
    wake boolean not null
);
create index on inbox (kind, stage, id);

-- Events whose effects are already committed, since the last snapshot
create table seen_events (
    kind smallint not null,
    stage bigint not null,
    tick bigint not null,
    seq integer not null,
    primary key (kind, stage, tick, seq),
    foreign key (kind, stage) references stages on delete cascade
);

-- Unique references for whatever crosses between a city and the empire
create sequence refs;

create function notify_inbox() returns trigger language plpgsql as $$
begin
    perform pg_notify('inbox', new.kind || ':' || new.stage || ':' || new.wake::int);
    return null;
end $$;
create trigger inbox_notify after insert on inbox for each row execute function notify_inbox();
