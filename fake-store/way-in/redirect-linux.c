// The way in on Linux, loaded into a test copy with LD_PRELOAD: its webviews reach the fake store on this computer instead
// of the internet and trust its certificate. The pages keep the stores' real addresses.

#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <webkit2/webkit2.h>

#define REAL(name) ((__typeof__(&name))dlsym(RTLD_NEXT, #name))

static void send_to_fake_store(WebKitWebContext *context) {
    WebKitWebsiteDataManager *manager = webkit_web_context_get_website_data_manager(context);
    if (g_object_get_data(G_OBJECT(manager), "fake-store")) return;
    g_object_set_data(G_OBJECT(manager), "fake-store", manager);
    char *address = g_strdup_printf("http://127.0.0.1:%s", getenv("FAKE_STORE_PORT"));
    // The window of a computer that is connected to a server has its page from there (src/server/tunnel.rs).
    const char *own[] = {"127.0.0.1", NULL};
    WebKitNetworkProxySettings *proxy = webkit_network_proxy_settings_new(address, own);
    webkit_website_data_manager_set_network_proxy_settings(manager, WEBKIT_NETWORK_PROXY_MODE_CUSTOM, proxy);
    webkit_website_data_manager_set_tls_errors_policy(manager, WEBKIT_TLS_ERRORS_POLICY_IGNORE);
    webkit_network_proxy_settings_free(proxy);
    g_free(address);
}

/// In user-linux.c.
void listen_to_user(void);

/// For the test user, who runs no script in a window before that. Hears of every webview: a popup gets its page from WebKit,
/// without one of the calls below.
static gboolean on_load(GSignalInvocationHint *hint, guint count, const GValue *values, gpointer data) {
    if (g_value_get_enum(&values[1]) >= WEBKIT_LOAD_COMMITTED) {
        GObject *view = g_value_get_object(&values[0]);
        g_object_set_data(view, "has-page", view);
        listen_to_user();
    }
    return TRUE;
}

static void before_load(WebKitWebView *view) {
    static gboolean is_following;
    send_to_fake_store(webkit_web_view_get_context(view));
    if (is_following) return;
    is_following = TRUE;
    g_signal_add_emission_hook(g_signal_lookup("load-changed", WEBKIT_TYPE_WEB_VIEW), 0, on_load, NULL, NULL);
}

// Each webview's context passes one of these before its first page.

void webkit_web_context_register_uri_scheme(WebKitWebContext *context, const char *scheme, WebKitURISchemeRequestCallback callback,
                                            gpointer data, GDestroyNotify destroy) {
    send_to_fake_store(context);
    REAL(webkit_web_context_register_uri_scheme)(context, scheme, callback, data, destroy);
}

void webkit_web_view_load_uri(WebKitWebView *view, const char *address) {
    before_load(view);
    REAL(webkit_web_view_load_uri)(view, address);
}

void webkit_web_view_load_request(WebKitWebView *view, WebKitURIRequest *request) {
    before_load(view);
    REAL(webkit_web_view_load_request)(view, request);
}

__attribute__((constructor(101))) static void check(void) {
    // WebKit's helper processes and programs the app starts get the library too.
    if (!strstr(program_invocation_short_name, "lootnap")) return;
    // The owner's sessions belong to the program named lootnap.
    if (getenv("FAKE_STORE_PORT") && getenv("LOOTNAP_DATA_DIR") && strcmp(program_invocation_short_name, "lootnap")) {
        fputs("redirect: loaded\n", stderr);
        return;
    }
    fputs("redirect: needs FAKE_STORE_PORT, LOOTNAP_DATA_DIR and a program not named lootnap\n", stderr);
    _exit(1);
}
