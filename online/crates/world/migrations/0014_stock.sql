-- Prices that move by themselves (src/neighbours/prices.rs) and goods that do not fit (src/economy/outside.rs). Times are
-- milliseconds since 1970, as `Unit::now`

-- What the cities of the server ask and pay, in percent of what the traders of the original game ask, before the news
create table neighbour_prices (
    resource smallint primary key,
    sells_at double precision not null,
    buys_at double precision not null,
    sells integer not null, -- loads that all of them together offered in this period
    buys integer not null,
    renews bigint not null -- when it begins again, for all the goods at once
);

-- For the graph: the best price of the cities of the server in each period, in denarii. 0 if they do not trade it
create table price_history (
    resource smallint not null,
    at bigint not null,
    sells_at integer not null,
    buys_at integer not null,
    primary key (resource, at)
);

-- The last one between two cities, whoever governs them
create table last_trades (
    resource smallint primary key,
    unit_price integer not null,
    at bigint not null
);

-- Something that will happen to the price of a good. Everybody hears it before it does
create table news (
    id bigint generated always as identity primary key,
    resource smallint not null,
    percent integer not null, -- of the usual price
    starts bigint not null,
    ends bigint not null check (ends > starts)
);

-- `told` is what the city had no room for when it was asked the last time: it stays outside of the walls. It only gets less
-- while the governor is there to do something about it
alter table gates
    add column loses_in bigint not null default 3600000, -- of that time
    add column is_counting boolean not null default false,
    add column counted bigint not null default 0; -- until when
-- until now it was the last thing that the governor heard, and some of that may have gone in later
update gates g set told = least(told, (
    select coalesce(sum(s.quantity), 0) from shipments s
    where s.destination = g.city and s.resource = g.resource and s.at_gates));
