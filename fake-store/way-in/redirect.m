// Loaded into a test copy of Lootnap on macOS (DYLD_INSERT_LIBRARIES), so the app itself needs no switch for tests. In that
// one process each webview reaches the fake store on this computer instead of the internet and trusts its certificate.
// The pages keep the stores' real addresses. Nothing is installed and no setting of the system changes.

#import <Network/Network.h>
#import <WebKit/WebKit.h>
#import <objc/runtime.h>

static const char *port;

static void accept_certificate(id self, SEL command, WKWebView *view, NSURLAuthenticationChallenge *challenge,
                               void (^answer)(NSURLSessionAuthChallengeDisposition, NSURLCredential *)) {
    SecTrustRef trust = challenge.protectionSpace.serverTrust;
    answer(NSURLSessionAuthChallengeUseCredential, trust ? [NSURLCredential credentialForTrust:trust] : nil);
}

static id (*init_view)(id, SEL, CGRect, WKWebViewConfiguration *);
static id redirected_init(id self, SEL command, CGRect frame, WKWebViewConfiguration *configuration) {
    nw_proxy_config_t proxy = nw_proxy_config_create_http_connect(nw_endpoint_create_host("127.0.0.1", port), NULL);
    // Without the fake store there is no connection at all: never one to the real store.
    nw_proxy_config_set_failover_allowed(proxy, false);
    configuration.websiteDataStore.proxyConfigurations = @[proxy];
    return init_view(self, command, frame, configuration);
}

static void (*set_delegate)(id, SEL, id);
static void trusting_set_delegate(id self, SEL command, id delegate) {
    // WebKit looks for the method while it takes the delegate, so it has to be there before.
    class_addMethod([delegate class], @selector(webView:didReceiveAuthenticationChallenge:completionHandler:),
                    (IMP)accept_certificate, "v@:@@@?");
    set_delegate(self, command, delegate);
}

static IMP replace(SEL method, IMP with) {
    return method_setImplementation(class_getInstanceMethod(WKWebView.class, method), with);
}

__attribute__((constructor)) static void redirect(void) {
    port = getenv("FAKE_STORE_PORT");
    // The owner's sessions belong to the program named lootnap.
    if (!port || !getenv("LOOTNAP_DATA_DIR") || !strcmp(getprogname(), "lootnap")) {
        fputs("redirect: needs FAKE_STORE_PORT, LOOTNAP_DATA_DIR and a program not named lootnap\n", stderr);
        _exit(1);
    }
    init_view = (void *)replace(@selector(initWithFrame:configuration:), (IMP)redirected_init);
    set_delegate = (void *)replace(@selector(setNavigationDelegate:), (IMP)trusting_set_delegate);
    fputs("redirect: loaded\n", stderr);
}
