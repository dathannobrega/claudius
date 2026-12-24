#include "preferences.h"

#include "core/file.h"
#include "core/log.h"
#include "platform/file_manager.h"
#include "platform/platform.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define DIRECTORY_NAME "online"
#define FILE_NAME "online.ini"
#define LINE_SIZE 400

static struct {
    online_preferences values;
    int is_loaded;
    char directory[FILE_NAME_MAX];
} data;

const char *online_preferences_directory(void)
{
    if (!data.directory[0]) {
        const char *parent = platform_get_pref_path();
        if (!parent) {
            parent = "";
        }
        snprintf(data.directory, FILE_NAME_MAX, "%s%s", parent, DIRECTORY_NAME);
        platform_file_manager_create_directory(data.directory, 0, 0);
        snprintf(data.directory, FILE_NAME_MAX, "%s%s/", parent, DIRECTORY_NAME);
    }
    return data.directory;
}

static FILE *open_file(const char *mode)
{
    char path[FILE_NAME_MAX];
    if (snprintf(path, FILE_NAME_MAX, "%s%s", online_preferences_directory(), FILE_NAME) >= FILE_NAME_MAX) {
        return 0;
    }
    return fopen(path, mode);
}

static int read_text(const char *line, const char *key, char *value, size_t size)
{
    size_t key_length = strlen(key);
    if (strncmp(line, key, key_length) != 0 || line[key_length] != '=') {
        return 0;
    }
    snprintf(value, size, "%s", line + key_length + 1);
    return 1;
}

static void load(void)
{
    snprintf(data.values.address, sizeof(data.values.address), "%s", ONLINE_DEFAULT_ADDRESS);
    data.values.name[0] = 0;
    data.values.show_status = 1;
    data.values.show_goals = 1;
    data.values.look_for_updates = 1;
    data.values.read_panels[0] = 0;
    FILE *file = open_file("r");
    if (!file) {
        return;
    }
    char line[LINE_SIZE];
    char value[16];
    while (fgets(line, LINE_SIZE, file)) {
        line[strcspn(line, "\r\n")] = 0;
        if (read_text(line, "show_status", value, sizeof(value))) {
            data.values.show_status = atoi(value) != 0;
        } else if (read_text(line, "show_goals", value, sizeof(value))) {
            data.values.show_goals = atoi(value) != 0;
        } else if (read_text(line, "look_for_updates", value, sizeof(value))) {
            data.values.look_for_updates = atoi(value) != 0;
        } else if (!read_text(line, "address", data.values.address, sizeof(data.values.address)) &&
            !read_text(line, "read_panels", data.values.read_panels, sizeof(data.values.read_panels))) {
            read_text(line, "name", data.values.name, sizeof(data.values.name));
        }
    }
    fclose(file);
}

online_preferences *online_preferences_get(void)
{
    if (!data.is_loaded) {
        data.is_loaded = 1;
        load();
    }
    return &data.values;
}

void online_preferences_save(void)
{
    const online_preferences *values = online_preferences_get();
    FILE *file = open_file("w");
    if (!file) {
        log_error("Unable to write the preferences of the online game in", online_preferences_directory(), 0);
        return;
    }
    fprintf(file, "address=%s\nname=%s\nshow_status=%d\nshow_goals=%d\nlook_for_updates=%d\nread_panels=%s\n",
        values->address, values->name, values->show_status, values->show_goals, values->look_for_updates,
        values->read_panels);
    fclose(file);
}
