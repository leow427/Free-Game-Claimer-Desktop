// Upstream's texts that are not true of a desktop app, or that promise something on its author's behalf.
type Entry = { message: string; placeholders?: Record<string, { content: string }> };

const TEXTS: Record<string, string> = {
    accessRequestFailed: "FGCD could not use $SITE$.",
    claimedEmpty: "Games FGCD claims show up here.",
    claimedOlderNote: "Some games claimed earlier may be missing here.",
    frequencyBrowserStart: "When FGCD starts",
    healthActionHelp:
        "$STORE$ wants you to do something on a game's page first, such as confirm your age or pass a security check. Press \"Try again\" and do it in the window that opens; the claim then finishes by itself.",
    healthActionHelpListOnly:
        "$STORE$ wants you to do something on a game's page first, such as confirm your age or pass a security check. Press Claim on the game's card and do it in the window that opens; the claim then finishes by itself.",
    healthCaptchaHelp:
        "$STORE$ wants a captcha solved. Press \"Try again\" and solve it in the window that opens; the claim then finishes by itself.",
    healthChangedHelp:
        "$STORE$ answered in a way FGCD doesn't recognise, so the store has probably changed. FGCD needs an update: please report it.",
    healthEpicCaptcha: "Epic wants a captcha solved to finish a claim",
    healthEpicOrderUnchecked: "FGCD couldn't check the price in Epic's checkout, so no order was placed; it's retried tomorrow",
    healthNetworkHelp:
        "FGCD couldn't connect to $STORE$, even after retrying. This often clears up by itself. If it keeps happening, check that $STORE$ opens in your browser, and whether a VPN, DNS filter or ad blocker is blocking it.",
    healthNotFreeHelp:
        "$STORE$'s checkout showed a price for a game listed as free, so FGCD placed no order. It tries that game again later.",
    notificationsRequestFailed: "FGCD could not turn notifications on.",
    scheduleHourTooltip: "The day's check waits for this hour; if FGCD isn't running then, it runs when FGCD next starts that day.",
    sponsorCardButton: "Donate",
    sponsorPillTooltip: "Support FGCD's development",
    // Also shown during the look-up right after the install, which claims nothing.
    welcomeFirstClaimRunning: "FGCD is checking the stores…",
    welcomeText:
        "It claims free games with your own store accounts. Epic and Steam are already on; tick the box of any other store you use. Then choose Log in next to each one and sign in once, in the window that opens. Use your email and password, since Google sign-in does not work here yet, and tick Remember me, or the store may soon sign you out. FGCD never sees your password, and it keeps running in the menu bar after you close this window.",
    // Upstream's has the extension's version, which is not FGCD's.
    whatsNewTitle: "What's new",
};

export function withWindowTexts(catalog: Record<string, Entry>): Record<string, Entry> {
    const changed = Object.entries(TEXTS).map(([key, message]) => {
        if (!catalog[key]) throw new Error(`upstream has no text ${key} any more`);
        return [key, { ...catalog[key], message }];
    });
    return { ...catalog, ...Object.fromEntries(changed) };
}
