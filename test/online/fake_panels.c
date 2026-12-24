#include "fake_net.h"

#include "game/resource.h"

#include <stdio.h>
#include <string.h>

/* The part of net.h about the windows that the server describes, in the invented empire */

#define NUM_LANGUAGES 3
/** The most that the server accepts, see online/crates/protocol/src/panels.rs */
#define MAX_PARAGRAPH 400
#define MAX_TITLE 40
#define MAX_LINE 44
#define MAX_VALUE 20
#define MAX_LABEL 32
#define MAX_REASON 120
#define MAX_NUMBERS 4

typedef struct {
    int kind;
    int resource, value, min, max, step;
    const char *name;
    const char *text[NUM_LANGUAGES];
    const char *right[NUM_LANGUAGES];
} fake_part;

typedef struct {
    int act;
    int screen;
    const char *name;
    const char *text[NUM_LANGUAGES];
    const char *why_not[NUM_LANGUAGES];
} fake_button;

typedef struct {
    int64_t content;
    const char *name;
    const char *title[NUM_LANGUAGES];
    int num_parts;
    fake_part parts[CN_MAX_PANEL_PARTS];
    int num_buttons;
    fake_button buttons[CN_MAX_PANEL_BUTTONS];
} fake_panel;

#define NOTICE_BUTTON { CN_ACT_CLOSE, 0, "understood", { "Understood", "Entendido", "Entendi" } }

static const fake_panel notice = {
    1, "notice", { "A notice of the empire", "Un aviso del imperio", "Um aviso do império" }, 1, {
        { CN_PART_PARAGRAPH, .text = {
            "The empire closes for some minutes tonight, to be updated. Nothing is lost: each city goes on from where it was, and "
            "your game comes back by itself.",
            "El imperio cierra unos minutos esta noche para actualizarse. No se pierde nada: cada ciudad sigue desde donde estaba, y "
            "tu juego vuelve solo.",
            "O império fecha por alguns minutos hoje à noite para ser atualizado. Nada se perde: cada cidade continua de onde estava, "
            "e o seu jogo volta sozinho." } }
    }, 1, { NOTICE_BUTTON }
};

static const fake_panel changed_notice = {
    2, "notice", { "The empire is back", "El imperio ha vuelto", "O império voltou" }, 1, {
        { CN_PART_PARAGRAPH, .text = {
            "Thank you for your patience.", "Gracias por tu paciencia.", "Obrigado pela paciência." } }
    }, 1, { NOTICE_BUTTON }
};

/** Without a button that closes it: the game adds one */
static const fake_panel everything = {
    3, "everything", { "The fair of Ostia", "La feria de Ostia", "A feira de Óstia" }, 6, {
        { CN_PART_PARAGRAPH, .text = {
            "The merchants of Ostia look for timber. Until the fair ends they buy at the price of Rome.",
            "Los mercaderes de Ostia buscan madera. Hasta que la feria termine compran al precio de Roma.",
            "Os mercadores de Óstia procuram madeira. Até a feira acabar eles compram pelo preço de Roma." } },
        { CN_PART_PRODUCT, RESOURCE_TIMBER, .text = {
            "Timber", "Madera", "Madeira" } },
        { CN_PART_PRODUCT, RESOURCE_NONE, .text = {
            "They pay in denarii, at once", "Pagan en denarios, al momento", "Eles pagam em denários, na hora" } },
        { CN_PART_BAR, .value = 62, .text = {
            "Bought until now", "Comprado hasta ahora", "Comprado até agora" } },
        { CN_PART_ROW, .text = {
            "The governor who sold most", "El gobernador que más vendió", "O governador que mais vendeu" },
            .right = { "Livia, 120 loads", "Livia, 120 cargas", "Livia, 120 cargas" } },
        { CN_PART_NUMBER, .value = 10, .min = 5, .max = 50, .step = 5, .name = "loads", .text = {
            "Loads that you sell", "Cargas que vendes", "Cargas que você vende" } }
    }, 3, {
        { CN_ACT_ASK, 0, "sell", { "Sell", "Vender", "Vender" } },
        { CN_ACT_OPEN, CN_SCREEN_MARKET, "market", { "Market", "Mercado", "Mercado" } },
        { CN_ACT_ASK, 0, "prize", { "Prize", "Premio", "Prêmio" }, {
            "The prize comes when the fair ends.", "El premio llega cuando termine la feria.",
            "O prêmio vem quando a feira acabar." } }
    }
};

static const char *const screens[] = { "map", "market", "requests", "work", "diplomacy", "defence" };

static struct {
    const fake_panel *shown[CN_MAX_PANELS];
    int count;
    int screen;     /**< cn_panel_screen + 1, 0: that of the button */
    /** The longest texts and the most of everything */
    int is_long;
} data;

/** The game remembers what was read, and each time that a script is played there is something new */
static int64_t first_content;

static void show(const fake_panel *panel)
{
    data.shown[data.count++] = panel;
}

void fake_panels_command(const char *command)
{
    if (strcmp(command, "malformed") == 0) {
        // the library left it out already
        cn_event *event = fake_net_event(CN_EVENT_PANEL_IGNORED);
        snprintf(event->text, CN_TEXT_SIZE, "part 3: a bar goes from 0 to 100");
        return;
    }
    if (!first_content) {
        first_content = cn_server_time();
    }
    memset(&data, 0, sizeof(data));
    if (strcmp(command, "usual") == 0) {
        show(&notice);
    } else if (strcmp(command, "changed") == 0) {
        show(&changed_notice);
    } else if (strcmp(command, "all") == 0) {
        show(&everything);
    } else if (strcmp(command, "several") == 0) {
        show(&notice);
        show(&everything);
    } else if (strcmp(command, "long") == 0) {
        data.count = CN_MAX_PANELS;
        data.is_long = 1;
    } else if (strncmp(command, "opens ", 6) == 0) {
        show(&everything);
        for (int i = 0; i < (int) (sizeof(screens) / sizeof(screens[0])); i++) {
            if (strcmp(command + 6, screens[i]) == 0) {
                data.screen = i + 1;
            }
        }
    }
}

/* ---- The largest panels that there can be ---- */

/** Words, as a text has them, with wide letters */
static void fill(char *text, int letters)
{
    static const char words[] = "Mercadores Governam Impérios ";
    int length = 0;
    int taken = 0;
    for (int i = 0; taken < letters; i++) {
        char c = words[i % (sizeof(words) - 1)];
        if ((c & 0xc0) != 0x80) {
            taken++;
        }
        text[length++] = c;
        if ((unsigned char) c >= 0xc0) {
            text[length++] = words[++i % (sizeof(words) - 1)];
        }
    }
    if (text[length - 1] == ' ') {
        text[length - 1] = 'm';
    }
    text[length] = 0;
}

static void long_part(int panel, int index, cn_panel_part *out)
{
    static const int kinds[] = { CN_PART_PARAGRAPH, CN_PART_NUMBER, CN_PART_ROW, CN_PART_PRODUCT, CN_PART_BAR };
    out->kind = kinds[index % 5];
    if (out->kind == CN_PART_NUMBER && index / 5 >= MAX_NUMBERS) {
        out->kind = CN_PART_ROW;
    }
    fill(out->text, out->kind == CN_PART_PARAGRAPH ? MAX_PARAGRAPH : MAX_LINE);
    if (out->kind == CN_PART_ROW) {
        fill(out->right, MAX_VALUE);
    }
    out->resource = RESOURCE_MARBLE;
    out->value = out->kind == CN_PART_BAR ? 100 : 1000000;
    out->min = 0;
    out->max = 1000000;
    out->step = 1;
    snprintf(out->name, CN_PANEL_NAME_SIZE, "number-%d-%d", panel, index);
}

/* ---- What the game sees ---- */

static const char *in_language(const char *const *texts, int language)
{
    const char *text = texts[language >= 0 && language < NUM_LANGUAGES ? language : 0];
    return text ? text : "";
}

int cn_panel_count(void)
{
    return data.count;
}

int cn_panel_get(int index, int language, cn_panel *out)
{
    if (index < 0 || index >= data.count) {
        return 0;
    }
    memset(out, 0, sizeof(cn_panel));
    if (data.is_long) {
        out->content = first_content + 100 + index;
        out->num_parts = CN_MAX_PANEL_PARTS;
        out->num_buttons = CN_MAX_PANEL_BUTTONS;
        snprintf(out->name, CN_PANEL_NAME_SIZE, "long-%d", index);
        fill(out->title, MAX_TITLE);
        return 1;
    }
    const fake_panel *panel = data.shown[index];
    out->content = first_content + panel->content + 10 * data.screen;
    out->num_parts = panel->num_parts;
    out->num_buttons = panel->num_buttons;
    snprintf(out->name, CN_PANEL_NAME_SIZE, "%s", panel->name);
    snprintf(out->title, CN_PANEL_TEXT_SIZE, "%s", in_language(panel->title, language));
    return 1;
}

int cn_panel_part_get(int panel, int index, int language, cn_panel_part *out)
{
    cn_panel shown;
    if (!cn_panel_get(panel, language, &shown) || index < 0 || index >= shown.num_parts) {
        return 0;
    }
    memset(out, 0, sizeof(cn_panel_part));
    if (data.is_long) {
        long_part(panel, index, out);
        return 1;
    }
    const fake_part *part = &data.shown[panel]->parts[index];
    out->kind = part->kind;
    out->resource = part->resource;
    out->value = part->value;
    out->min = part->min;
    out->max = part->max;
    out->step = part->step;
    snprintf(out->name, CN_PANEL_NAME_SIZE, "%s", part->name ? part->name : "");
    snprintf(out->text, CN_PANEL_TEXT_SIZE, "%s", in_language(part->text, language));
    snprintf(out->right, CN_PANEL_TEXT_SIZE, "%s", in_language(part->right, language));
    return 1;
}

int cn_panel_button_get(int panel, int index, int language, cn_panel_button *out)
{
    cn_panel shown;
    if (!cn_panel_get(panel, language, &shown) || index < 0 || index >= shown.num_buttons) {
        return 0;
    }
    memset(out, 0, sizeof(cn_panel_button));
    if (data.is_long) {
        out->act = CN_ACT_ASK;
        snprintf(out->name, CN_PANEL_NAME_SIZE, "button-%d", index);
        fill(out->text, MAX_LABEL);
        if (index) {
            fill(out->why_not, MAX_REASON);
        }
        return 1;
    }
    const fake_button *button = &data.shown[panel]->buttons[index];
    out->act = button->act;
    out->screen = data.screen ? data.screen - 1 : button->screen;
    snprintf(out->name, CN_PANEL_NAME_SIZE, "%s", button->name);
    snprintf(out->text, CN_PANEL_TEXT_SIZE, "%s", in_language(button->text, language));
    snprintf(out->why_not, CN_PANEL_TEXT_SIZE, "%s", in_language(button->why_not, language));
    return 1;
}

int cn_press_panel_button(const char *panel, const char *button, const cn_panel_number *numbers, int count)
{
    printf("The button %s of the panel %s was pressed", button, panel);
    for (int i = 0; i < count; i++) {
        printf(", %s = %d", numbers[i].name, (int) numbers[i].value);
    }
    printf("\n");
    return fake_net_reply(fake_net_refuses() ? CN_REPLY_NO_GOODS : CN_REPLY_OK);
}
