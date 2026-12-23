/*
 * The texts of the game without the game: see check.sh.
 * What is wrong with the texts of the online game in English, Spanish and Portuguese, all at once, and whether every
 * language of the game still has room in the buffer of translation.c.
 */
#include "core/encoding.h"
#include "core/log.h"
#include "graphics/font.h"
#include "translation/translation.h"

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define ONLINE_PREFIX "TR_ONLINE_"
#define MAX_TEXT 2000
/* How much of the buffer may be used: whoever adds a text sees it before there is no room */
#define MAX_USED_PERCENT 95
/* A text that is shorter than this has room wherever it is */
#define MIN_LONG_TEXT 6

void translation_english(const translation_string **strings, int *num_strings);
void translation_spanish(const translation_string **strings, int *num_strings);
void translation_portuguese(const translation_string **strings, int *num_strings);

typedef struct {
    const char *name;
    language_type id;
    void (*get)(const translation_string **strings, int *num_strings);
    const char *texts[TRANSLATION_MAX_KEY];
} language;

enum { ENGLISH, SPANISH, PORTUGUESE, NUM_LANGUAGES };

static language languages[NUM_LANGUAGES] = {
    { .name = "english", .id = LANGUAGE_ENGLISH, .get = translation_english },
    { .name = "spanish", .id = LANGUAGE_SPANISH, .get = translation_spanish },
    { .name = "portuguese", .id = LANGUAGE_PORTUGUESE, .get = translation_portuguese }
};

/* The same in another language, and right. Texts with nothing but signs and units need no line here */
static const struct {
    int language;
    translation_key key;
} same_as_english[] = {
    { PORTUGUESE, TR_ONLINE_MENU },
    { PORTUGUESE, TR_ONLINE_UPKEEP_EQUIPMENT_IS },
};

static const char *const units[] = { "h", "min", "s", "d", "ms", "x", "Dn", "TCP", 0 };

static char names[TRANSLATION_MAX_KEY][80];
static int num_errors;

static void error(const char *format, ...)
{
    va_list arguments;
    va_start(arguments, format);
    fputs("ERROR ", stdout);
    vprintf(format, arguments);
    putchar('\n');
    va_end(arguments);
    num_errors++;
}

void log_error(const char *message, const char *param_str, int param_int)
{
    error("%s %s %d (%s)", message, param_str ? param_str : "", param_int,
        param_int > 0 && param_int < TRANSLATION_MAX_KEY ? names[param_int] : "");
}

/* Of each text that a language lacks */
void log_info(const char *message, const char *param_str, int param_int)
{
    (void) message;
    (void) param_str;
    (void) param_int;
}

/* The compiler knows the keys only as numbers */
static void read_names(const char *header)
{
    FILE *file = fopen(header, "r");
    if (!file) {
        perror(header);
        exit(2);
    }
    char line[400];
    int num_names = 0;
    while (fgets(line, sizeof(line), file)) {
        char name[80];
        if (sscanf(line, " %79[A-Z0-9_]", name) != 1) {
            continue;
        }
        if (strcmp(name, "TRANSLATION_MAX_KEY") == 0) {
            break;
        }
        if (strncmp(name, "TR_", 3) == 0 && num_names < TRANSLATION_MAX_KEY) {
            strcpy(names[num_names++], name);
        }
    }
    fclose(file);
    if (num_names != TRANSLATION_MAX_KEY || strcmp(names[TR_ONLINE_EMPIRE], "TR_ONLINE_EMPIRE") != 0) {
        printf("ERROR %d keys were found in %s, but there are %d\n", num_names, header, TRANSLATION_MAX_KEY);
        exit(2);
    }
}

static void read_texts(language *l)
{
    const translation_string *strings;
    int num_strings;
    l->get(&strings, &num_strings);
    for (int i = 0; i < num_strings; i++) {
        if (l->texts[strings[i].key]) {
            error("%s: %s is there twice", l->name, names[strings[i].key]);
        }
        l->texts[strings[i].key] = strings[i].string;
    }
}

static int is_online(int key)
{
    return strncmp(names[key], ONLINE_PREFIX, strlen(ONLINE_PREFIX)) == 0;
}

static int is_letter(char c)
{
    return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c & 0x80);
}

static int is_argument(char c)
{
    return c >= '1' && c <= '3';
}

/** @return one bit for each of %1, %2 and %3 */
static int arguments_of(const char *text)
{
    int found = 0;
    for (const char *c = text; *c; c++) {
        if (*c == '%' && is_argument(c[1])) {
            found |= 1 << (c[1] - '1');
        }
    }
    return found;
}

/** Something to translate: not only signs, numbers and units */
static int has_words(const char *text)
{
    while (*text) {
        if (!is_letter(*text)) {
            text++;
            continue;
        }
        size_t length = 0;
        while (is_letter(text[length])) {
            length++;
        }
        int is_unit = 0;
        for (int i = 0; units[i]; i++) {
            is_unit |= strlen(units[i]) == length && strncmp(units[i], text, length) == 0;
        }
        if (!is_unit) {
            return 1;
        }
        text += length;
    }
    return 0;
}

static int may_be_as_in_english(int l, int key)
{
    for (size_t i = 0; i < sizeof(same_as_english) / sizeof(same_as_english[0]); i++) {
        if (same_as_english[i].language == l && (int) same_as_english[i].key == key) {
            return 1;
        }
    }
    return 0;
}

/** {1:load|loads}, as online_text() in src/online/client/text.c reads it */
static void check_plurals(const language *l, int key, const char *text)
{
    int is_open = 0;
    int num_bars = 0;
    for (const char *c = text; *c; c++) {
        if (*c == '{') {
            if (is_open || !is_argument(c[1]) || c[2] != ':') {
                error("%s: %s: \"{\" has to begin {1:one|many}: %s", l->name, names[key], text);
                return;
            }
            if (!(arguments_of(text) & (1 << (c[1] - '1')))) {
                error("%s: %s: the number of a plural does not appear: %s", l->name, names[key], text);
            }
            is_open = 1;
            num_bars = 0;
        } else if (*c == '|') {
            num_bars++;
            if (!is_open || num_bars > 1) {
                error("%s: %s: \"|\" out of its place: %s", l->name, names[key], text);
                return;
            }
        } else if (*c == '}') {
            if (!is_open || num_bars != 1) {
                error("%s: %s: \"}\" out of its place: %s", l->name, names[key], text);
                return;
            }
            is_open = 0;
        }
    }
    if (is_open) {
        error("%s: %s: \"}\" is missing: %s", l->name, names[key], text);
    }
    if (strstr(text, "(s)") || strstr(text, "(es)")) {
        error("%s: %s: write {1:one|many} and not \"(s)\": %s", l->name, names[key], text);
    }
}

static void check_letters(const language *l, int key, const char *text)
{
    const font_definition *font = font_definition_for(FONT_NORMAL_BLACK);
    for (const char *c = text; *c; c += encoding_get_utf8_character_bytes(*c)) {
        int num_bytes = encoding_get_utf8_character_bytes(*c);
        char letter[8] = { 0 };
        uint8_t encoded[8] = { 0 };
        memcpy(letter, c, num_bytes);
        if (*c == '\n' || *c == '{' || *c == '|' || *c == '}') {
            continue; // a new line, and what online_text() takes away
        }
        if (!encoding_can_display(letter)) {
            error("%s: %s: the encoding has no \"%s\": %s", l->name, names[key], letter, text);
            continue;
        }
        encoding_from_utf8(letter, encoded, sizeof(encoded));
        if (*encoded > ' ' && font_letter_id(font, encoded, &num_bytes) < 0) {
            error("%s: %s: the font has no \"%s\": %s", l->name, names[key], letter, text);
        }
    }
}

static void check_online_texts(void)
{
    encoding_determine(LANGUAGE_ENGLISH);
    font_set_encoding(encoding_get());
    for (int key = 0; key < TRANSLATION_MAX_KEY; key++) {
        if (!is_online(key)) {
            continue;
        }
        const char *english = languages[ENGLISH].texts[key];
        for (int i = 0; i < NUM_LANGUAGES; i++) {
            const language *l = &languages[i];
            const char *text = l->texts[key];
            if (!text) {
                error("%s: %s is missing: %s", l->name, names[key], english ? english : "");
                continue;
            }
            if (!*text) {
                error("%s: %s is empty", l->name, names[key]);
                continue;
            }
            check_plurals(l, key, text);
            check_letters(l, key, text);
            if (i == ENGLISH || !english) {
                continue;
            }
            if (arguments_of(text) != arguments_of(english)) {
                error("%s: %s has not the same %%1, %%2 and %%3: %s / %s", l->name, names[key], english, text);
            }
            if (strcmp(text, english) == 0 && has_words(text) && !may_be_as_in_english(i, key)) {
                error("%s: %s is still in English: %s", l->name, names[key], text);
            }
        }
    }
}

static void check_room(void)
{
    int most = 0;
    for (language_type id = LANGUAGE_ENGLISH; id < LANGUAGE_MAX_ITEMS; id++) {
        encoding_determine(id);
        translation_load(id);
        if (translation_size() > most) {
            most = translation_size();
        }
    }
    int percent = (int) ((long long) most * 100 / TRANSLATION_BUFFER_SIZE);
    printf("The largest language takes %d of %d bytes (%d%%)\n", most, TRANSLATION_BUFFER_SIZE, percent);
    if (percent > MAX_USED_PERCENT) {
        error("there will soon be no room for the texts: enlarge TRANSLATION_BUFFER_SIZE");
    }
}

/** @return letters that are seen: the many of a plural, and nothing for a number that is put in */
static int length_of(const char *text)
{
    int length = 0;
    while (*text) {
        if (text[0] == '{') {
            text = strchr(text, '|') + 1;
        } else if (text[0] == '%' && is_argument(text[1])) {
            text += 2;
        } else {
            length += *text != '}';
            text += encoding_get_utf8_character_bytes(*text);
        }
    }
    return length;
}

typedef struct {
    int language;
    int key;
    int length;
    int percent;
} long_text;

static int compare_long_texts(const void *a, const void *b)
{
    const long_text *x = a;
    const long_text *y = b;
    return x->percent != y->percent ? y->percent - x->percent : x->key - y->key;
}

/** What may be cut on the screen, the worst first */
static void report_long_texts(int min_percent)
{
    static long_text found[TRANSLATION_MAX_KEY * NUM_LANGUAGES];
    int num_found = 0;
    for (int key = 0; key < TRANSLATION_MAX_KEY; key++) {
        const char *english = languages[ENGLISH].texts[key];
        if (!is_online(key) || !english) {
            continue;
        }
        for (int i = ENGLISH + 1; i < NUM_LANGUAGES; i++) {
            const char *text = languages[i].texts[key];
            int length = text ? length_of(text) : 0;
            int percent = length * 100 / (length_of(english) + 1);
            if (length >= MIN_LONG_TEXT && percent >= min_percent) {
                found[num_found++] = (long_text) { i, key, length, percent };
            }
        }
    }
    qsort(found, num_found, sizeof(long_text), compare_long_texts);
    for (int i = 0; i < num_found; i++) {
        const long_text *t = &found[i];
        printf("%4d%% %-10s %s: %s / %s\n", t->percent, languages[t->language].name, names[t->key],
            languages[ENGLISH].texts[t->key], languages[t->language].texts[t->key]);
    }
    printf("%d texts of the online game have at least %d%% of the length of the English one\n", num_found, min_percent);
}

static void count_texts(void)
{
    for (int i = 0; i < NUM_LANGUAGES; i++) {
        int num_online = 0;
        int num_others = 0;
        int num_missing = 0;
        for (int key = 0; key < TRANSLATION_MAX_KEY; key++) {
            if (!languages[i].texts[key]) {
                num_missing += languages[ENGLISH].texts[key] != 0;
            } else if (is_online(key)) {
                num_online++;
            } else {
                num_others++;
            }
        }
        printf("%-10s %d texts of the online game, %d others, %d only in English\n", languages[i].name, num_online,
            num_others, num_missing);
    }
}

int main(int argc, char **argv)
{
    if (argc < 2) {
        fprintf(stderr, "usage: %s <translation.h> [--report [percent]]\n", argv[0]);
        return 2;
    }
    read_names(argv[1]);
    for (int i = 0; i < NUM_LANGUAGES; i++) {
        read_texts(&languages[i]);
    }
    if (argc > 2 && strcmp(argv[2], "--report") == 0) {
        report_long_texts(argc > 3 ? atoi(argv[3]) : 130);
        return 0;
    }
    check_online_texts();
    check_room();
    count_texts();
    printf("%d errors\n", num_errors);
    return num_errors != 0;
}
