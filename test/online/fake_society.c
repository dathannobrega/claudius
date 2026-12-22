#include "fake_net.h"

#include "game/resource.h"
#include "online/client/net.h"

#include <stdio.h>
#include <string.h>

/* The part of net.h about pacts, alliances and messages in the invented empire. Who governs a city is known by name */

#define MAX_GOVERNORS 40
#define MAX_ALLIANCES 12
#define MAX_MESSAGES 300
#define MAX_MEMBERS 10
#define HOUR 3600000ll

typedef struct {
    int64_t with;
    cn_message message;
} kept_message;

static struct {
    int is_ready;
    cn_governor governors[MAX_GOVERNORS];     /* The player first. The account is the position + 1 */
    int num_governors;
    cn_alliance alliances[MAX_ALLIANCES];
    int num_alliances;
    kept_message messages[MAX_MESSAGES];
    int num_messages;
    int unread_alliance;
    int64_t last_alliance_message;
    int goods_left;
    int goods_left_to_allies;
    int64_t next_id;
    int order[MAX_GOVERNORS];                 /* How they are shown */
} society;

/* ---- Who there is ---- */

static cn_governor *me(void)
{
    return &society.governors[0];
}

static cn_governor *find_account(int64_t account)
{
    return account > 0 && account <= society.num_governors ? &society.governors[account - 1] : 0;
}

static cn_governor *find_name(const char *name)
{
    for (int i = 0; i < society.num_governors; i++) {
        if (strncmp(society.governors[i].name, name, strlen(name)) == 0) {
            return &society.governors[i];
        }
    }
    return 0;
}

static cn_governor *add_governor(const char *name)
{
    if (society.num_governors == MAX_GOVERNORS) {
        return 0;
    }
    cn_governor *governor = &society.governors[society.num_governors++];
    memset(governor, 0, sizeof(cn_governor));
    governor->account = society.num_governors;
    snprintf(governor->name, CN_NAME_SIZE, "%s", name);
    return governor;
}

static void join(cn_governor *governor, const cn_alliance *alliance)
{
    governor->alliance = alliance ? alliance->id : 0;
    snprintf(governor->alliance_name, CN_NAME_SIZE, "%s", alliance ? alliance->name : "");
    for (int i = 0; alliance && governor == me() && i < society.num_governors; i++) {
        society.governors[i].invitation_to_me = 0;
    }
}

static cn_alliance *found(cn_governor *founder, const char *name)
{
    if (society.num_alliances == MAX_ALLIANCES) {
        return 0;
    }
    cn_alliance *alliance = &society.alliances[society.num_alliances++];
    memset(alliance, 0, sizeof(cn_alliance));
    alliance->id = ++society.next_id;
    alliance->founder = founder->account;
    snprintf(alliance->name, CN_NAME_SIZE, "%s", name);
    snprintf(alliance->founder_name, CN_NAME_SIZE, "%s", founder->name);
    join(founder, alliance);
    return alliance;
}

/** What follows from the cities and from who is in which alliance */
static void refresh(void)
{
    if (cn_get_state() < CN_STATE_ONLINE || !cn_city_count()) {
        return;
    }
    if (!society.is_ready) {
        memset(&society, 0, sizeof(society));
        society.is_ready = 1;
        society.goods_left = 100;
        society.goods_left_to_allies = 300;
        society.next_id = 5000;
        add_governor(fake_net_player());
    }
    for (int i = 0; i < society.num_governors; i++) {
        society.governors[i].city = 0;
        society.governors[i].population = 0;
    }
    for (int i = 0; i < cn_city_count(); i++) {
        cn_city city;
        cn_city_get(i, &city);
        cn_governor *governor = city.mine ? me() : find_name(city.owner);
        if (!governor) {
            governor = add_governor(city.owner);
        }
        if (governor) {
            if (!governor->city) {
                governor->city = city.id;
                governor->online = city.online;
            }
            governor->population += city.population;
        }
    }
    me()->is_me = 1;
    if (!society.num_alliances) {
        found(find_account(3), "Foedus Mauretaniae");
        found(find_account(5), "Os Netos de R\xc3\xb4mulo e Remo da Lusit\xc3\xa2nia");
        join(find_account(6), &society.alliances[0]);
        join(find_account(8), &society.alliances[0]);
        join(find_account(9), &society.alliances[1]);
    }
    for (int i = 0; i < society.num_alliances; i++) {
        cn_alliance *alliance = &society.alliances[i];
        alliance->members = 0;
        alliance->mine = me()->alliance == alliance->id;
        for (int k = 0; k < society.num_governors; k++) {
            alliance->members += society.governors[k].alliance == alliance->id;
        }
        if (!alliance->members) {
            society.alliances[i--] = society.alliances[--society.num_alliances];
        }
    }
    for (int i = 1; i < society.num_governors; i++) {
        cn_governor *governor = &society.governors[i];
        if (me()->alliance && governor->alliance == me()->alliance) {
            governor->peace = CN_PEACE_ALLIED;
        } else if (governor->peace == CN_PEACE_ALLIED) {
            governor->peace = CN_PEACE_ENDING;
            governor->peace_ends = cn_server_time() + 24 * HOUR;
        }
    }
}

/** The player, who waits for an answer, the friends, the others */
static int rank(const cn_governor *governor)
{
    return governor == me() ? 0 : governor->offer_to_me || governor->invitation_to_me ? 1 : governor->peace ? 2 : 3;
}

static void sort_governors(void)
{
    for (int i = 0; i < society.num_governors; i++) {
        const cn_governor *governor = &society.governors[i];
        int position = i;
        for (; position > 0; position--) {
            const cn_governor *other = &society.governors[society.order[position - 1]];
            int difference = rank(other) - rank(governor);
            if (difference < 0 || (difference == 0 && strcmp(other->name, governor->name) <= 0)) {
                break;
            }
            society.order[position] = society.order[position - 1];
        }
        society.order[position] = i;
    }
}

void fake_society_reset(void)
{
    society.is_ready = 0;
}

/* ---- What happens ---- */

static cn_event *tell(int notice, const cn_governor *governor)
{
    cn_event *event = fake_net_push_event(CN_EVENT_SOCIETY);
    event->value = notice;
    if (governor) {
        event->id = governor->account;
        event->city = governor->city;
        snprintf(event->name, CN_NAME_SIZE, "%s", governor->name);
    }
    return event;
}

static void say(int64_t with, const cn_governor *author, const char *text, int hours_ago)
{
    if (society.num_messages == MAX_MESSAGES) {
        memmove(society.messages, &society.messages[1], (MAX_MESSAGES - 1) * sizeof(kept_message));
        society.num_messages--;
    }
    kept_message *kept = &society.messages[society.num_messages++];
    memset(kept, 0, sizeof(kept_message));
    kept->with = with;
    kept->message.id = ++society.next_id;
    kept->message.author = author->account;
    kept->message.time = cn_server_time() - hours_ago * HOUR;
    kept->message.mine = author == me();
    snprintf(kept->message.author_name, CN_NAME_SIZE, "%s", author->name);
    snprintf(kept->message.text, CN_TEXT_SIZE, "%s", text);
    int is_unread = author != me();
    if (with) {
        find_account(with)->last_message = kept->message.time;
        find_account(with)->unread += is_unread;
    } else {
        society.last_alliance_message = kept->message.time;
        society.unread_alliance += is_unread;
    }
    if (is_unread && !hours_ago) {
        cn_event *event = tell(CN_SOCIETY_MESSAGE, author);
        event->extra = !with;
        snprintf(event->text, CN_TEXT_SIZE, "%s", text);
    }
}

static void tell_goods(int notice, int64_t from, int64_t to, int resource, int loads)
{
    cn_event *event = tell(notice, 0);
    event->id = from;
    event->city = to;
    event->resource = resource;
    event->extra = loads;
    event->time = cn_server_time() + HOUR / 2;
}

/** A bit of everything */
static void invent_dealings(void)
{
    find_account(4)->peace = CN_PEACE_PACT;
    find_account(7)->peace = CN_PEACE_ENDING;
    find_account(7)->peace_ends = cn_server_time() + 23 * HOUR + HOUR / 6;
    find_account(10)->silenced = 1;
    find_account(8)->offer_to_me = ++society.next_id;
    find_account(9)->invitation_to_me = ++society.next_id;
    find_account(2)->offer_by_me = ++society.next_id;
    static const char *lines[] = {
        "Salve! Vi que voc\xc3\xaa tem m\xc3\xa1rmore de sobra", "Tenho sim. Troco por ferro",
        "Mando 20 cargas de ferro hoje mesmo, e depois a gente conversa sobre a paz entre as nossas cidades",
        "Combinado!"
    };
    for (int i = 0; i < 14; i++) {
        say(4, i % 2 ? me() : find_account(4), lines[i % 4], 80 - i * 6 > 0 ? 80 - i * 6 : 1);
    }
    say(8, find_account(8), "Ave! Somos vizinhos, melhor sermos amigos", 30);
    say(9, find_account(9), "\xd0\x9f\xd1\x80\xd0\xb8\xd0\xb2\xd0\xb5\xd1\x82", 3);
}

/** The player leads an alliance with as many members as there can be */
static void invent_own_alliance(void)
{
    cn_alliance *alliance = found(me(), "Legio Nona");
    for (int i = 1; i < society.num_governors && i < MAX_MEMBERS && alliance; i++) {
        join(&society.governors[i], alliance);
    }
    refresh();
    say(0, find_account(4), "Quem pode mandar trigo para T\xc3\xadngis? Estamos sem nada", 5);
    say(0, find_account(6), "Mando 15 cargas agora", 4);
}

/** The first word, and what comes after "|" */
void fake_society_command(const char *command)
{
    refresh();
    char name[CN_NAME_SIZE] = "";
    const char *text = strchr(command, '|');
    const char *space = strchr(command, ' ');
    if (space) {
        snprintf(name, CN_NAME_SIZE, "%.*s", text ? (int) (text - space - 1) : CN_NAME_SIZE, space + 1);
    }
    cn_governor *other = *name ? find_name(name) : 0;
    if (strcmp(command, "busy") == 0) {
        invent_dealings();
    } else if (strcmp(command, "own alliance") == 0) {
        invent_own_alliance();
    } else if (strncmp(command, "offer ", 6) == 0 && other) {
        other->offer_to_me = ++society.next_id;
        tell(CN_SOCIETY_PACT_OFFERED, other);
    } else if (strncmp(command, "invite ", 7) == 0 && other && other->alliance) {
        other->invitation_to_me = ++society.next_id;
        snprintf(tell(CN_SOCIETY_INVITED, other)->text, CN_TEXT_SIZE, "%s", other->alliance_name);
    } else if (strncmp(command, "accept ", 7) == 0 && other) {
        if (other->offer_by_me) {
            other->offer_by_me = 0;
            other->peace = CN_PEACE_PACT;
            tell(CN_SOCIETY_PACT_MADE, other);
        }
        if (other->invitation_by_me) {
            other->invitation_by_me = 0;
            snprintf(other->alliance_name, CN_NAME_SIZE, "%s", me()->alliance_name);
            other->alliance = me()->alliance;
            tell(CN_SOCIETY_MEMBER_JOINED, other);
        }
    } else if (strncmp(command, "end ", 4) == 0 && other) {
        other->peace = CN_PEACE_ENDING;
        other->peace_ends = cn_server_time() + 24 * HOUR;
        tell(CN_SOCIETY_PACT_ENDING, other)->time = other->peace_ends;
    } else if (strncmp(command, "message ", 8) == 0 && other && text) {
        say(other->account, other, text + 1, 0);
    } else if (strncmp(command, "alliance ", 9) == 0 && other && text) {
        say(0, other, text + 1, 0);
    } else if (strncmp(command, "goods ", 6) == 0 && other && me()->city) {
        tell_goods(CN_SOCIETY_GOODS_LEFT, other->city, me()->city, RESOURCE_WHEAT, 20);
        tell_goods(CN_SOCIETY_GOODS_ARRIVED, other->city, me()->city, RESOURCE_IRON, 12);
    } else if (strcmp(command, "removed") == 0) {
        snprintf(tell(CN_SOCIETY_REMOVED, 0)->text, CN_TEXT_SIZE, "%s", me()->alliance_name);
        join(me(), 0);
    }
    refresh();
}

/* ---- Reading ---- */

void cn_society_get(cn_society *out)
{
    refresh();
    memset(out, 0, sizeof(cn_society));
    out->peace_notice = 24 * HOUR;
    out->max_members = MAX_MEMBERS;
    out->largest_shipment = 200;
    if (!society.is_ready) {
        return;
    }
    out->alliance = me()->alliance;
    out->last_alliance_message = society.last_alliance_message;
    out->goods_left = society.goods_left;
    out->goods_left_to_allies = society.goods_left_to_allies;
    out->unread = out->unread_alliance = me()->alliance ? society.unread_alliance : 0;
    for (int i = 0; i < society.num_alliances; i++) {
        out->is_founder |= society.alliances[i].mine && society.alliances[i].founder == me()->account;
    }
    for (int i = 0; i < society.num_governors; i++) {
        out->waiting += (society.governors[i].offer_to_me != 0) + (society.governors[i].invitation_to_me != 0);
        out->unread += society.governors[i].unread;
    }
}

int cn_governor_count(void)
{
    refresh();
    // the player only with a city
    return society.is_ready ? society.num_governors - !me()->city : 0;
}

int cn_governor_get(int index, cn_governor *out)
{
    if (index < 0 || index >= cn_governor_count()) {
        return 0;
    }
    sort_governors();
    *out = society.governors[society.order[index + !me()->city]];
    return 1;
}

int cn_governor_find(int64_t account, cn_governor *out)
{
    refresh();
    const cn_governor *governor = society.is_ready ? find_account(account) : 0;
    if (!governor || !governor->city) {
        return 0;
    }
    *out = *governor;
    return 1;
}

int cn_governor_of_city(int64_t city, cn_governor *out)
{
    for (int i = 0; i < cn_city_count(); i++) {
        cn_city found_city;
        if (cn_city_get(i, &found_city) && found_city.id == city) {
            refresh();
            const cn_governor *governor = found_city.mine ? me() : find_name(found_city.owner);
            return governor ? cn_governor_find(governor->account, out) : 0;
        }
    }
    return 0;
}

int cn_alliance_count(void)
{
    refresh();
    return society.is_ready ? society.num_alliances : 0;
}

int cn_alliance_get(int index, cn_alliance *out)
{
    if (index < 0 || index >= cn_alliance_count()) {
        return 0;
    }
    // the own one first
    int own = 0;
    while (own < society.num_alliances && !society.alliances[own].mine) {
        own++;
    }
    if (own < society.num_alliances) {
        index = index == 0 ? own : index <= own ? index - 1 : index;
    }
    *out = society.alliances[index];
    return 1;
}

int cn_member_count(int64_t alliance)
{
    int count = 0;
    refresh();
    for (int i = 0; i < society.num_governors && alliance; i++) {
        count += society.governors[i].alliance == alliance;
    }
    return count;
}

int cn_member_get(int64_t alliance, int index, cn_governor *out)
{
    refresh();
    for (int i = 0; i < society.num_governors && alliance; i++) {
        if (society.governors[i].alliance == alliance && index-- == 0) {
            *out = society.governors[i];
            return 1;
        }
    }
    return 0;
}

int cn_message_count(int64_t with)
{
    int count = 0;
    for (int i = 0; i < society.num_messages; i++) {
        count += society.messages[i].with == with;
    }
    return count;
}

int cn_message_get(int64_t with, int index, cn_message *out)
{
    for (int i = 0; i < society.num_messages && index >= 0; i++) {
        if (society.messages[i].with == with && index-- == 0) {
            *out = society.messages[i].message;
            return 1;
        }
    }
    return 0;
}

void cn_see_messages(int64_t with)
{
    cn_governor *other = find_account(with);
    if (other) {
        other->unread = 0;
    } else if (!with) {
        society.unread_alliance = 0;
    }
}

/* ---- What the player asks for ---- */

static int answer(int code)
{
    refresh();
    return fake_net_reply(code);
}

int cn_send_message(int64_t with, const char *text)
{
    if (with && (!find_account(with) || find_account(with)->silenced)) {
        return answer(CN_REPLY_REFUSED);
    }
    say(with, me(), text, 0);
    return answer(CN_REPLY_OK);
}

int cn_silence(int64_t account, int silent)
{
    find_account(account)->silenced = silent;
    return answer(CN_REPLY_OK);
}

int cn_offer_pact(int64_t account)
{
    cn_governor *other = find_account(account);
    if (fake_net_refuses()) {
        return answer(CN_REPLY_LIMIT_REACHED);
    }
    other->offer_by_me = ++society.next_id;
    return answer(CN_REPLY_OK);
}

int cn_end_pact(int64_t account)
{
    find_account(account)->peace = CN_PEACE_ENDING;
    find_account(account)->peace_ends = cn_server_time() + 24 * HOUR;
    return answer(CN_REPLY_OK);
}

int cn_answer_proposal(int64_t proposal, int accept)
{
    for (int i = 0; i < society.num_governors; i++) {
        cn_governor *other = &society.governors[i];
        if (other->offer_to_me == proposal) {
            other->offer_to_me = 0;
            if (accept) {
                other->peace = CN_PEACE_PACT;
                tell(CN_SOCIETY_PACT_MADE, other);
            }
            return answer(CN_REPLY_OK);
        }
        if (other->invitation_to_me == proposal) {
            if (accept && me()->alliance) {
                return answer(CN_REPLY_REFUSED);
            }
            other->invitation_to_me = 0;
            for (int j = 0; accept && j < society.num_alliances; j++) {
                if (society.alliances[j].id == other->alliance) {
                    join(me(), &society.alliances[j]);
                }
            }
            return answer(CN_REPLY_OK);
        }
    }
    return answer(CN_REPLY_NOT_FOUND);
}

int cn_withdraw_proposal(int64_t proposal)
{
    for (int i = 0; i < society.num_governors; i++) {
        cn_governor *other = &society.governors[i];
        if (other->offer_by_me == proposal) {
            other->offer_by_me = 0;
        }
        if (other->invitation_by_me == proposal) {
            other->invitation_by_me = 0;
        }
    }
    return answer(CN_REPLY_OK);
}

int cn_found_alliance(const char *name)
{
    for (int i = 0; i < society.num_alliances; i++) {
        if (strcmp(society.alliances[i].name, name) == 0) {
            return answer(CN_REPLY_TAKEN);
        }
    }
    found(me(), name);
    return answer(CN_REPLY_OK);
}

int cn_invite(int64_t account)
{
    find_account(account)->invitation_by_me = ++society.next_id;
    return answer(CN_REPLY_OK);
}

int cn_leave_alliance(void)
{
    join(me(), 0);
    return answer(CN_REPLY_OK);
}

int cn_remove_member(int64_t account)
{
    join(find_account(account), 0);
    return answer(CN_REPLY_OK);
}

int cn_send_goods(int64_t from, int64_t to, int32_t resource, int32_t quantity)
{
    cn_governor other;
    if (fake_net_refuses() || !cn_governor_of_city(to, &other)) {
        return answer(CN_REPLY_LIMIT_REACHED);
    }
    if (other.peace == CN_PEACE_ALLIED) {
        society.goods_left_to_allies -= quantity;
    } else {
        society.goods_left -= quantity;
    }
    fake_net_add_shipment(from, to, resource, quantity);
    tell_goods(CN_SOCIETY_GOODS_LEFT, from, to, resource, quantity);
    return answer(CN_REPLY_OK);
}
