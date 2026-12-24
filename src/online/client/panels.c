#include "panels.h"

#include "online/client/preferences.h"
#include "translation/translation.h"

#include <stdio.h>
#include <string.h>

/** 16 digits and a comma */
#define MARK_LENGTH 17

static struct {
    int64_t content;    /**< Of the panel whose numbers they are */
    int is_chosen[CN_MAX_PANEL_PARTS];
    int values[CN_MAX_PANEL_PARTS];
} numbers[CN_MAX_PANELS];

/** The server sends three, as our own texts have. Whoever plays in another language reads those in English too */
static int language(void)
{
    switch (translation_language()) {
        case LANGUAGE_SPANISH:
            return CN_LANGUAGE_SPANISH;
        case LANGUAGE_PORTUGUESE:
            return CN_LANGUAGE_PORTUGUESE;
        default:
            return CN_LANGUAGE_ENGLISH;
    }
}

int online_panels_count(void)
{
    return cn_panel_count();
}

int online_panels_get(int panel, cn_panel *out)
{
    return cn_panel_get(panel, language(), out);
}

int online_panels_get_part(int panel, int index, cn_panel_part *out)
{
    return cn_panel_part_get(panel, index, language(), out);
}

int online_panels_get_button(int panel, int index, cn_panel_button *out)
{
    return cn_panel_button_get(panel, index, language(), out);
}

/* ---- What was read ---- */

static void write_mark(int64_t content, char *mark)
{
    snprintf(mark, MARK_LENGTH + 1, "%016llx,", (unsigned long long) content);
}

static int is_read(int64_t content)
{
    char mark[MARK_LENGTH + 1];
    write_mark(content, mark);
    return strstr(online_preferences_get()->read_panels, mark) != 0;
}

int online_panels_unread(void)
{
    int unread = 0;
    for (int i = 0; i < cn_panel_count(); i++) {
        cn_panel panel;
        unread += online_panels_get(i, &panel) && !is_read(panel.content);
    }
    return unread;
}

int online_panels_first_unread(void)
{
    for (int i = 0; i < cn_panel_count(); i++) {
        cn_panel panel;
        if (online_panels_get(i, &panel) && !is_read(panel.content)) {
            return i;
        }
    }
    return cn_panel_count() > 0 ? 0 : -1;
}

void online_panels_mark_read(int index)
{
    cn_panel panel;
    if (!online_panels_get(index, &panel) || is_read(panel.content)) {
        return;
    }
    // the last ones, whatever the server: older ones are gone, or are seen once more
    online_preferences *preferences = online_preferences_get();
    char marks[ONLINE_READ_PANELS_SIZE];
    write_mark(panel.content, marks);
    snprintf(marks + MARK_LENGTH, sizeof(marks) - MARK_LENGTH, "%s", preferences->read_panels);
    marks[(sizeof(marks) - 1) / MARK_LENGTH * MARK_LENGTH] = 0;
    snprintf(preferences->read_panels, sizeof(preferences->read_panels), "%s", marks);
    online_preferences_save();
}

/* ---- What is chosen ---- */

static int is_number(int panel, int index, cn_panel_part *part)
{
    return panel >= 0 && panel < CN_MAX_PANELS && index >= 0 && index < CN_MAX_PANEL_PARTS &&
        online_panels_get_part(panel, index, part) && part->kind == CN_PART_NUMBER;
}

/** Another panel may have come to this place */
static void forget_others(int index)
{
    cn_panel panel;
    if (online_panels_get(index, &panel) && numbers[index].content != panel.content) {
        memset(&numbers[index], 0, sizeof(numbers[index]));
        numbers[index].content = panel.content;
    }
}

int online_panels_chosen(int panel, int index)
{
    cn_panel_part part;
    if (!is_number(panel, index, &part)) {
        return 0;
    }
    forget_others(panel);
    return numbers[panel].is_chosen[index] ? numbers[panel].values[index] : part.value;
}

void online_panels_choose(int panel, int index, int value)
{
    cn_panel_part part;
    if (is_number(panel, index, &part)) {
        forget_others(panel);
        numbers[panel].is_chosen[index] = 1;
        numbers[panel].values[index] = value;
    }
}

int online_panels_press(int index, const cn_panel_button *button)
{
    cn_panel panel;
    if (!online_panels_get(index, &panel)) {
        return 0;
    }
    cn_panel_number chosen[CN_MAX_PANEL_PARTS];
    int num_chosen = 0;
    for (int i = 0; i < panel.num_parts && i < CN_MAX_PANEL_PARTS; i++) {
        cn_panel_part part;
        if (is_number(index, i, &part)) {
            memcpy(chosen[num_chosen].name, part.name, sizeof(part.name));
            chosen[num_chosen].value = online_panels_chosen(index, i);
            num_chosen++;
        }
    }
    return cn_press_panel_button(panel.name, button->name, chosen, num_chosen);
}
