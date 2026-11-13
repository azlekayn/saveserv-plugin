// A plugin for tests/test_attention.c: FAKE_ATTENTION=1 in the environment makes it ask for the player, and with FAKE_OLD set it
// looks like a plugin built with the first version of the header, which ended before attention.
#include <stdlib.h>

#include "recomp_plugin.h"

static void draw(void) {}
static const char *attention(void) {
    const char *v = getenv("FAKE_ATTENTION");
    return v && *v == '1' ? "A question" : NULL;
}

RP_EXPORT const rp_plugin *recomp_plugin_init(const rp_host *host) {
    (void)host;
    static rp_plugin p;
    p.abi = RP_ABI;
    p.size = getenv("FAKE_OLD") ? (uint32_t)RP_PLUGIN_MIN_SIZE : (uint32_t)sizeof p;
    p.name = "Fake";
    p.tab_label = "Fake";
    p.draw_tab = draw;
    p.attention = attention; // (behind size when FAKE_OLD: the host must not call it)
    return &p;
}
