-- Tables of src/war/sea.rs: fleets that close a port, and fleets that keep it open. A fleet is a march like any other, by
-- sea. Times are milliseconds since 1970, as `Unit::now`

alter table marches add column mission smallint not null default 0 check (mission between 0 and 2); -- siege, blockade, escort
alter table marches add column needed integer not null default 10; -- soldiers, or the army turns back at once
-- A new state, 6: in a port. So what is not over is not what is less than 5 any more
alter table marches add constraint only_fleets_stay_in_a_port check (state <> 6 or (mission <> 0 and due is not null));
drop index marches_from;
drop index marches_to;
drop index marches_of;
create index marches_from on marches (origin) where state <> 5;
create index marches_to on marches (target) where state <> 5;
create index marches_of on marches (owner) where state <> 5;

-- Never deleted: it is the history of the wars
create table blockades (
    id bigint generated always as identity primary key,
    march bigint not null unique references marches,
    -- no foreign keys to the cities: soldiers and goods outlive them
    port bigint not null,
    origin bigint not null, -- the city of the fleet
    owner bigint not null references accounts, -- of the fleet
    percent integer not null check (percent between 0 and 100), -- of the goods that arrive, for the fleet
    started bigint not null,
    ends bigint not null check (ends >= started), -- at the latest
    finished bigint,
    reason smallint, -- 0: its time was over, 1: called back, 2: broken by an escort, 3: lost a siege, 4: the port got a shield
    -- Loads that it searched, and those that it took. The part is of all of them together, so that many small shipments do
    -- not save anything
    searched bigint not null default 0,
    captured bigint not null default 0,
    check ((finished is null) = (reason is null)),
    check (captured = searched * percent / 100)
);
-- a port is closed while it has a row here. Nobody closes it twice
create unique index blockades_active on blockades (port) where finished is null;

-- After a blockade nobody can close the port again until then
alter table cities add column sea_truce_until bigint;

-- A blockade holds these goods until it is over. They have a time of arrival nevertheless, as if it lasted as long as it can
alter table shipments add column held_by bigint references blockades;
-- Time that they still need from there: 0 in front of the port where they were going to
alter table shipments add column way_left bigint not null default 0 check (way_left >= 0);
-- A fleet has already taken its part, and nobody else will stop them
alter table shipments add column is_searched boolean not null default false;
alter table shipments add constraint goods_at_the_gates_are_not_held check (not (at_gates and held_by is not null));
create index shipments_held on shipments (held_by) where held_by is not null;
