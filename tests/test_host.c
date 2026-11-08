// A stand-in port for testing a recomp plugin without a game: loads the plugin, gives it an rp_host whose rows print to
// stdout, and runs commands from the arguments, in order:
//
//   type <row id> <text>   the text_input row <id> is confirmed with <text> on the next draws
//   click <row id>         the button row <id> is activated on the next draws
//   draw                   one draw of the tab, its rows printed
//   until <text> [<s>]     draw every 100 ms until a row contains <text> (default 30 s; exit 1 on timeout)
//   pin <file>             until a "PIN" heading shows, then write its digits to <file>
//   released | loading | committed     the save hooks
//   attention <0|1>        attention must return nothing (0) or a line (1)
//   shutdown <ms>
//   sleep <ms>
//
// Usage: test_host <plugin.so> <data dir> <save dir> [--files a,b] <commands...>
#include <dlfcn.h>
#include <stddef.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#include "../include/recomp_plugin.h"

static char click_id[128], type_id[128], type_text[512];
static char seen[16384];   // the rows of the last draw

static void add(const char *kind, const char *a, const char *b) {
    char line[1024];
    snprintf(line, sizeof line, "  %-7s %s%s%s\n", kind, a ? a : "", b && *b ? "  [" : "", b && *b ? b : "");
    if (b && *b) strncat(line, "]", sizeof line - strlen(line) - 1);
    strncat(seen, line, sizeof seen - strlen(seen) - 1);
}

static void h_log(const char *m) { printf("log: %s\n", m); fflush(stdout); }
static void h_heading(const char *t) { add("##", t, NULL); }
static void h_text(const char *t, int warn) { add(warn ? "warn" : "text", t, NULL); }
static int h_button(const char *id, const char *label, const char *value, const char *desc) {
    (void)desc;
    char l[600];
    snprintf(l, sizeof l, "%s (%s)", label, id);
    add("button", l, value);
    if (!strcmp(id, click_id)) { click_id[0] = 0; return 1; }
    return 0;
}
static int h_toggle(const char *id, const char *label, int on, const char *desc) {
    (void)desc;
    add("toggle", label, on ? "on" : "off");
    if (!strcmp(id, click_id)) { click_id[0] = 0; return 1; }
    return 0;
}
static int h_text_input(const char *id, const char *label, char *buf, size_t cap, const char *desc) {
    (void)desc;
    add("input", label, buf);
    if (!strcmp(id, type_id)) {
        snprintf(buf, cap, "%s", type_text);
        type_id[0] = 0;
        return 1;
    }
    return 0;
}

static const rp_plugin *P;

static void draw(int print) {
    seen[0] = 0;
    P->draw_tab();
    if (print) { printf("tab:\n%s", seen); fflush(stdout); }
}

static void sleep_ms(int ms) { usleep((useconds_t)ms * 1000); }

int main(int argc, char **argv) {
    if (argc < 4) { fprintf(stderr, "usage: test_host <plugin> <data dir> <save dir> [--files a,b] cmds...\n"); return 2; }
    int a = 4;
    static const char *files[16];
    static char filebuf[512];
    if (argc > 5 && !strcmp(argv[4], "--files")) {
        snprintf(filebuf, sizeof filebuf, "%s", argv[5]);
        int n = 0;
        for (char *t = strtok(filebuf, ","); t && n < 15; t = strtok(NULL, ",")) files[n++] = t;
        a = 6;
    }
    void *lib = dlopen(argv[1], RTLD_NOW | RTLD_LOCAL);
    if (!lib) { fprintf(stderr, "dlopen: %s\n", dlerror()); return 2; }
    rp_init_fn init = (rp_init_fn)dlsym(lib, RP_INIT_SYMBOL);
    if (!init) { fprintf(stderr, "no %s\n", RP_INIT_SYMBOL); return 2; }
    static rp_host h;
    h.abi = RP_ABI;
    h.size = sizeof h;
    h.port = "test host";
    h.game_id = "test";
    h.game_title = "Test Game";
    h.data_dir = argv[2];
    h.save_dir = argv[3];
    h.save_files = files[0] ? files : NULL;
    h.lang = getenv("TEST_LANG");
    h.log = h_log;
    h.heading = h_heading;
    h.text = h_text;
    h.button = h_button;
    h.toggle = h_toggle;
    h.text_input = h_text_input;
    h.save_format = getenv("TEST_SAVE_FORMAT");
    // A port built with the first version of the header, which ended before save_format.
    if (getenv("TEST_OLD_HOST")) h.size = offsetof(rp_host, save_format);
    P = init(&h);
    if (!P) { fprintf(stderr, "plugin declined\n"); return 2; }
    printf("loaded %s, tab %s\n", P->name, P->tab_label ? P->tab_label : "-");
    for (; a < argc; a++) {
        const char *c = argv[a];
        printf("> %s%s%s\n", c, a + 1 < argc && strcmp(c, "draw") ? " " : "", a + 1 < argc && strcmp(c, "draw") ? argv[a + 1] : "");
        fflush(stdout);
        if (!strcmp(c, "type") && a + 2 < argc) {
            snprintf(type_id, sizeof type_id, "%s", argv[++a]);
            snprintf(type_text, sizeof type_text, "%s", argv[++a]);
            draw(0);
        } else if (!strcmp(c, "click") && a + 1 < argc) {
            snprintf(click_id, sizeof click_id, "%s", argv[++a]);
            draw(0);
            if (click_id[0]) { printf("FAIL: no row %s\n", click_id); draw(1); return 1; }
        } else if (!strcmp(c, "draw")) {
            draw(1);
        } else if (!strcmp(c, "until") && a + 1 < argc) {
            const char *want = argv[++a];
            int secs = a + 1 < argc && atoi(argv[a + 1]) > 0 ? atoi(argv[++a]) : 30;
            int ok = 0;
            for (int i = 0; i < secs * 10 && !ok; i++) {
                draw(0);
                ok = strstr(seen, want) != NULL;
                if (!ok) sleep_ms(100);
            }
            draw(1);
            if (!ok) { printf("FAIL: no \"%s\" after %d s\n", want, secs); return 1; }
        } else if (!strcmp(c, "pin") && a + 1 < argc) {
            const char *out = argv[++a];
            char *p = NULL;
            for (int i = 0; i < 300 && !(p = strstr(seen, "PIN  ")); i++) { draw(0); if (!(p = strstr(seen, "PIN  "))) sleep_ms(100); }
            if (!p) { draw(1); printf("FAIL: no PIN\n"); return 1; }
            char digits[16] = {0};
            int n = 0;
            for (p += 5; *p && *p != '\n' && n < 15; p++)
                if (*p >= '0' && *p <= '9') digits[n++] = *p;
            FILE *f = fopen(out, "w");
            fprintf(f, "%s\n", digits);
            fclose(f);
            printf("pin %s\n", digits);
        } else if (!strcmp(c, "attention") && a + 1 < argc) {
            int want = atoi(argv[++a]);
            const char *line = P->attention();
            printf("attention: %s\n", line ? line : "(none)");
            if ((line != NULL) != want) { printf("FAIL: attention, wanted %d\n", want); return 1; }
        } else if (!strcmp(c, "released")) {
            P->saves_released();
        } else if (!strcmp(c, "loading")) {
            P->saves_loading();
        } else if (!strcmp(c, "committed")) {
            P->saves_committed();
        } else if (!strcmp(c, "shutdown") && a + 1 < argc) {
            P->shutdown(atoi(argv[++a]));
        } else if (!strcmp(c, "sleep") && a + 1 < argc) {
            sleep_ms(atoi(argv[++a]));
        } else {
            printf("FAIL: bad command %s\n", c);
            return 2;
        }
        fflush(stdout);
    }
    return 0;
}
