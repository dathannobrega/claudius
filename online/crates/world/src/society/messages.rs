//! What players write to each other. Everything is one table, and a conversation is a pair of numbers there: see
//! [`Room`]. Nobody can name a room: they say with whom they talk, and the server knows who they are.

use super::config::millis;
use super::{alliances, config, may_reach, notify, proposals, publish_to};
use crate::atlas::is_filler;
use crate::empire::Unit;
use anyhow::Result;
use claudius_protocol::{
    AccountId, AllianceId, Conversation, Message, MessageId, RequestError, ServerMessage, SocietyNotice, SocietyUpdate,
    MAX_CHAT,
};
use tokio_postgres::Row;

/// For whoever connects. With more people than this nobody talks at once.
const MAX_CONVERSATIONS: i64 = 100;
/// Messages in one update.
const HISTORY_PART: usize = 50;
/// More than anybody needs.
const MAX_SILENCED: i64 = 200;
/// Of one unit.
const MAX_OLD: i64 = 500;

/// Where a conversation is in the table: `one` and `other`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Room(i64, i64);

const EMPIRE: Room = Room(0, 0);

impl Room {
    fn of_players(a: AccountId, b: AccountId) -> Room {
        Room(a.min(b), a.max(b))
    }

    fn of_alliance(id: AllianceId) -> Room {
        Room(0, id)
    }
}

/// One line, without anything that is not seen or that changes how the rest is shown.
pub fn clean(text: &str) -> String {
    let is_invisible = |c: char| match c {
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{feff}' => true,
        c if is_filler(c) => true,
        c => ['\u{200b}'..='\u{200f}', '\u{2028}'..='\u{202e}', '\u{2060}'..='\u{206f}'].iter().any(|r| r.contains(&c)),
    };
    let visible = text.chars().map(|c| if c.is_whitespace() { ' ' } else { c });
    let line: String = visible.filter(|&c| !c.is_control() && !is_invisible(c)).take(MAX_CHAT).collect();
    line.trim().into()
}

async fn write(unit: &Unit, room: Room, author: AccountId, text: &str, kept: u32) -> Result<MessageId> {
    let sql = "insert into messages (one, other, author, text, at) values ($1, $2, $3, $4, $5) returning id";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 5] = [&room.0, &room.1, &author, &text, &unit.now()];
    let id = unit.db().query_one(&unit.prepare(sql).await?, &args).await?.get(0);
    let sql = "delete from messages where one = $1 and other = $2 and id <=
                   (select id from messages where one = $1 and other = $2 order by id desc offset $3 limit 1)";
    unit.db().execute(&unit.prepare(sql).await?, &[&room.0, &room.1, &i64::from(kept)]).await?;
    Ok(id)
}

/// A line in the chat of the empire, already cleaned.
pub async fn say(unit: &mut Unit, account: AccountId, name: &str, text: &str) -> Result<()> {
    write(unit, EMPIRE, account, text, config().messages.chat_kept).await?;
    let at = unit.now();
    unit.say(ServerMessage::Chat { from: name.into(), text: text.into(), at });
    Ok(())
}

/// What was said in the empire lately, for whoever comes now.
pub async fn chat_history(unit: &Unit, account: AccountId) -> Result<Vec<ServerMessage>> {
    let sql = "select a.name, m.text, m.at from messages m join accounts a on a.id = m.author
               where m.one = 0 and m.other = 0
                   and not exists (select 1 from silences where account = $1 and silenced = m.author)
               order by m.id";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&account]).await?;
    let line = |row: &Row| ServerMessage::Chat { from: row.get(0), text: row.get(1), at: row.get(2) };
    Ok(rows.iter().map(line).collect())
}

/// `SendMessage`
pub async fn send(
    unit: &mut Unit,
    account: AccountId,
    to: Conversation,
    text: &str,
) -> Result<Result<(), RequestError>> {
    let text = clean(text);
    if text.is_empty() {
        return Ok(Err(RequestError::Invalid));
    }
    // whoever hears it, and what the conversation is for them
    let (room, listeners) = match to {
        Conversation::Player(other) => {
            if let Err(refusal) = may_reach(unit, account, other).await? {
                return Ok(Err(refusal));
            }
            (Room::of_players(account, other), vec![(other, Conversation::Player(account))])
        }
        Conversation::Alliance => {
            let Some(alliance) = alliances::of(unit, account).await? else { return Ok(Err(RequestError::NotFound)) };
            let mut listeners = Vec::new();
            for member in alliance.members {
                if member != account && !has_silenced(unit, member, account).await? {
                    listeners.push((member, to));
                }
            }
            (Room::of_alliance(alliance.id), listeners)
        }
    };
    let sql = "select count(*) from messages where author = $1 and at > $2 and other <> 0";
    let since = unit.now() - 60_000;
    let written: i64 = unit.db().query_one(&unit.prepare(sql).await?, &[&account, &since]).await?.get(0);
    if written >= config().messages.per_minute.into() {
        return Ok(Err(RequestError::RateLimited));
    }
    let id = write(unit, room, account, &text, config().messages.kept).await?;
    // whoever answers has read the others
    mark_read(unit, account, room, id).await?;
    let at = unit.now();
    publish_to(
        unit,
        account,
        SocietyUpdate::Message(Message { id, with: to, author: account, text: text.clone(), at }),
    );
    for (listener, with) in listeners {
        publish_to(
            unit,
            listener,
            SocietyUpdate::Message(Message { id, with, author: account, text: text.clone(), at }),
        );
        notify(unit, listener, SocietyNotice::Message { with, by: account });
    }
    Ok(Ok(()))
}

async fn has_silenced(unit: &Unit, account: AccountId, other: AccountId) -> Result<bool> {
    let sql = "select exists (select 1 from silences where account = $1 and silenced = $2)";
    Ok(unit.db().query_one(&unit.prepare(sql).await?, &[&account, &other]).await?.get(0))
}

async fn mark_read(unit: &Unit, account: AccountId, room: Room, last: MessageId) -> Result<()> {
    let sql = "insert into messages_read (account, one, other, last) values ($1, $2, $3, $4)
               on conflict (account, one, other) do update set last = greatest(messages_read.last, excluded.last)";
    unit.db().execute(&unit.prepare(sql).await?, &[&account, &room.0, &room.1, &last]).await?;
    Ok(())
}

/// The room, and the last message that is not for this player: it was written before they came.
async fn room(unit: &Unit, account: AccountId, with: Conversation) -> Result<Option<(Room, MessageId)>> {
    match with {
        // the numbers of the players begin at 1, and with a smaller one this would be somebody else's room
        Conversation::Player(other) if other > 0 && other != account => Ok(Some((Room::of_players(account, other), 0))),
        Conversation::Player(_) => Ok(None),
        Conversation::Alliance => {
            let sql = "select alliance, heard_from from alliance_members where account = $1";
            let row = unit.db().query_opt(&unit.prepare(sql).await?, &[&account]).await?;
            Ok(row.map(|row| (Room::of_alliance(row.get(0)), row.get(1))))
        }
    }
}

/// `ReadMessages`
pub async fn read(
    unit: &mut Unit,
    account: AccountId,
    with: Conversation,
    known: MessageId,
) -> Result<Result<(), RequestError>> {
    let Some((room, heard_from)) = room(unit, account, with).await? else { return Ok(Err(RequestError::NotFound)) };
    // two players that silence each other can still read what they wrote before
    let sql = "select id, author, text, at from messages m
               where one = $1 and other = $2 and id > greatest($3, $4::bigint) and (one > 0 or not exists
                   (select 1 from silences where account = $5 and silenced = m.author))
               order by id";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 5] = [&room.0, &room.1, &known, &heard_from, &account];
    let rows = unit.db().query(&unit.prepare(sql).await?, &args).await?;
    let message = |row: &Row| Message { id: row.get(0), with, author: row.get(1), text: row.get(2), at: row.get(3) };
    let messages: Vec<Message> = rows.iter().map(message).collect();
    for part in messages.chunks(HISTORY_PART) {
        publish_to(unit, account, SocietyUpdate::History(part.to_vec()));
    }
    let sql = "select coalesce(max(id), 0), coalesce(max(at) filter (where one > 0 or not exists
                   (select 1 from silences where account = $4 and silenced = m.author)), 0)
               from messages m where one = $1 and other = $2 and id > $3";
    let args: [&(dyn tokio_postgres::types::ToSql + Sync); 4] = [&room.0, &room.1, &heard_from, &account];
    let row = unit.db().query_one(&unit.prepare(sql).await?, &args).await?;
    if row.get::<_, MessageId>(0) > 0 {
        mark_read(unit, account, room, row.get(0)).await?;
    }
    publish_to(unit, account, SocietyUpdate::Conversation { with, unread: 0, last: row.get(1) });
    Ok(Ok(()))
}

/// `Silence`
pub async fn silence(
    unit: &mut Unit,
    account: AccountId,
    other: AccountId,
    silent: bool,
) -> Result<Result<(), RequestError>> {
    let sql = "select name from accounts where id = $1 and id <> $2";
    let Some(row) = unit.db().query_opt(&unit.prepare(sql).await?, &[&other, &account]).await? else {
        return Ok(Err(RequestError::NotFound));
    };
    if silent {
        let sql = "select count(*) from silences where account = $1";
        if unit.db().query_one(&unit.prepare(sql).await?, &[&account]).await?.get::<_, i64>(0) >= MAX_SILENCED {
            return Ok(Err(RequestError::LimitReached));
        }
        let sql = "insert into silences (account, silenced) values ($1, $2) on conflict do nothing";
        unit.db().execute(&unit.prepare(sql).await?, &[&account, &other]).await?;
        proposals::close_between(unit, account, other).await?;
    } else {
        let sql = "delete from silences where account = $1 and silenced = $2";
        unit.db().execute(&unit.prepare(sql).await?, &[&account, &other]).await?;
    }
    publish_to(unit, account, SocietyUpdate::Silenced { account: other, name: row.get(0), silent });
    // the messages of the other one in the alliance disappear, or come back
    let with = Conversation::Alliance;
    if room(unit, account, with).await?.is_some() {
        let all = conversations(unit, account).await?;
        let is_it =
            |update: &SocietyUpdate| matches!(update, SocietyUpdate::Conversation { with: Conversation::Alliance, .. });
        let nothing = SocietyUpdate::Conversation { with, unread: 0, last: 0 };
        publish_to(unit, account, all.into_iter().find(is_it).unwrap_or(nothing));
    }
    Ok(Ok(()))
}

/// Somebody left it.
pub async fn forget_alliance(unit: &Unit, account: AccountId, id: AllianceId) -> Result<()> {
    let sql = "delete from messages_read where account = $1 and one = 0 and other = $2";
    unit.db().execute(&unit.prepare(sql).await?, &[&account, &id]).await?;
    Ok(())
}

/// Nobody is in it any more.
pub async fn delete_alliance(unit: &Unit, id: AllianceId) -> Result<()> {
    let sql = "delete from messages where one = 0 and other = $1";
    unit.db().execute(&unit.prepare(sql).await?, &[&id]).await?;
    Ok(())
}

pub async fn delete_old(unit: &Unit) -> Result<()> {
    let sql = "delete from messages where id in (select id from messages where at <= $1 order by at limit $2)";
    let oldest = unit.now() - millis(config().messages.lifetime);
    unit.db().execute(&unit.prepare(sql).await?, &[&oldest, &MAX_OLD]).await?;
    Ok(())
}

/// The conversations without their messages, and whom the player silenced.
pub async fn snapshot(unit: &Unit, account: AccountId) -> Result<Vec<SocietyUpdate>> {
    let mut updates = Vec::new();
    let sql = "select s.silenced, a.name from silences s join accounts a on a.id = s.silenced
               where s.account = $1 order by 1";
    for row in unit.db().query(&unit.prepare(sql).await?, &[&account]).await? {
        updates.push(SocietyUpdate::Silenced { account: row.get(0), name: row.get(1), silent: true });
    }
    updates.extend(conversations(unit, account).await?);
    Ok(updates)
}

/// Those where something was said, the last one first.
async fn conversations(unit: &Unit, account: AccountId) -> Result<Vec<SocietyUpdate>> {
    let sql = "with mine as (
                   select id, one, other, author, at from messages where one = $1
                   union all select id, one, other, author, at from messages where other = $1 and one > 0
                   union all select m.id, m.one, m.other, m.author, m.at from messages m join alliance_members a
                       on a.account = $1 and m.one = 0 and m.other = a.alliance and m.id > a.heard_from
                       where not exists (select 1 from silences where account = $1 and silenced = m.author))
               select m.one, m.other, max(m.at),
                   (count(*) filter (where m.author <> $1 and m.id > coalesce(r.last, 0)))::int
               from mine m left join messages_read r on r.account = $1 and r.one = m.one and r.other = m.other
               group by m.one, m.other order by max(m.id) desc limit $2";
    let rows = unit.db().query(&unit.prepare(sql).await?, &[&account, &MAX_CONVERSATIONS]).await?;
    let conversation = |row: &Row| {
        let with = match (row.get(0), row.get(1)) {
            (0, _) => Conversation::Alliance,
            (one, other) => Conversation::Player(if one == account { other } else { one }),
        };
        SocietyUpdate::Conversation { with, unread: row.get(3), last: row.get(2) }
    };
    Ok(rows.iter().map(conversation).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_one_visible_line() {
        assert_eq!(clean("  ave\u{7}\nCaesar\u{202e}! "), "ave Caesar!");
        assert_eq!(clean("\u{200b}\n\t"), "");
        assert_eq!(clean(&"é".repeat(400)).chars().count(), MAX_CHAT);
    }
}
