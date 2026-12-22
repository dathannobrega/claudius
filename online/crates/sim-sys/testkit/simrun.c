/*
 * Runs a city from the command line, for comparing compilers, systems and CPUs. Built by online/scripts/build-simrun.sh.
 *
 * simrun <map or .clsn> [options]
 *   --seed N           of a city founded on a map
 *   --rules TEXT       "key=value key=value...", see online/sim_rules.h
 *   --build            builds a whole city on the map
 *   --grow N           simulates N months, helping the city to grow, before anything else
 *   --clear-rocks      then orders the clearing of as many rocks as possible
 *   --after-other N    first founds the same city, builds it and runs N months, to see that nothing of it is left
 *   --ticks N          then runs N ticks
 *   --events           with the script of events of testkit_before_tick()
 *   --wars             legions leave and come back, and other players attack, see testkit_wars_before_tick(). What happened is
 *                      printed with the hashes
 *   --every N          prints the hash every N ticks
 *   --reload-every N   saves and loads every N ticks. Must not change anything
 *   --check            after every tick, sees if a snapshot of the city would be accepted, see online/state_check.h
 *   --explain DIR      if a reload changes something, writes what in DIR/before.txt and DIR/after.txt, and stops
 *   --rotate-every N   turns the camera every N ticks. Must not change anything
 *   --draw-every N     draws the city every N ticks, only in the client build. Must not change anything
 *   --open-windows     when drawing, also opens the advisors, the panels of the buildings, etc.
 *   --fuzz N           loads N damaged copies of the snapshot, see testkit_fuzz(), and does nothing else
 *   --fuzz-first N     number of the first damaged copy, to repeat one
 *   --fuzz-ticks N     ticks to run with a damaged copy that was accepted
 *   --keep-checksum    damaged copies keep their checksum, so all must be refused
 *   --visit FILE       with --reload-every: before loading, runs that other city for a while in the same process, so that
 *                      whatever the snapshot forgets has another value
 *   --out FILE         saves the city at the end
 *   --stats            prints what there is in the city at the end
 *   --describe FILE    writes everything that goes into the hash at the end, one line per element
 *   --report           prints the hash of every section at the end
 *   --graphics DIR     data files of the original game, only in the client build
 *   --verbose          shows the log of the game
 */
#include "testkit.h"

#include "city/view.h"
#include "core/log.h"
#include "game/orientation.h"
#include "map/grid.h"
#include "online/rock_clearing.h"
#include "online/sim.h"
#include "online/sim_hash.h"
#include "online/state_check.h"
#include "platform/log.h"

#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define TICKS_OF_VISIT 60

static int argc;
static char **argv;

static const char *option(const char *name)
{
    for (int i = 2; i < argc - 1; i++) {
        if (strcmp(argv[i], name) == 0) {
            return argv[i + 1];
        }
    }
    return 0;
}

static unsigned int number(const char *name, unsigned int default_value)
{
    const char *value = option(name);
    return value ? (unsigned int) strtoul(value, 0, 10) : default_value;
}

static int has_flag(const char *name)
{
    for (int i = 2; i < argc; i++) {
        if (strcmp(argv[i], name) == 0) {
            return 1;
        }
    }
    return 0;
}

static void fail(const char *what, const char *detail, int code)
{
    fprintf(stderr, "simrun: %s %s (%d)\n", what, detail, code);
    exit(1);
}

static void log_nothing(const char *message, int is_error)
{
}

static uint8_t *read_file(const char *name, size_t *size)
{
    FILE *fp = fopen(name, "rb");
    if (!fp) {
        fail("cannot open", name, 0);
    }
    fseek(fp, 0, SEEK_END);
    *size = (size_t) ftell(fp);
    fseek(fp, 0, SEEK_SET);
    uint8_t *data = malloc(*size + 1);
    if (!data || fread(data, 1, *size, fp) != *size) {
        fail("cannot read", name, 0);
    }
    fclose(fp);
    return data;
}

static void load_file(const char *name)
{
    size_t size;
    uint8_t *data = read_file(name, &size);
    int result = sim_load(data, size);
    if (result != SIM_OK) {
        fail("cannot load", name, result);
    }
    free(data);
}

static void save_file(const char *name)
{
    uint8_t *data;
    size_t size;
    int result = sim_save(&data, &size);
    FILE *fp = result == SIM_OK ? fopen(name, "wb") : 0;
    if (!fp || fwrite(data, 1, size, fp) != size || fclose(fp)) {
        fail("cannot save", name, result);
    }
    sim_free(data);
}

static FILE *description;

static void write_description_line(const char *line)
{
    fprintf(description, "%s\n", line);
}

static void describe(const char *directory, const char *name)
{
    char path[1000];
    snprintf(path, sizeof(path), "%s%s%s", directory, *directory ? "/" : "", name);
    description = fopen(path, "w");
    if (!description) {
        fail("cannot write", path, 0);
    }
    sim_hash_describe(write_description_line);
    fclose(description);
}

static void ignore_events(void)
{
    sim_event event;
    while (sim_poll_event(&event)) {}
}

static void print_events_of_war(void)
{
    sim_event event;
    while (sim_poll_event(&event)) {
        if (event.type < SIM_EVT_LEGION_DEPARTED) {
            continue;
        }
        printf("%u event %x:", (unsigned int) event.tick, event.type);
        for (int i = 0; i < event.argc; i++) {
            printf(" %d", event.args[i]);
        }
        printf("\n");
    }
}

/** Runs another city, so that nothing of ours is left in memory */
static void visit(const char *file)
{
    static uint8_t *other_city;
    static size_t other_size;
    if (!other_city) {
        other_city = read_file(file, &other_size);
    }
    if (sim_load(other_city, other_size) != SIM_OK) {
        fail("cannot load", file, 0);
    }
    for (int i = 0; i < TICKS_OF_VISIT; i++) {
        sim_step();
        ignore_events();
    }
}

static void reload(const char *explain_directory, const char *other_city)
{
    uint8_t *data;
    size_t size;
    uint64_t hash = sim_hash();
    if (explain_directory) {
        describe(explain_directory, "before.txt");
    }
    int result = sim_save(&data, &size);
    if (result == SIM_OK) {
        if (other_city) {
            visit(other_city);
        }
        result = sim_load(data, size);
        sim_free(data);
    }
    if (result != SIM_OK) {
        fail("cannot reload", "", result);
    }
    if (sim_hash() != hash) {
        if (explain_directory) {
            describe(explain_directory, "after.txt");
        }
        fail("a reload changed the city at tick", "", (int) sim_tick());
    }
}

static void print_hash(void)
{
    printf("%u %016llx\n", (unsigned int) sim_tick(), (unsigned long long) sim_hash());
    fflush(stdout);
}

static int ends_with(const char *text, const char *end)
{
    size_t length = strlen(text);
    return length >= strlen(end) && strcmp(text + length - strlen(end), end) == 0;
}

static void grow(unsigned int months)
{
    for (unsigned int i = 0; i < months * TESTKIT_TICKS_PER_MONTH; i++) {
        testkit_before_tick(sim_tick(), 0);
        sim_step();
        ignore_events();
    }
}

int main(int count, char **values)
{
    argc = count;
    argv = values;
    if (argc < 2) {
        fail("usage: simrun <map or .clsn> [options], see simrun.c", "", 0);
    }
    if (!has_flag("--verbose")) {
        platform_log_set_output_function(log_nothing);
    }
#ifdef TESTKIT_CLIENT
    if (!option("--graphics") || !testkit_init_client(option("--graphics"))) {
        fail("cannot load the graphics", "", 0);
    }
#else
    if (!sim_init_headless(".")) {
        fail("cannot start the engine", "", 0);
    }
    remove("user_dir.txt"); // only of use to the game
#endif
    if (ends_with(argv[1], ".clsn")) {
        load_file(argv[1]);
    } else {
        static char rules[1000];
        snprintf(rules, sizeof(rules), "%s", option("--rules") ? option("--rules") : "");
        for (char *c = rules; *c; c++) {
            *c = *c == ' ' ? '\n' : *c;
        }
        if (option("--after-other")) {
            sim_new_city(argv[1], rules, number("--seed", 1) + 1);
            testkit_build_city(number("--seed", 1) + 1);
            grow(number("--after-other", 0));
        }
        int result = sim_new_city(argv[1], rules, number("--seed", 1));
        if (result != SIM_OK) {
            fail("cannot found a city on", argv[1], result);
        }
    }
#ifndef _WIN32
    if (option("--fuzz")) {
        size_t size;
        uint8_t *snapshot = read_file(argv[1], &size);
        return testkit_fuzz(snapshot, size, number("--fuzz-first", 0), number("--fuzz", 0), number("--fuzz-ticks", 0),
            has_flag("--keep-checksum")) != 0;
    }
#endif
    if (has_flag("--build")) {
        testkit_build_city(number("--seed", 1));
    }
    grow(number("--grow", 0));
    if (has_flag("--clear-rocks")) {
        printf("%d rocks ordered\n", rock_clearing_order(0, 0, map_grid_width() - 1, map_grid_height() - 1, 1));
    }
    unsigned int ticks = number("--ticks", 0);
    unsigned int every = number("--every", 0);
    unsigned int reload_every = number("--reload-every", 0);
    unsigned int rotate_every = number("--rotate-every", 0);
    unsigned int draw_every = number("--draw-every", 0);
    int events = has_flag("--events");
    int wars = has_flag("--wars");
    int check = has_flag("--check");
    for (unsigned int i = 0; i < ticks; i++) {
        if (every && i % every == 0) {
            print_hash();
        }
        if (reload_every && i % reload_every == reload_every - 1) {
            reload(option("--explain"), option("--visit"));
        }
        if (rotate_every && i % rotate_every == rotate_every - 1) {
            game_orientation_rotate_left();
        }
#ifdef TESTKIT_CLIENT
        if (draw_every && i % draw_every == draw_every - 1) {
            testkit_draw(i / draw_every, has_flag("--open-windows"));
        }
#endif
        testkit_before_tick(sim_tick(), events);
        if (wars) {
            testkit_wars_before_tick(sim_tick());
        }
        sim_step();
        print_events_of_war();
        if (check && !state_check_city()) {
            printf("the city after %u ticks could not be loaded\n", i + 1);
            return 1;
        }
    }
    print_hash();
    if (has_flag("--stats")) {
        testkit_print_stats();
    }
    if (has_flag("--report")) {
        static char text[65536];
        printf("%.*s", (int) sim_hash_report(text, sizeof(text)), text);
    }
    if (option("--describe")) {
        describe("", option("--describe"));
    }
    if (option("--out")) {
        save_file(option("--out"));
    }
    return 0;
}
