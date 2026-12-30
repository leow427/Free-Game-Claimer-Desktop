// The test user's part in the app on Linux, loaded with redirect-linux.c. ../user.mjs has what is said both ways. It looks at
// and uses the app's own windows, pages and menu, as a person would, and no other program's.

#define _GNU_SOURCE
#include <arpa/inet.h>
#include <dlfcn.h>
#include <errno.h>
#include <gdk/gdkx.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>
#include <webkit2/webkit2.h>

static GIOChannel *channel;
static GMutex mutex;
static GList *menus;
/// Only for reading and writing JSON.
static JSCContext *json;

static void say(const char *line) {
    g_mutex_lock(&mutex);
    g_io_channel_write_chars(channel, line, -1, NULL, NULL);
    g_io_channel_write_chars(channel, "\n", 1, NULL, NULL);
    g_io_channel_flush(channel, NULL);
    g_mutex_unlock(&mutex);
}

static void set(JSCValue *object, const char *name, JSCValue *value) {
    jsc_value_object_set_property(object, name, value);
    g_object_unref(value);
}

static void set_text(JSCValue *object, const char *name, const char *text) {
    set(object, name, jsc_value_new_string(json, text ? text : ""));
}

static void set_flag(JSCValue *object, const char *name, gboolean flag) {
    set(object, name, jsc_value_new_boolean(json, flag));
}

static JSCValue *new_object(void) {
    return jsc_value_new_object(json, NULL, NULL);
}

static JSCValue *new_list(GPtrArray *values) {
    return jsc_value_new_array_from_garray(json, values);
}

static char *text_of(JSCValue *object, const char *name) {
    JSCValue *value = jsc_value_object_get_property(object, name);
    char *text = jsc_value_to_string(value);
    g_object_unref(value);
    return text;
}

static void answer(JSCValue *question, JSCValue *value, const char *error) {
    JSCValue *said = new_object();
    set(said, "id", jsc_value_object_get_property(question, "id"));
    if (error) set_text(said, "error", error);
    else set(said, "value", value ? value : jsc_value_new_null(json));
    char *line = jsc_value_to_json(said, 0);
    say(line);
    g_free(line);
    g_object_unref(said);
}

typedef struct {
    GType type;
    GtkWidget *found;
} Search;

static void find(GtkWidget *widget, gpointer data) {
    Search *search = data;
    if (search->found) return;
    if (g_type_is_a(G_OBJECT_TYPE(widget), search->type)) search->found = widget;
    else if (GTK_IS_CONTAINER(widget)) gtk_container_forall(GTK_CONTAINER(widget), find, search);
}

static GtkWidget *find_in(GtkWidget *widget, GType type) {
    Search search = {type, NULL};
    find(widget, &search);
    return search.found;
}

/// From the window manager: GDK keeps no record of it for a window that is on the screen.
static gboolean is_on_top(GdkWindow *window) {
    GdkAtom *states = NULL;
    int size = 0;
    gboolean is_it = FALSE;
    gdk_property_get(window, gdk_atom_intern("_NET_WM_STATE", FALSE), gdk_atom_intern("ATOM", FALSE), 0, 4096, FALSE, NULL, NULL,
                     &size, (guchar **)&states);
    for (int at = 0; states && at < size / (int)sizeof *states; at++) {
        if (states[at] == gdk_atom_intern("_NET_WM_STATE_ABOVE", FALSE)) is_it = TRUE;
    }
    g_free(states);
    return is_it;
}

/// From the display itself: GTK takes a window for shown that never came onto the screen.
static gboolean is_on_screen(GdkWindow *window) {
    XWindowAttributes found;
    return XGetWindowAttributes(GDK_WINDOW_XDISPLAY(window), GDK_WINDOW_XID(window), &found) && found.map_state == IsViewable;
}

static JSCValue *windows(void) {
    GPtrArray *all = g_ptr_array_new_with_free_func(g_object_unref);
    GList *open = gtk_window_list_toplevels();
    GList *stack = gdk_screen_get_window_stack(gdk_screen_get_default());
    GList *front = g_list_last(stack);
    for (GList *next = open; next; next = next->next) {
        GtkWidget *window = next->data;
        if (!find_in(window, WEBKIT_TYPE_WEB_VIEW)) continue;
        GdkWindow *shown = gtk_widget_get_window(window);
        JSCValue *one = new_object();
        set(one, "id", jsc_value_new_number(json, GPOINTER_TO_UINT(window)));
        set_text(one, "title", gtk_window_get_title(GTK_WINDOW(window)));
        set_flag(one, "isVisible", shown && is_on_screen(shown));
        set_flag(one, "isFocused", gtk_window_is_active(GTK_WINDOW(window)));
        set_flag(one, "isOnTop", shown && is_on_top(shown));
        set_flag(one, "isInFront", shown && front && front->data == shown);
        g_ptr_array_add(all, one);
    }
    g_list_free_full(stack, g_object_unref);
    g_list_free(open);
    JSCValue *list = new_list(all);
    g_ptr_array_unref(all);
    return list;
}

static GtkWidget *window_of(JSCValue *question) {
    JSCValue *wanted = jsc_value_object_get_property(question, "window");
    guint id = (guint)jsc_value_to_double(wanted);
    g_object_unref(wanted);
    GtkWidget *found = NULL;
    GList *open = gtk_window_list_toplevels();
    for (GList *next = open; next; next = next->next) {
        if (GPOINTER_TO_UINT(next->data) == id) found = next->data;
    }
    g_list_free(open);
    return found;
}

GtkWidget *gtk_menu_new(void) {
    GtkWidget *menu = ((GtkWidget * (*)(void)) dlsym(RTLD_NEXT, "gtk_menu_new"))();
    menus = g_list_prepend(menus, menu);
    g_object_add_weak_pointer(G_OBJECT(menu), (gpointer *)&menus->data);
    return menu;
}

static const char *label_of(GtkWidget *item) {
    GtkWidget *label = find_in(item, GTK_TYPE_LABEL);
    return label ? gtk_label_get_text(GTK_LABEL(label)) : "";
}

/// The icon's: the newest one that ends with Quit.
static GtkWidget *tray_menu(void) {
    for (GList *next = menus; next; next = next->next) {
        if (!next->data) continue;
        GList *items = gtk_container_get_children(GTK_CONTAINER(next->data));
        GList *last = g_list_last(items);
        gboolean is_it = last && g_str_has_prefix(label_of(last->data), "Quit");
        g_list_free(items);
        if (is_it) return next->data;
    }
    return NULL;
}

static JSCValue *items_of(GtkWidget *menu) {
    GPtrArray *all = g_ptr_array_new_with_free_func(g_object_unref);
    GList *items = menu ? gtk_container_get_children(GTK_CONTAINER(menu)) : NULL;
    for (GList *next = items; next; next = next->next) {
        GtkWidget *item = next->data;
        if (GTK_IS_SEPARATOR_MENU_ITEM(item)) continue;
        JSCValue *one = new_object();
        set_text(one, "label", label_of(item));
        set_flag(one, "isEnabled", gtk_widget_get_sensitive(item));
        set_flag(one, "isChecked", GTK_IS_CHECK_MENU_ITEM(item) && gtk_check_menu_item_get_active(GTK_CHECK_MENU_ITEM(item)));
        set(one, "items", items_of(gtk_menu_item_get_submenu(GTK_MENU_ITEM(item))));
        g_ptr_array_add(all, one);
    }
    g_list_free(items);
    JSCValue *list = new_list(all);
    g_ptr_array_unref(all);
    return list;
}

static void choose(JSCValue *question) {
    JSCValue *path = jsc_value_object_get_property(question, "path");
    JSCValue *length = jsc_value_object_get_property(path, "length");
    int steps = jsc_value_to_int32(length);
    GtkWidget *menu = tray_menu(), *chosen = NULL;
    for (int step = 0; step < steps; step++) {
        JSCValue *wanted = jsc_value_object_get_property_at_index(path, step);
        char *label = jsc_value_to_string(wanted);
        GList *items = menu ? gtk_container_get_children(GTK_CONTAINER(menu)) : NULL;
        chosen = NULL;
        for (GList *next = items; next && !chosen; next = next->next) {
            if (!strcmp(label_of(next->data), label)) chosen = next->data;
        }
        g_list_free(items);
        g_object_unref(wanted);
        if (!chosen || !gtk_widget_get_sensitive(chosen)) {
            char *error = g_strdup_printf("%s: %s", chosen ? "greyed out" : "not in the menu", label);
            answer(question, NULL, error);
            g_free(error);
            g_free(label);
            return;
        }
        g_free(label);
        menu = gtk_menu_item_get_submenu(GTK_MENU_ITEM(chosen));
    }
    if (chosen) gtk_menu_item_activate(GTK_MENU_ITEM(chosen));
    answer(question, jsc_value_new_boolean(json, TRUE), NULL);
}

static void ran(GObject *view, GAsyncResult *result, gpointer question) {
    GError *error = NULL;
    JSCValue *value = webkit_web_view_evaluate_javascript_finish(WEBKIT_WEB_VIEW(view), result, &error);
    if (value) {
        char *text = jsc_value_to_string(value);
        JSCValue *list = jsc_value_new_from_json(json, text);
        answer(question, jsc_value_object_get_property_at_index(list, 0), NULL);
        g_object_unref(list);
        g_free(text);
        g_object_unref(value);
    } else {
        answer(question, NULL, error->message);
        g_error_free(error);
    }
    g_object_unref(question);
}

static void hear(const char *line) {
    if (!json) json = jsc_context_new();
    JSCValue *question = jsc_value_new_from_json(json, line);
    char *what = text_of(question, "do");
    GtkWidget *window = NULL;
    if (!strcmp(what, "windows")) answer(question, windows(), NULL);
    else if (!strcmp(what, "menu")) answer(question, tray_menu() ? items_of(tray_menu()) : NULL, tray_menu() ? NULL : "there is no menu");
    else if (!strcmp(what, "choose")) choose(question);
    else if (!(window = window_of(question))) answer(question, NULL, "the window is gone");
    else if (!strcmp(what, "close")) {
        answer(question, jsc_value_new_boolean(json, TRUE), NULL);
        gtk_window_close(GTK_WINDOW(window));
    } else if (!strcmp(what, "leave")) {
        answer(question, jsc_value_new_boolean(json, TRUE), NULL);
        gtk_window_iconify(GTK_WINDOW(window));
    } else if (!strcmp(what, "back")) {
        answer(question, jsc_value_new_boolean(json, TRUE), NULL);
        gtk_window_deiconify(GTK_WINDOW(window));
        gtk_window_present(GTK_WINDOW(window));
    } else if (!g_object_get_data(G_OBJECT(find_in(window, WEBKIT_TYPE_WEB_VIEW)), "has-page")) {
        // See redirect-linux.c.
        answer(question, NULL, NULL);
    } else {
        char *script = text_of(question, "script");
        char *asked = g_strdup_printf("JSON.stringify([%s])", script);
        WebKitWebView *view = WEBKIT_WEB_VIEW(find_in(window, WEBKIT_TYPE_WEB_VIEW));
        webkit_web_view_evaluate_javascript(view, asked, -1, NULL, NULL, NULL, ran, g_object_ref(question));
        g_free(asked);
        g_free(script);
    }
    g_free(what);
    g_object_unref(question);
}

static gboolean on_line(GIOChannel *source, GIOCondition condition, gpointer data) {
    char *line = NULL;
    if (g_io_channel_read_line(source, &line, NULL, NULL, NULL) != G_IO_STATUS_NORMAL) return G_SOURCE_REMOVE;
    hear(line);
    g_free(line);
    return G_SOURCE_CONTINUE;
}

// The desktop's notification service, on the copy's own message bus.

static const char SERVICE[] =
    "<node><interface name='org.freedesktop.Notifications'>"
    "<method name='Notify'><arg type='s' direction='in'/><arg type='u' direction='in'/><arg type='s' direction='in'/>"
    "<arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='as' direction='in'/><arg type='a{sv}' direction='in'/>"
    "<arg type='i' direction='in'/><arg type='u' direction='out'/></method>"
    "<method name='GetCapabilities'><arg type='as' direction='out'/></method>"
    "<method name='GetServerInformation'><arg type='s' direction='out'/><arg type='s' direction='out'/>"
    "<arg type='s' direction='out'/><arg type='s' direction='out'/></method>"
    "<method name='CloseNotification'><arg type='u' direction='in'/></method>"
    "</interface></node>";

static char *quoted(const char *text) {
    // JSON's own rules differ only for characters no notification has.
    GString *out = g_string_new("\"");
    for (; *text; text++) {
        if (*text == '"' || *text == '\\') g_string_append_c(out, '\\');
        if (*text == '\n') g_string_append(out, "\\n");
        else g_string_append_c(out, *text);
    }
    return g_string_free(g_string_append_c(out, '"'), FALSE);
}

static void on_call(GDBusConnection *bus, const char *sender, const char *path, const char *interface, const char *method,
                    GVariant *given, GDBusMethodInvocation *call, gpointer data) {
    GVariant *back = NULL;
    if (!strcmp(method, "Notify")) {
        const char *title, *body;
        g_variant_get_child(given, 3, "&s", &title);
        g_variant_get_child(given, 4, "&s", &body);
        char *safe_title = quoted(title), *safe_body = quoted(body);
        char *line = g_strdup_printf("{\"notice\":{\"title\":%s,\"body\":%s}}", safe_title, safe_body);
        say(line);
        g_free(line);
        g_free(safe_title);
        g_free(safe_body);
        back = g_variant_new("(u)", 1);
    } else if (!strcmp(method, "GetCapabilities")) {
        back = g_variant_new_parsed("(['body', 'actions'],)");
    } else if (!strcmp(method, "GetServerInformation")) {
        back = g_variant_new("(ssss)", "Test user", "Lootnap", "1", "1.2");
    }
    g_dbus_method_invocation_return_value(call, back);
}

/// On a thread of its own: the app may wait for the answer on its main one.
static gpointer serve_notifications(gpointer data) {
    GMainContext *context = g_main_context_new();
    g_main_context_push_thread_default(context);
    GDBusConnection *bus = g_bus_get_sync(G_BUS_TYPE_SESSION, NULL, NULL);
    GDBusNodeInfo *node = g_dbus_node_info_new_for_xml(SERVICE, NULL);
    static const GDBusInterfaceVTable table = {on_call, NULL, NULL};
    if (bus) {
        g_dbus_connection_register_object(bus, "/org/freedesktop/Notifications", node->interfaces[0], &table, NULL, NULL, NULL);
        // The copy's processes take turns: the next one gets the name when this one ends.
        g_bus_own_name_on_connection(bus, "org.freedesktop.Notifications", G_BUS_NAME_OWNER_FLAGS_NONE, NULL, NULL, NULL, NULL);
    }
    g_main_loop_run(g_main_loop_new(context, FALSE));
    return NULL;
}

/// Questions wait until the first page is there: a process that is asked while WebKit still starts may never load one.
void listen_to_user(void) {
    static gboolean is_listening;
    if (is_listening || !channel) return;
    is_listening = TRUE;
    g_io_add_watch(channel, G_IO_IN | G_IO_HUP, on_line, NULL);
}

__attribute__((constructor(102))) static void meet_user(int count, char **arguments) {
    const char *port = getenv("FAKE_STORE_USER_PORT");
    if (!port || !strstr(program_invocation_short_name, "lootnap")) return;
    const char *command = count > 1 && strncmp(arguments[1], "--", 2) ? arguments[1] : "tray";
    // A web page there, which has no window to ask for (cases/page.mjs).
    if (!strcmp(command, "window") && getenv("LOOTNAP_CONTAINER")) return;
    int connection = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
    struct sockaddr_in address = {.sin_family = AF_INET, .sin_port = htons(atoi(port)), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    if (connect(connection, (struct sockaddr *)&address, sizeof address)) {
        fputs("redirect: the test user is not there\n", stderr);
        _exit(1);
    }
    channel = g_io_channel_unix_new(connection);
    char *hello = g_strdup_printf("{\"process\":\"%s\",\"pid\":%d}", command, getpid());
    say(hello);
    g_free(hello);
    // It has a menu and no page.
    if (!strcmp(command, "tray")) listen_to_user();
    g_thread_unref(g_thread_new("notifications", serve_notifications, NULL));
}
