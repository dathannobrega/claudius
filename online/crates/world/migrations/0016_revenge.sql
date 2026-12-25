-- Armies that a city of the server sends after whoever beat it (src/war/revenge.rs). It has no simulation, so they do not come from
-- one, and nobody waits for them at home
alter table marches add column is_revenge boolean not null default false;
create index marches_revenges on marches (target, departed) where is_revenge;
