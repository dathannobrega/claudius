-- Tables of src/neighbours.rs: the cities that the server governs. Times are milliseconds since 1970, as `Unit::now`

-- 0: the city of a player. Otherwise how strong its garrison is
alter table cities add column neighbour smallint not null default 0 check (neighbour between 0 and 5);
