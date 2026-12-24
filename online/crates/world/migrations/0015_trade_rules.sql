-- Rules with which a city buys and sells by itself (src/economy/rules.rs). Times are milliseconds since 1970, as `Unit::now`

create table trade_rules (
    city bigint not null references cities,
    resource smallint not null,
    is_sell boolean not null,
    unit_price integer not null check (unit_price > 0), -- never less for what it sells, never more for what it buys
    amount integer not null check (amount >= 0), -- loads that it keeps, or up to which it buys
    state smallint not null default 0, -- what it found the last time: `RuleState` of the protocol
    primary key (city, resource)
);

-- Of all the rules of a city together. Without a row it has the budget of the configuration
create table trade_rule_limits (
    city bigint primary key references cities,
    budget integer not null check (budget >= 0), -- denarii in an hour
    is_paused boolean not null default false
);

-- What the rules did not long ago, in steps of five minutes. The governor is not told about each trade: he sees these sums
create table trade_rule_deals (
    city bigint not null,
    resource smallint not null,
    is_sell boolean not null,
    at bigint not null, -- when the step began
    loads integer not null,
    denarii bigint not null,
    primary key (city, resource, is_sell, at)
);
create index trade_rule_deals_at on trade_rule_deals (at);

-- These are placed by a rule of the city, and do not count as orders of its governor
alter table orders add column by_rule boolean not null default false;
