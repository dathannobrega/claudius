-- Tables of src/war. Times are milliseconds since 1970, as `Unit::now`. Nothing here is deleted: it is the history of the wars

-- Hours of siege that the governor asked for, until they take effect
alter table cities add column siege_window_next smallint;
alter table cities add column siege_window_next_at bigint;
alter table cities add constraint next_siege_window
    check ((siege_window_next is null) = (siege_window_next_at is null));
create index cities_siege_window_next_at on cities (siege_window_next_at) where siege_window_next_at is not null;
-- Once a city has attacked, being small does not protect it any more
alter table cities add column has_attacked boolean not null default false;

create table marches (
    id bigint generated always as identity primary key,
    owner bigint not null references accounts,
    -- no foreign keys to the cities: soldiers outlive them
    origin bigint not null,
    target bigint not null,
    demand smallint, -- resource that the war is for
    state smallint not null default 0, -- 0: mobilizing, 1: marching, 2: waiting, 3: fighting, 4: returning, 5: over
    journey bigint not null check (journey >= 0), -- time of the whole way
    departed bigint not null,
    arrives bigint not null,
    due bigint, -- when something has to be done about it, null if it waits for an answer or for a battle
    detect_at bigint, -- when the scouts of the target see it, null once they did
    waiting_since bigint,
    check ((state = 2) = (waiting_since is not null)),
    check (state not in (1, 2) or due is not null)
);
create index marches_due on marches (due) where due is not null;
create index marches_detect_at on marches (detect_at) where detect_at is not null;
create index marches_from on marches (origin) where state < 5;
create index marches_to on marches (target) where state < 5;
create index marches_of on marches (owner) where state < 5;

create table legions (
    ref bigint primary key, -- in its inputs and events: the simulation wants a number for each legion, not for the army
    march bigint not null references marches,
    slot smallint not null, -- in the battle
    formation integer not null, -- in its city
    state smallint not null default 0, -- 0: leaving, 1: away, 2: entering its city, 3: over
    look_at bigint, -- when to look whether the city has lost its input
    tries integer not null default 0,
    figure_type integer not null default 0,
    max integer not null default 0,
    morale integer not null default 0,
    training integer not null default 0,
    departed integer not null default 0 check (departed >= 0), -- soldiers that left
    alive integer not null default 0 check (alive between 0 and departed),
    home integer check (home between 0 and alive), -- soldiers that came back, once it is over
    unique (march, slot),
    check ((state = 3) = (home is not null)),
    check ((state in (0, 2)) = (look_at is not null))
);
create index legions_look_at on legions (look_at) where look_at is not null;

-- Those who are with the army. A legion that left too late goes home on its own
create function soldiers_of(army marches) returns integer language sql stable as $$
    select coalesce(sum(alive), 0)::integer from legions
    where march = army.id and (state = 1 or (state = 2 and army.state = 4))
$$;

create table battles (
    id bigint primary key, -- one of the sequence `refs`, the simulation knows it too
    march bigint not null unique references marches,
    city bigint not null,
    origin bigint not null,
    attacker bigint not null references accounts,
    defender bigint not null references accounts,
    state smallint not null default 0, -- 0: fighting, 1: there is a winner, 2: over
    started bigint not null,
    ends bigint not null, -- at the latest
    -- if something goes wrong
    look_at bigint, -- when to look whether it goes on
    looks integer not null default 0, -- in vain
    seen_tick bigint not null default 0,
    -- the outcome
    attacker_won boolean not null default false,
    reason integer not null default 2, -- SIM_BATTLE_END_*
    goods_percent integer not null default 0,
    denarii_percent integer not null default 0,
    attacker_losses integer not null default 0,
    defender_losses integer not null default 0,
    buildings_destroyed integer not null default 0,
    finished bigint,
    is_news boolean not null default true, -- everybody sees it
    check ((state = 2) = (finished is not null)),
    check ((state = 2) = (look_at is null))
);
create unique index battles_open on battles (city) where state < 2;
create index battles_look_at on battles (look_at) where look_at is not null;
create index battles_news on battles (finished) where is_news;
create index battles_between on battles (attacker, city, finished) where attacker_won;

-- What the simulation said about each legion at the end of a battle
create table battle_legions (
    battle bigint not null references battles,
    faction smallint not null, -- SIM_FACTION_*
    slot integer not null, -- of the attackers, formation of the defenders
    figure_type integer not null,
    initial integer not null,
    alive integer not null,
    morale integer not null,
    primary key (battle, faction, slot)
);

create table battle_loot (
    battle bigint not null references battles,
    resource smallint not null, -- 0: denarii
    amount integer not null check (amount > 0),
    primary key (battle, resource)
);

-- When the timer ran last. The time that the server was stopped does not count for battles nor for armies that wait
create table war_clock (ran_at bigint not null);
