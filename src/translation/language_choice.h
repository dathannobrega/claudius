#ifndef TRANSLATION_LANGUAGE_CHOICE_H
#define TRANSLATION_LANGUAGE_CHOICE_H

#include "core/locale.h"

#include <stdint.h>

/**
 * @file
 * The language of our own texts, which the player can choose. The texts of the original game come from the player's
 * copy of it, and stay in its language.
 */

typedef enum {
    LANGUAGE_CHOICE_AUTOMATIC, /**< The one of the original game */
    LANGUAGE_CHOICE_ENGLISH,
    LANGUAGE_CHOICE_SPANISH,
    LANGUAGE_CHOICE_PORTUGUESE,
    LANGUAGE_CHOICE_MAX
} language_choice;

/** The fonts have the letters of all these languages only if the original game uses the Western encoding */
int language_choice_is_possible(void);

/** The one that is in the configuration */
language_choice language_choice_get(void);
language_choice language_choice_from_code(const char *code);
/** What the configuration remembers: es, or nothing for the automatic one */
const char *language_choice_code(language_choice choice);

/** Each language is written in itself: who does not understand the current one has to find their own */
const uint8_t *language_choice_name(language_choice choice);

/** @return the language for our texts when the original game is in this one */
language_type language_choice_apply(language_type original);

#endif // TRANSLATION_LANGUAGE_CHOICE_H
