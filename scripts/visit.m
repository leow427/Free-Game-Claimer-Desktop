// Opens an address in WebKit, without a window, and ends once the page is there and what it stored is on the disk. WebKit
// keeps that under the identifier of the app this is in (scripts/try-update.mjs).
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

@interface Visit : NSObject <WKNavigationDelegate>
@end

@implementation Visit
- (void)webView:(WKWebView *)view didFinishNavigation:(WKNavigation *)navigation {
    // WebKit writes cookies some seconds after they came.
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 10 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{ exit(0); });
}
- (void)webView:(WKWebView *)view didFailProvisionalNavigation:(WKNavigation *)navigation withError:(NSError *)error {
    NSLog(@"%@", error);
    exit(1);
}
@end

int main(int count, char **words) {
    [NSApplication sharedApplication];
    WKWebView *view = [[WKWebView alloc] initWithFrame:NSMakeRect(0, 0, 400, 400)];
    Visit *visit = [Visit new];
    view.navigationDelegate = visit;
    [view loadRequest:[NSURLRequest requestWithURL:[NSURL URLWithString:@(words[1])]]];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC), dispatch_get_main_queue(), ^{ exit(1); });
    [NSApp run];
}
