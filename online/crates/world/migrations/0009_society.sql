-- Tables of src/society.rs: pacts, alliances and messages. Times are milliseconds since 1970, as `Unit::now`

create table alliances (
    id bigint generated always as identity primary key,
    name text not null,
    name_key text not null unique, -- lower case, as those of the accounts
    founder bigint not null references accounts,
    founded bigint not null
);

create table alliance_members (
    account bigint primary key references accounts, -- so nobody is in two of them
    alliance bigint not null references alliances on delete cascade,
    joined bigint generated always as identity, -- the smallest one is the oldest member
    heard_from bigint not null -- the last message that was written before he came: he cannot read it
);
create index alliance_members_of on alliance_members (alliance, joined);

-- Peace between two players that are not in the same alliance, or that will go on if one of them leaves it
create table pacts (
    one bigint not null references accounts,
    other bigint not null references accounts,
    ends bigint, -- since somebody announced it
    primary key (one, other),
    check (one < other)
);
create index pacts_of_other on pacts (other);
create index pacts_ending on pacts (ends) where ends is not null;

-- Offers of peace and invitations
create table proposals (
    id bigint generated always as identity primary key,
    sender bigint not null references accounts,
    receiver bigint not null references accounts,
    alliance bigint references alliances on delete set null, -- null: a pact. When it is deleted all of them are closed
    at bigint not null,
    closed boolean not null default false, -- answered, withdrawn or too old. Kept for one day, because they are counted
    check (sender <> receiver)
);
-- nobody is asked the same thing twice at once
create unique index proposals_open on proposals (sender, receiver, coalesce(alliance, 0)) where not closed;
create index proposals_received on proposals (receiver) where not closed;
create index proposals_sent on proposals (sender, at);
create index proposals_at on proposals (at);
create index proposals_of_alliance on proposals (alliance) where alliance is not null;

-- Everything that is said. A conversation of two players has their numbers here, the smaller one first. That of an alliance
-- has 0 and the number of the alliance. The chat of the empire has 0 and 0
create table messages (
    id bigint generated always as identity primary key,
    one bigint not null,
    other bigint not null,
    author bigint not null references accounts,
    text text not null check (text <> ''),
    at bigint not null,
    check (one < other or (one = 0 and other = 0)),
    check (one = 0 or author in (one, other))
);
create index messages_in on messages (one, other, id);
create index messages_with on messages (other, one) where one > 0;
create index messages_by on messages (author, at);
create index messages_at on messages (at);

-- Up to where a player has read a conversation
create table messages_read (
    account bigint not null references accounts,
    one bigint not null,
    other bigint not null,
    last bigint not null, -- messages.id
    primary key (account, one, other)
);

create table silences (
    account bigint not null references accounts,
    silenced bigint not null references accounts,
    primary key (account, silenced),
    check (account <> silenced)
);
create index silences_of on silences (silenced);

-- Goods that a player sends to another one for nothing, see src/economy/gifts.rs. They are counted by day, and what the
-- city has not given yet counts too
create table gifts (
    id bigint generated always as identity primary key,
    sender bigint not null references accounts,
    receiver bigint not null references accounts,
    -- no foreign keys to the cities: goods outlive them
    origin bigint not null,
    destination bigint not null,
    resource smallint not null,
    quantity integer not null check (quantity > 0),
    is_allied boolean not null,
    day bigint not null, -- since 1970
    shipment bigint, -- since the city gave the goods
    has_left boolean not null default false,
    check (has_left or shipment is null)
);
create index gifts_of_sender on gifts (sender, day);
create index gifts_of_receiver on gifts (receiver, day);
create index gifts_on_the_road on gifts (shipment) where shipment is not null;
create index gifts_day on gifts (day);
