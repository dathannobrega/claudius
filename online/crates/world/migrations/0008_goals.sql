-- Tables of src/goals.rs: seasons, rankings and what Rome asks for. Times are milliseconds since 1970, as `Unit::now`

-- The one without `closed` is being played
create table seasons (
    number integer primary key,
    started bigint not null,
    ends bigint not null,
    closed bigint
);
create unique index seasons_open on seasons ((closed is null)) where closed is null;

-- What a city of a player has done, as far as it matters for the requests. The timer adds those that are missing
create table goal_cities (
    city bigint primary key references cities on delete cascade,
    -- It was founded before anybody looked at it: until its first report nobody knows which steps it has already done
    waits_for_report boolean not null,
    -- The last report, and the best one of each
    population integer not null,
    culture integer not null default 0,
    prosperity integer not null default 0,
    food_months integer not null default 0,
    legions integer not null default 0,
    best_population integer not null,
    best_culture integer not null default 0,
    best_prosperity integer not null default 0,
    has_sold boolean not null default false,
    has_bought boolean not null default false,
    steps integer not null default 0, -- one bit for each of the first steps that was given or is not needed
    chosen integer not null default 0, -- requests that it has got: the choice depends on it
    refill_at bigint, -- when to look for a new request
    exchange_at bigint not null default 0 -- since when one can be exchanged
);
create index goal_cities_refill_at on goal_cities (refill_at) where refill_at is not null;

create table goal_requests (
    id bigint generated always as identity primary key,
    city bigint not null references cities on delete cascade,
    step smallint not null, -- 0: not one of the first steps
    kind smallint not null, -- see `RequestKind` in the protocol
    resource smallint not null,
    target integer not null check (target > 0),
    progress integer not null default 0,
    partners bigint[] not null default '{}', -- cities that already count
    denarii integer not null,
    glory integer not null,
    given bigint not null,
    state smallint not null default 0, -- 0: open, 1: fulfilled, 2: exchanged
    closed bigint,
    paid integer not null default 0, -- `request <id>` in the ledger
    check ((state = 0) = (closed is null)),
    check (paid = 0 or state = 1)
);
create index goal_requests_open on goal_requests (city) where state = 0;
create index goal_requests_closed on goal_requests (city, closed) where state = 1;

-- The season as it is now. The people and the culture are how they are, and the rest are points that begin at 0
create table standings (
    account bigint not null references accounts on delete cascade,
    ranking smallint not null, -- see `Ranking` in the protocol
    value bigint not null,
    since bigint not null, -- of two with the same value the first is the one who had it before
    primary key (ranking, account)
);

-- What already counted in this season between two cities on one day (UTC), `one` < `other`
create table trade_days (
    one bigint not null,
    other bigint not null,
    day integer not null,
    denarii bigint not null,
    primary key (one, other, day)
);

-- How often somebody beat a city in this season
create table victories (
    winner bigint not null references accounts on delete cascade,
    loser bigint not null,
    times integer not null,
    primary key (winner, loser)
);

create table titles (
    season integer not null references seasons,
    ranking smallint not null,
    place smallint not null check (place between 1 and 3),
    account bigint not null references accounts,
    value bigint not null,
    primary key (season, ranking, place)
);
