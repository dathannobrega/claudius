#include "text.h"

#include "core/encoding.h"
#include "core/lang.h"
#include "core/locale.h"
#include "game/resource.h"
#include "online/client/net.h"

#include <stdio.h>
#include <string.h>
#include <time.h>

#define NUM_BUFFERS 96
/* Of the names in the texts of the original game */
#define LEGION_NAME_GROUP 138
#define NUM_ORIGINAL_LEGIONS 10
/* As claudius_protocol::is_valid_name */
#define MIN_NAME_LENGTH 3
#define MAX_NAME_LENGTH 32

static struct {
    uint8_t buffers[NUM_BUFFERS][ONLINE_TEXT_SIZE];
    int next;
} data;

static uint8_t *next_buffer(void)
{
    data.next = (data.next + 1) % NUM_BUFFERS;
    data.buffers[data.next][0] = 0;
    return data.buffers[data.next];
}

static int is_argument(uint8_t c)
{
    return c >= '1' && c <= '3';
}

const uint8_t *online_text(translation_key key, const uint8_t *arg1, const uint8_t *arg2, const uint8_t *arg3)
{
    const uint8_t *args[] = { arg1, arg2, arg3 };
    const uint8_t *text = translation_for(key);
    uint8_t *result = next_buffer();
    int length = 0;
    int is_skipping = 0;
    while (*text && length < ONLINE_TEXT_SIZE - 1) {
        if (text[0] == '{' && is_argument(text[1]) && text[2] == ':') {
            // {1:load|loads}: the first one if the first argument is 1
            const uint8_t *number = args[text[1] - '1'];
            int is_one = number && number[0] == '1' && !number[1];
            text += 3;
            while (!is_one && *text && *text++ != '|') {}
        } else if (*text == '|') {
            is_skipping = 1;
            text++;
        } else if (*text == '}') {
            is_skipping = 0;
            text++;
        } else if (is_skipping) {
            text++;
        } else if (text[0] == '%' && is_argument(text[1])) {
            const uint8_t *arg = args[text[1] - '1'];
            while (arg && *arg && length < ONLINE_TEXT_SIZE - 1) {
                result[length++] = *arg++;
            }
            text += 2;
        } else {
            result[length++] = *text++;
        }
    }
    result[length] = 0;
    return result;
}

void online_text_copy_from_utf8(const char *utf8, uint8_t *text, int size)
{
    encoding_from_utf8(utf8, text, size);
    for (; *text; text++) {
        if (*text < ' ') {
            *text = ' ';
        }
    }
}

const uint8_t *online_text_from_utf8(const char *utf8)
{
    uint8_t *result = next_buffer();
    online_text_copy_from_utf8(utf8, result, ONLINE_TEXT_SIZE);
    return result;
}

const uint8_t *online_text_number(int64_t number)
{
    const uint8_t *separator = translation_for(TR_ONLINE_THOUSANDS_SEPARATOR);
    char digits[24];
    int length = snprintf(digits, sizeof(digits), "%lld", (long long) number);
    int first_digit = number < 0;
    uint8_t *result = next_buffer();
    int position = 0;
    for (int i = 0; i < length; i++) {
        if (i > first_digit && (length - i) % 3 == 0) {
            for (const uint8_t *c = separator; *c; c++) {
                result[position++] = *c;
            }
        }
        result[position++] = digits[i];
    }
    result[position] = 0;
    return result;
}

const uint8_t *online_text_duration(int64_t millis)
{
    int64_t seconds = millis > 0 ? (millis + 999) / 1000 : 0;
    int64_t minutes = seconds / 60;
    int64_t hours = minutes / 60;
    if (hours >= 24) {
        return online_text(TR_ONLINE_DAYS_HOURS, online_text_number(hours / 24), online_text_number(hours % 24), 0);
    }
    if (hours > 0) {
        return online_text(TR_ONLINE_HOURS_MINUTES, online_text_number(hours), online_text_number(minutes % 60), 0);
    }
    if (minutes > 0) {
        return online_text(TR_ONLINE_MINUTES_SECONDS, online_text_number(minutes), online_text_number(seconds % 60), 0);
    }
    return online_text(TR_ONLINE_SECONDS, online_text_number(seconds), 0, 0);
}

const uint8_t *online_text_until(int64_t server_time)
{
    return online_text_duration(server_time - cn_server_time());
}

const uint8_t *online_text_until_short(int64_t server_time)
{
    int64_t millis = server_time - cn_server_time();
    int64_t minutes = millis > 0 ? (millis + 59999) / 60000 : 0;
    if (minutes > 99) {
        return online_text(TR_ONLINE_HOURS, online_text_number((minutes + 59) / 60), 0, 0);
    }
    return online_text(TR_ONLINE_MINUTES, online_text_number(minutes), 0, 0);
}

int online_text_utc_offset(void)
{
    time_t now = time(0);
    struct tm local = *localtime(&now);
    struct tm utc = *gmtime(&now);
    int minutes = (local.tm_hour - utc.tm_hour) * 60 + local.tm_min - utc.tm_min;
    if (local.tm_year != utc.tm_year) {
        minutes += local.tm_year > utc.tm_year ? 24 * 60 : -24 * 60;
    } else if (local.tm_yday != utc.tm_yday) {
        minutes += local.tm_yday > utc.tm_yday ? 24 * 60 : -24 * 60;
    }
    return minutes;
}

const uint8_t *online_text_clock(int minute_utc)
{
    int minute = (minute_utc + online_text_utc_offset() + 2 * 24 * 60) % (24 * 60);
    uint8_t *result = next_buffer();
    snprintf((char *) result, ONLINE_TEXT_SIZE, "%d:%02d", minute / 60, minute % 60);
    return result;
}

const uint8_t *online_text_moment(int64_t server_time)
{
    const int64_t hour = 3600000;
    int64_t age = cn_server_time() - server_time;
    if (age < 18 * hour) {
        return online_text_clock((int) (server_time / 60000 % (24 * 60)));
    }
    return online_text(TR_ONLINE_DAYS_AGO, online_text_number((age + 12 * hour) / (24 * hour)), 0, 0);
}

/** The original game has its own words for these, but in its own language. Fish, gold and the like are always ours */
static translation_key own_name_of_resource(int resource)
{
    switch (resource) {
        case RESOURCE_WHEAT: return TR_ONLINE_RESOURCE_WHEAT;
        case RESOURCE_VEGETABLES: return TR_ONLINE_RESOURCE_VEGETABLES;
        case RESOURCE_FRUIT: return TR_ONLINE_RESOURCE_FRUIT;
        case RESOURCE_OLIVES: return TR_ONLINE_RESOURCE_OLIVES;
        case RESOURCE_VINES: return TR_ONLINE_RESOURCE_VINES;
        case RESOURCE_MEAT: return TR_ONLINE_RESOURCE_MEAT;
        case RESOURCE_WINE: return TR_ONLINE_RESOURCE_WINE;
        case RESOURCE_OIL: return TR_ONLINE_RESOURCE_OIL;
        case RESOURCE_IRON: return TR_ONLINE_RESOURCE_IRON;
        case RESOURCE_TIMBER: return TR_ONLINE_RESOURCE_TIMBER;
        case RESOURCE_CLAY: return TR_ONLINE_RESOURCE_CLAY;
        case RESOURCE_MARBLE: return TR_ONLINE_RESOURCE_MARBLE;
        case RESOURCE_WEAPONS: return TR_ONLINE_RESOURCE_WEAPONS;
        case RESOURCE_FURNITURE: return TR_ONLINE_RESOURCE_FURNITURE;
        case RESOURCE_POTTERY: return TR_ONLINE_RESOURCE_POTTERY;
        case RESOURCE_DENARII: return TR_ONLINE_RESOURCE_DENARII;
        default: return TRANSLATION_MAX_KEY;
    }
}

const uint8_t *online_text_resource(int resource)
{
    if (resource <= RESOURCE_NONE || resource >= RESOURCE_ALL) {
        return translation_for(TR_ONLINE_NOTHING);
    }
    translation_key own_name = own_name_of_resource(resource);
    if (own_name != TRANSLATION_MAX_KEY && translation_language() != locale_last_determined_language()) {
        return translation_for(own_name);
    }
    return resource_get_data(resource)->text;
}

const uint8_t *online_text_legion(int name_group, int name_id)
{
    if (name_group == LEGION_NAME_GROUP && name_id >= 0 && name_id < NUM_ORIGINAL_LEGIONS &&
        translation_language() != locale_last_determined_language()) {
        return translation_for(TR_ONLINE_LEGION_NAME_FIRST + name_id);
    }
    return lang_get_string(name_group, name_id);
}

const uint8_t *online_text_reply(int reply_code)
{
    if (reply_code <= CN_REPLY_OK || reply_code > CN_REPLY_EMPIRE_QUOTA_EXCEEDED) {
        reply_code = CN_REPLY_INTERNAL;
    }
    return translation_for(TR_ONLINE_REPLY_NOT_FOUND + reply_code - CN_REPLY_NOT_FOUND);
}

const uint8_t *online_text_error(int error_code)
{
    if (error_code <= CN_ERROR_NONE || error_code > CN_ERROR_LOST) {
        error_code = CN_ERROR_LOST;
    }
    return translation_for(TR_ONLINE_ERROR_BAD_ADDRESS + error_code - CN_ERROR_BAD_ADDRESS);
}

int online_text_name_to_utf8(const uint8_t *text, char *name)
{
    char utf8[4 * CN_NAME_SIZE];
    encoding_to_utf8(text, utf8, sizeof(utf8), 0);
    const char *start = utf8;
    while (*start == ' ') {
        start++;
    }
    size_t length = strlen(start);
    while (length && start[length - 1] == ' ') {
        length--;
    }
    if (length >= CN_NAME_SIZE) {
        *name = 0;
        return 0;
    }
    memcpy(name, start, length);
    name[length] = 0;
    int num_characters = 0;
    for (const char *c = name; *c; c++) {
        num_characters += (*c & 0xc0) != 0x80;
    }
    return num_characters >= MIN_NAME_LENGTH && num_characters <= MAX_NAME_LENGTH;
}
