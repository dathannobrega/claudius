-- Tables of src/sensors.rs: how the game goes, for whoever decides what to change in it. No rule reads them. What the ledger, the
-- requests and the works already remember is not repeated here. Days are counted since 1970, in UTC.

-- What the cities of the players said at the end of each month
create table city_days (
    city bigint not null references cities on delete cascade,
    day integer not null,
    -- With the governor. The other counts are parts of this one: without him nothing gets worse
    months integer not null,
    months_away integer not null,
    months_in_debt integer not null,
    months_stuck integer not null, -- with so much debt that nothing can be built
    months_hungry integer not null, -- without food for another month
    months_untaxed integer not null, -- with a tax that nobody collects
    first_population integer not null,
    first_treasury integer not null,
    lowest_treasury integer not null,
    -- The last report of the day
    population integer not null,
    treasury integer not null,
    culture integer not null,
    prosperity integer not null,
    unemployment integer not null, -- in percent
    food_months integer not null,
    wages integer not null,
    legions integer not null,
    tax_rate integer not null, -- in percent, as the next one
    taxed integer not null, -- people whom the collectors reach
    happiness integer not null, -- 0 to 100
    owed integer not null, -- of the agreement with Rome
    primary key (city, day)
);

-- Each time that a governor was in his city. Ticks tell how long: they do not pass while the server is stopped
create table visits (
    id bigint generated always as identity primary key,
    city bigint not null references cities on delete cascade,
    came bigint not null, -- milliseconds since 1970
    came_tick bigint not null,
    came_population integer not null,
    came_treasury integer not null,
    ended bigint, -- null while he is there
    ended_tick bigint,
    ended_population integer,
    ended_treasury integer
);
create unique index visits_open on visits (city) where ended is null;
create index visits_of_city on visits (city, came);

-- How often each command was given in the city, not what it said
create table city_commands (
    city bigint not null references cities on delete cascade,
    day integer not null,
    kind integer not null, -- see `city_command_type` in the engine
    times integer not null,
    primary key (city, day, kind)
);
