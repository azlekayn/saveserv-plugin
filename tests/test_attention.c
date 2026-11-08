// rp_loader_attention_tab with tests/fake_plugin.c. Usage: test_attention <plugins dir> <data root>
// With FAKE_OLD set, the plugin is one from the first header: it must still load, and must never be asked.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "rp_loader.h"

static void h_log(const char *m) { puts(m); }

static int fails;
static void check(const char *what, int got, int want) {
    printf("%s %s (%d)\n", got == want ? "ok  " : "FAIL", what, got);
    if (got != want) fails++;
}

int main(int argc, char **argv) {
    if (argc != 3) return 2;
    int old = getenv("FAKE_OLD") != NULL;
    rp_host t;
    memset(&t, 0, sizeof t);
    t.game_id = "fake";
    t.log = h_log;
    check("loads", rp_loader_load(argv[1], argv[2], &t), 1);
    setenv("FAKE_ATTENTION", "0", 1);
    check("not asking", rp_loader_attention_tab(), -1);
    setenv("FAKE_ATTENTION", "1", 1);
    check("asks: its tab", rp_loader_attention_tab(), old ? -1 : 0);
    check("once, so the player can leave", rp_loader_attention_tab(), -1);
    check("the line stays while it asks", rp_loader_attention_text() != NULL, !old);
    setenv("FAKE_ATTENTION", "0", 1);
    check("settled", rp_loader_attention_tab(), -1);
    check("and the line is gone", rp_loader_attention_text() != NULL, 0);
    setenv("FAKE_ATTENTION", "1", 1);
    check("a new question: its tab again", rp_loader_attention_tab(), old ? -1 : 0);
    return fails != 0;
}
