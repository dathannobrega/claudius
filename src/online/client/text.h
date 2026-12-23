#ifndef ONLINE_CLIENT_TEXT_H
#define ONLINE_CLIENT_TEXT_H

#include "translation/translation.h"

#include <stdint.h>

/**
 * @file
 * Texts of the online game, in the encoding of the game's fonts.
 *
 * The functions return a buffer that stays valid until some dozens of calls later: enough to draw a screen, or to be an
 * argument of another text, but not to be kept.
 */

#define ONLINE_TEXT_SIZE 700

/**
 * The translation of `key` with %1, %2 and %3 replaced by the arguments, which may be 0 if they do not appear.
 * {1:load|loads} in it becomes "load" if the first argument is 1, and "loads" with any other number.
 */
const uint8_t *online_text(translation_key key, const uint8_t *arg1, const uint8_t *arg2, const uint8_t *arg3);

/** What arrives from the server: names, messages. What the font does not have becomes a question mark */
const uint8_t *online_text_from_utf8(const char *utf8);
void online_text_copy_from_utf8(const char *utf8, uint8_t *text, int size);

/** To be read, never to be parsed again: 23,580 or 23.580, as it is written in the language of our texts */
const uint8_t *online_text_number(int64_t number);

/** For example 2 d 4 h, 3 h 20 min, 5 min 10 s, 45 s */
const uint8_t *online_text_duration(int64_t millis);

/** The time that is left until a time of the server, nothing below zero */
const uint8_t *online_text_until(int64_t server_time);
/** The same in as few characters as possible, rounded up: 5 h, 12 min */
const uint8_t *online_text_until_short(int64_t server_time);

/** A minute of the day in UTC, as the player's clock shows it: 21:30 */
const uint8_t *online_text_clock(int minute_utc);

/** When something was said: the hour of the player's clock if that was today or last night, or else how many days ago */
const uint8_t *online_text_moment(int64_t server_time);

/** @return minutes to add to UTC to get the time of the player's clock */
int online_text_utc_offset(void);

/** These two are words of the original game, or our own ones if the player chose another language */
const uint8_t *online_text_resource(int resource);
const uint8_t *online_text_legion(int name_group, int name_id);

/** Why the server did not do what was asked */
const uint8_t *online_text_reply(int reply_code);

const uint8_t *online_text_error(int error_code);

/**
 * What the player typed as the name of a governor or of a city, without spaces around it
 * @param name CN_NAME_SIZE bytes, UTF-8
 * @return 1 if the server takes such a name: from 3 to 32 characters
 */
int online_text_name_to_utf8(const uint8_t *text, char *name);

#endif // ONLINE_CLIENT_TEXT_H
