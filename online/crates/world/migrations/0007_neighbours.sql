-- Tables of src/neighbours.rs: the cities that the server governs. Times are milliseconds since 1970, as `Unit::now`

-- 0: the city of a player. Otherwise how strong its garrison is
alter table cities add column neighbour smallint not null default 0 check (neighbour between 0 and 5);

-- Owns them. Nobody can log in as it, because a key has 32 bytes, and no player can have a name with that sign
insert into accounts (public_key, name, name_key, banned) values ('', 'Senatus & Populus', 'senatus & populus', true);

create table neighbours (
    city bigint primary key references cities,
    settled bigint not null,
    renews bigint not null -- when its orders are filled up again
);
create index neighbours_renewing on neighbours (renews);

-- Cities of players when the period began: Rome helps a small empire more. The quotas that exist are those of a large one
alter table rome_quotas add column cities bigint not null default 1000000;
