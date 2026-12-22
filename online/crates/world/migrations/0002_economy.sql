-- Tables of src/economy. Times are milliseconds since 1970, as `Unit::now`. Resource 0 is denarii.

-- The ledger. What a city has is inside of its simulation, out of reach: the account of a city says what it received from
-- the empire minus what it gave. So the accounts of a commodity always add up to 0.
create table ledger_accounts (
    kind smallint not null check (kind between 0 and 4), -- city, Rome, escrow, market, transit: see src/economy/ledger.rs
    city bigint not null, -- 0 for Rome
    commodity smallint not null check (commodity >= 0),
    balance bigint not null,
    primary key (kind, city, commodity),
    -- cities and Rome bring things from outside of the empire. Nobody else can give what they do not have
    constraint nobody_gives_what_they_do_not_have check (balance >= 0 or kind in (0, 1))
);

-- An entry has both of its sides in the same row, so it cannot be unbalanced
create table ledger_entries (
    id bigint generated always as identity primary key,
    operation text not null, -- what was done. Doing it twice is an error
    line smallint not null,
    at bigint not null,
    commodity smallint not null,
    amount bigint not null check (amount > 0),
    from_kind smallint not null,
    from_city bigint not null,
    to_kind smallint not null,
    to_city bigint not null,
    unique (operation, line),
    check ((from_kind, from_city) <> (to_kind, to_city))
);

create function ledger_apply() returns trigger language plpgsql as $$
begin
    merge into ledger_accounts a
    using (select kind, city, commodity, sum(amount) as amount
           from (select from_kind as kind, from_city as city, commodity, -amount as amount from posted
                 union all
                 select to_kind, to_city, commodity, amount from posted) sides
           group by kind, city, commodity) d
    on a.kind = d.kind and a.city = d.city and a.commodity = d.commodity
    when matched then update set balance = a.balance + d.amount
    when not matched then insert (kind, city, commodity, balance) values (d.kind, d.city, d.commodity, d.amount);
    return null;
end $$;
create trigger ledger_apply after insert on ledger_entries referencing new table as posted
    for each statement execute function ledger_apply();

create function ledger_refuse() returns trigger language plpgsql as $$
begin
    raise exception 'nothing changes in the journal of the ledger, a new entry corrects an old one';
end $$;
create trigger ledger_immutable before update or delete or truncate on ledger_entries
    for each statement execute function ledger_refuse();

-- What was asked of a city and has not been answered. The answer removes the row, so a second one finds nothing
create table crossings (
    ref bigint primary key,
    city bigint not null references cities,
    purpose smallint not null, -- 0: an order, 1: a trade with Rome, 2: goods at the gates
    subject bigint not null, -- orders.id or rome_trades.id, otherwise 0
    resource smallint not null,
    amount integer not null check (amount > 0),
    at bigint not null
);

create table orders (
    id bigint generated always as identity primary key,
    city bigint not null references cities,
    is_sell boolean not null,
    resource smallint not null,
    unit_price integer not null check (unit_price > 0),
    remaining integer not null check (remaining > 0),
    is_open boolean not null default false, -- not until the city has given the goods or the denarii
    is_cancelled boolean not null default false, -- before the city answered
    placed bigint not null,
    expires bigint, -- since it is open
    check (is_open = (expires is not null)),
    check (not (is_open and is_cancelled))
);
create index orders_of_city on orders (city);
create index orders_expiring on orders (expires) where is_open;
-- the best price first, and then the first that came
create index orders_selling on orders (resource, unit_price, id) where is_open and is_sell;
create index orders_buying on orders (resource, unit_price desc, id) where is_open and not is_sell;

-- Goods on the road or waiting at the gates. They have no foreign key to the cities: goods outlive them
create table shipments (
    id bigint generated always as identity primary key,
    origin bigint, -- null: Rome
    destination bigint not null,
    resource smallint not null,
    quantity integer not null check (quantity > 0), -- what is still outside
    by_sea boolean not null,
    distance integer not null, -- in a straight line, in thousandths of the map
    departed bigint not null,
    arrives bigint not null,
    at_gates boolean not null default false
);
create index shipments_travelling on shipments (arrives) where not at_gates;
create index shipments_leaving on shipments (origin) where not at_gates;
create index shipments_coming on shipments (destination, resource);

-- Goods of one kind that wait at the gates of a city. It is asked to take them all together, once at a time
create table gates (
    city bigint not null,
    resource smallint not null,
    next_try bigint, -- null while the city has not answered
    tries integer not null default 0, -- in vain, since something fitted
    told integer not null default 0, -- waiting, according to the last notice
    primary key (city, resource)
);
create index gates_next_try on gates (next_try);

-- What Rome trades with the whole empire until `renews`, and what it has already done. A trade counts from the request
create table rome_quotas (
    resource smallint primary key,
    renews bigint not null,
    buys integer not null,
    sells integer not null,
    bought integer not null default 0,
    sold integer not null default 0,
    check (bought between 0 and buys),
    check (sold between 0 and sells)
);

create table rome_used (
    city bigint not null references cities,
    resource smallint not null,
    bought integer not null default 0 check (bought >= 0),
    sold integer not null default 0 check (sold >= 0),
    primary key (city, resource)
);

-- Trades that wait for the city
create table rome_trades (
    id bigint generated always as identity primary key,
    city bigint not null references cities,
    is_sell boolean not null, -- the city sells
    resource smallint not null,
    quantity integer not null check (quantity > 0),
    unit_price integer not null check (unit_price > 0),
    renews bigint not null -- of the quota it was taken from
);

-- Never deleted: a city that slept for months may still have loads for whoever collected then
create table tributes (
    id bigint generated always as identity primary key,
    payer bigint not null,
    collector bigint not null,
    resource smallint not null,
    percent integer not null check (percent between 1 and 50),
    started bigint not null,
    until bigint not null,
    ended bigint, -- by its term, by the payer's victory, or because another city took its place
    loads integer not null default 0 check (loads >= 0), -- gathered for the next convoy
    convoy_at bigint, -- when it leaves
    check ((loads > 0) = (convoy_at is not null))
);
create unique index tributes_active on tributes (payer, resource) where ended is null;
create index tributes_until on tributes (until) where ended is null;
create index tributes_convoys on tributes (convoy_at) where convoy_at is not null;
