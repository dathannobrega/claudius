-- Tables of src/war/reinforcements.rs: legions that camp in the city of an ally and help to defend it. An army of them is a
-- march like any other. Times are milliseconds since 1970, as `Unit::now`

alter table marches drop constraint marches_mission_check;
alter table marches add constraint marches_mission_check check (mission between 0 and 3); -- siege, blockade, escort, reinforcement
-- A new state, 7: in the city of an ally. It has no `due`, because nobody calls it back but the governors
alter table marches add constraint only_reinforcements_camp check (state <> 7 or (mission = 3 and due is null));
-- The battle in which an army that camps is fighting
alter table marches add column helps bigint references battles;
alter table marches add constraint only_who_camps_helps check (helps is null or state = 7);
create index marches_camped on marches (target) where state = 7;
create index marches_helping on marches (helps) where helps is not null;

-- Legions of allies that fought for a city. The simulation knows them by the slot, that is not the one in their army
create table battle_allies (
    battle bigint not null references battles,
    slot smallint not null,
    legion bigint not null references legions,
    soldiers integer not null check (soldiers > 0), -- when it came
    primary key (battle, slot),
    unique (battle, legion)
);
create index battle_allies_legion on battle_allies (legion);

alter table battles add column ally_losses integer not null default 0;

-- The same by armies. What the simulation says about each legion comes at the end
create view battle_helpers as
    select a.battle, m.id as march, m.owner, m.origin, min(a.slot)::integer as first_slot, count(*)::integer as legions,
        sum(a.soldiers)::integer as soldiers, coalesce(sum(r.initial - r.alive), 0)::integer as losses,
        count(r.slot) > 0 as has_fought
    from battle_allies a join legions l on l.ref = a.legion join marches m on m.id = l.march
    left join battle_legions r on r.battle = a.battle and r.faction = 3 and r.slot = a.slot
    group by a.battle, m.id;
