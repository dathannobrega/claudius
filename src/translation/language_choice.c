#include "language_choice.h"

#include "core/config.h"
#include "core/encoding.h"
#include "translation/translation.h"

#include <string.h>

#define NAME_SIZE 24

static const struct {
    const char *code;
    const char *name;
    language_type language;
} choices[LANGUAGE_CHOICE_MAX] = {
    [LANGUAGE_CHOICE_AUTOMATIC] = { "", 0, LANGUAGE_UNKNOWN },
    [LANGUAGE_CHOICE_ENGLISH] = { "en", "English", LANGUAGE_ENGLISH },
    [LANGUAGE_CHOICE_SPANISH] = { "es", "Español", LANGUAGE_SPANISH },
    [LANGUAGE_CHOICE_PORTUGUESE] = { "pt", "Português", LANGUAGE_PORTUGUESE }
};

int language_choice_is_possible(void)
{
    return encoding_get() == ENCODING_WESTERN_EUROPE;
}

language_choice language_choice_from_code(const char *code)
{
    for (int i = 0; i < LANGUAGE_CHOICE_MAX; i++) {
        if (strcmp(choices[i].code, code) == 0) {
            return i;
        }
    }
    return LANGUAGE_CHOICE_AUTOMATIC;
}

language_choice language_choice_get(void)
{
    return language_choice_from_code(config_get_string(CONFIG_STRING_UI_TEXT_LANGUAGE));
}

const char *language_choice_code(language_choice choice)
{
    return choices[choice].code;
}

const uint8_t *language_choice_name(language_choice choice)
{
    static uint8_t names[LANGUAGE_CHOICE_MAX][NAME_SIZE];
    if (choice == LANGUAGE_CHOICE_AUTOMATIC) {
        return translation_for(TR_ONLINE_LANGUAGE_AUTOMATIC);
    }
    encoding_from_utf8(choices[choice].name, names[choice], NAME_SIZE);
    return names[choice];
}

language_type language_choice_apply(language_type original)
{
    language_choice choice = language_choice_get();
    return choice == LANGUAGE_CHOICE_AUTOMATIC || !language_choice_is_possible() ? original : choices[choice].language;
}
