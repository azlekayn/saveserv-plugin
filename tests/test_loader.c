// A check of host/rp_loader.c with a real plugin, on Linux and Windows: loads a plugins folder, draws the tab, runs the
// save hooks with the device unpaired (so no server is needed), and checks what a port would rely on.
//
// Usage: test_loader <plugins dir> <data root> <save dir> <expected number of plugins>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

#include "rp_loader.h"

static int rows;

static void h_log(const char *m) { printf("log: %s\n", m); fflush(stdout); }
static void h_heading(const char *t) { (void)t; rows++; }
static void h_text(const char *t, int warn) { (void)t; (void)warn; rows++; }
static int h_button(const char *id, const char *label, const char *value, const char *desc) {
    (void)id; (void)label; (void)value; (void)desc;
    rows++;
    return 0;
}
static int h_toggle(const char *id, const char *label, int on, const char *desc) {
    (void)id; (void)label; (void)on; (void)desc;
    rows++;
    return 0;
}
static int h_text_input(const char *id, const char *label, char *buf, size_t cap, const char *desc) {
    (void)id; (void)label; (void)buf; (void)cap; (void)desc;
    rows++;
    return 0;
}

static int fails;
static void check(const char *what, int good) {
    printf("%s %s\n", good ? "ok  " : "FAIL", what);
    if (!good) fails++;
}

int main(int argc, char **argv) {
    if (argc != 5) { fprintf(stderr, "usage: test_loader <plugins dir> <data root> <save dir> <count>\n"); return 2; }
    rp_host t;
    memset(&t, 0, sizeof t);
    t.port = "loader test";
    t.game_id = "loader-test";
    t.game_title = "Loader Test";
    t.log = h_log;
    t.heading = h_heading;
    t.text = h_text;
    t.button = h_button;
    t.toggle = h_toggle;
    t.text_input = h_text_input;

    int expected = atoi(argv[4]);
    check("loads the plugins, skips what isn't one", rp_loader_load(argv[1], argv[2], &t) == expected);
    check("a tab each", rp_loader_tab_count() == expected);
    check("a tab that doesn't exist has an empty label", !strcmp(rp_loader_tab_label(99), ""));
    rp_loader_draw_tab(99); // does nothing
    check("nothing is asking for attention", rp_loader_attention_tab() == -1);
    if (expected) {
        check("the tab's name", !strcmp(rp_loader_tab_label(0), "SaveServ"));
        rp_loader_draw_tab(0);
        check("the tab draws rows", rows > 0);
        char path[1024];
        snprintf(path, sizeof path, "%s/plugin-data/saveserv", argv[2]);
        struct stat st;
        check("the plugin's data folder exists", stat(path, &st) == 0);
    }
    rp_loader_saves_released(argv[3]);
    rp_loader_saves_loading(NULL);
    rp_loader_saves_committed();
    rp_loader_shutdown(1000);
    rp_loader_shutdown(1000); // does nothing
    printf(fails ? "%d failed\n" : "all passed\n", fails);
    return fails != 0;
}
