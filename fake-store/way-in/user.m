// The test user's part in the app on macOS, loaded with redirect.m. user.mjs has what is said both ways. It looks at and
// uses the app's own windows, pages and menu, as a person would, and no other program's.

#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>
#import <arpa/inet.h>
#import <crt_externs.h>
#import <objc/runtime.h>
#import <pthread.h>
#import <spawn.h>
#import <sys/socket.h>

static FILE *in, *out;
/// In the order they were made.
static NSPointerArray *menus;

static void say(NSDictionary *what) {
    NSData *line = [NSJSONSerialization dataWithJSONObject:what options:0 error:nil];
    @synchronized(NSJSONSerialization.class) {
        if (!out) return;
        fwrite(line.bytes, 1, line.length, out);
        fputc('\n', out);
        fflush(out);
    }
}

static NSString *text(const char *bytes) {
    return bytes ? ([NSString stringWithUTF8String:bytes] ?: @"") : @"";
}

// A build outside an app bundle shows its notifications through osascript and opens web pages with `open`. The test user
// is told of both, and neither reaches the screen of whoever runs the test.
static const char *noted(const char *path, char *const argv[]) {
    int count = 0;
    while (argv[count]) count++;
    if (!strcmp(path, "/usr/bin/osascript") && count >= 6) say(@{@"notice": @{@"title": text(argv[4]), @"body": text(argv[5])}});
    else if (!strcmp(path, "/usr/bin/open")) say(@{@"opened": text(argv[count - 1])});
    else return path;
    return "/usr/bin/true";
}

/// Without the library for what is not a copy of Lootnap: a Mac that lets it into the system's own programs ends them, since
/// theirs is another kind of code, and Lootnap would take its notification for refused.
static char *const *environment_for(const char *program, char *const env[]) {
    if (strstr(program, "lootnap") || !env) return env;
    int count = 0, kept = 0;
    while (env[count]) count++;
    char **own = calloc(count + 1, sizeof *own);
    for (int at = 0; at < count; at++) {
        if (strncmp(env[at], "DYLD_", 5)) own[kept++] = env[at];
    }
    return own;
}

static int spawn_noted(pid_t *pid, const char *path, const posix_spawn_file_actions_t *actions, const posix_spawnattr_t *attributes,
                       char *const argv[], char *const env[]) {
    return posix_spawn(pid, noted(path, argv), actions, attributes, argv, environment_for(path, env));
}

static int spawnp_noted(pid_t *pid, const char *path, const posix_spawn_file_actions_t *actions, const posix_spawnattr_t *attributes,
                        char *const argv[], char *const env[]) {
    return posix_spawnp(pid, noted(path, argv), actions, attributes, argv, environment_for(path, env));
}

/// Lootnap tells what it was not asked for only while somebody uses the keyboard or the mouse, and the test user does.
static double idle_seconds(CGEventSourceStateID state, CGEventType type) {
    return 0;
}

__attribute__((used, section("__DATA,__interpose"))) static struct { const void *with, *what; } interposed[] = {
    {(const void *)spawn_noted, (const void *)posix_spawn},
    {(const void *)spawnp_noted, (const void *)posix_spawnp},
    {(const void *)idle_seconds, (const void *)CGEventSourceSecondsSinceLastEventType},
};

static WKWebView *page_in(NSView *view) {
    if ([view isKindOfClass:WKWebView.class]) return (WKWebView *)view;
    for (NSView *child in view.subviews) {
        WKWebView *found = page_in(child);
        if (found) return found;
    }
    return nil;
}

static NSArray *windows(void) {
    NSMutableArray *all = [NSMutableArray new];
    for (NSWindow *window in NSApp.windows) {
        if (!page_in(window.contentView)) continue;
        [all addObject:@{
            @"id": @(window.windowNumber),
            @"title": window.title ?: @"",
            @"isVisible": @(window.isVisible && !window.isMiniaturized && window.alphaValue > 0),
            @"isFocused": @(NSApp.isActive && window.isKeyWindow),
            @"isOnTop": @(window.level > NSNormalWindowLevel),
        }];
    }
    return all;
}

static void (*add_item)(id, SEL, NSMenuItem *);
static void noted_add_item(NSMenu *self, SEL command, NSMenuItem *item) {
    if (![menus.allObjects containsObject:self]) [menus addPointer:(__bridge void *)self];
    add_item(self, command, item);
}

/// The icon's: the newest that ends with its Quit. The app's own at the top of the screen says "Quit" and the app's name.
static NSMenu *tray_menu(void) {
    for (NSMenu *menu in menus.allObjects.reverseObjectEnumerator) {
        NSString *last = menu.itemArray.lastObject.title;
        if ([last isEqual:@"Quit"] || [last hasPrefix:@"Quit ("]) return menu;
    }
    return nil;
}

static NSArray *items(NSMenu *menu) {
    NSMutableArray *all = [NSMutableArray new];
    for (NSMenuItem *item in menu.itemArray) {
        if (item.isSeparatorItem) continue;
        [all addObject:@{
            @"label": item.title,
            @"isEnabled": @(item.isEnabled),
            @"isChecked": @(item.state == NSControlStateValueOn),
            @"items": item.submenu ? items(item.submenu) : @[],
        }];
    }
    return all;
}

static NSString *choose(NSArray<NSString *> *path) {
    NSMenu *menu = tray_menu();
    for (NSUInteger step = 0; step < path.count; step++) {
        NSInteger index = [menu indexOfItemWithTitle:path[step]];
        if (index < 0) return [@"not in the menu: " stringByAppendingString:path[step]];
        NSMenuItem *item = [menu itemAtIndex:index];
        if (!item.isEnabled) return [@"greyed out: " stringByAppendingString:path[step]];
        if (step + 1 == path.count) [menu performActionForItemAtIndex:index];
        menu = item.submenu;
    }
    return nil;
}

/// On the main thread.
static void answer(NSDictionary *question) {
    NSNumber *number = question[@"id"];
    void (^reply)(id, NSString *) = ^(id value, NSString *error) {
        say(error ? @{@"id": number, @"error": error} : @{@"id": number, @"value": value ?: NSNull.null});
    };
    NSString *what = question[@"do"];
    if ([what isEqual:@"windows"]) return reply(windows(), nil);
    if ([what isEqual:@"menu"]) return tray_menu() ? reply(items(tray_menu()), nil) : reply(nil, @"there is no menu");
    if ([what isEqual:@"choose"]) return reply(@YES, choose(question[@"path"]));
    NSWindow *window = [NSApp windowWithWindowNumber:[question[@"window"] integerValue]];
    if (!window) return reply(nil, @"the window is gone");
    if ([what isEqual:@"close"]) {
        reply(@YES, nil);
        return [window performClose:nil];
    }
    if ([what isEqual:@"leave"]) {
        reply(@YES, nil);
        return [window miniaturize:nil];
    }
    if ([what isEqual:@"back"]) {
        reply(@YES, nil);
        [window deminiaturize:nil];
        [NSApp activateIgnoringOtherApps:YES];
        return [window makeKeyAndOrderFront:nil];
    }
    NSString *script = [NSString stringWithFormat:@"JSON.stringify([%@])", question[@"script"]];
    [page_in(window.contentView) evaluateJavaScript:script completionHandler:^(NSString *json, NSError *error) {
        if (error) return reply(nil, error.userInfo[@"WKJavaScriptExceptionMessage"] ?: error.localizedDescription);
        reply([NSJSONSerialization JSONObjectWithData:[json dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil][0], nil);
    }];
}

static void *listen_to_user(void *unused) {
    char *line = NULL;
    size_t size = 0;
    ssize_t length;
    while ((length = getline(&line, &size, in)) > 0) {
        @autoreleasepool {
            NSData *data = [NSData dataWithBytes:line length:length];
            NSDictionary *question = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
            dispatch_async(dispatch_get_main_queue(), ^{ answer(question); });
        }
    }
    return NULL;
}

__attribute__((constructor)) static void meet_user(void) {
    const char *port = getenv("FAKE_STORE_USER_PORT");
    if (!port) return;
    int connection = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in address = {.sin_family = AF_INET, .sin_port = htons(atoi(port)), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    if (connect(connection, (struct sockaddr *)&address, sizeof address)) {
        fputs("redirect: the test user is not there\n", stderr);
        _exit(1);
    }
    // Not the app's children's to keep open.
    fcntl(connection, F_SETFD, FD_CLOEXEC);
    in = fdopen(connection, "r");
    out = fdopen(dup(connection), "w");
    fcntl(fileno(out), F_SETFD, FD_CLOEXEC);
    menus = [NSPointerArray weakObjectsPointerArray];
    add_item = (void *)method_setImplementation(class_getInstanceMethod(NSMenu.class, @selector(addItem:)), (IMP)noted_add_item);
    char **argv = *_NSGetArgv();
    NSString *command = argv[1] && strncmp(argv[1], "--", 2) ? text(argv[1]) : @"tray";
    say(@{@"process": command, @"pid": @(getpid())});
    pthread_t thread;
    pthread_create(&thread, NULL, listen_to_user, NULL);
}
