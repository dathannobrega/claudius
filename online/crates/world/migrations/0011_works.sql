-- Tables of src/works.rs: the great work that the whole empire builds in each season. Times are milliseconds since 1970, as
-- `Unit::now`. Resource 0 is denarii.

create table works (
    season integer primary key references seasons,
    kind smallint not null, -- see `WorkKind` in the protocol
    place text not null,
    x smallint not null,
    y smallint not null,
    stages smallint not null check (stages > 0),
    stage smallint not null default 1, -- the one that is being built, one more than `stages` when it is ready
    opens bigint not null, -- when this stage begins
    is_open boolean not null default false, -- it has begun, and what it needs is in `work_needs`
    closed bigint, -- it is ready, or its season is over
    check (stage between 1 and stages + 1),
    check (closed is null or not is_open),
    check (stage <= stages or closed is not null)
);

create table work_stages (
    season integer not null references works,
    stage smallint not null,
    size integer not null check (size > 0), -- in percent: what is easy grows, and what nobody can do gets smaller
    governors integer not null check (governors > 0), -- who were playing when it began
    opened bigint not null,
    finished bigint,
    primary key (season, stage)
);

create table work_needs (
    season integer not null,
    stage smallint not null,
    resource smallint not null check (resource >= 0),
    asked integer not null check (asked > 0),
    given integer not null default 0, -- what has left the cities
    primary key (season, stage, resource),
    foreign key (season, stage) references work_stages,
    check (given between 0 and asked)
);

-- What each governor gave. It counts from the moment of the request, so that nobody gives more than what is missing
create table work_gifts (
    id bigint generated always as identity primary key, -- `work <id>` in the ledger
    season integer not null,
    stage smallint not null,
    resource smallint not null,
    account bigint not null references accounts,
    city bigint not null references cities,
    quantity integer not null check (quantity > 0),
    has_arrived boolean not null default false, -- the city has answered
    value bigint not null default 0, -- in denarii
    glory integer not null default 0,
    at bigint not null,
    foreign key (season, stage, resource) references work_needs
);
create index work_gifts_of_account on work_gifts (account, season, stage);
create index work_gifts_of_stage on work_gifts (season, stage, resource);

-- The goods of these governors travel faster
create table work_boons (
    account bigint not null references accounts on delete cascade,
    season integer not null references works, -- of the work that he helped to build
    kind smallint not null,
    percent integer not null check (percent between 1 and 99),
    until bigint not null,
    primary key (account, season)
);
create index work_boons_until on work_boons (until);
