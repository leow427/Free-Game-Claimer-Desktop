// Upstream's texts that are not true of a desktop app, or that promise something on its author's behalf.
type Entry = { message: string; placeholders?: Record<string, { content: string }> };

// `giftBox`: Lootnap's icon in the words of the user's system. null: this is the container's page, which has none, and a server starts
// Lootnap. `hasServer`: the window of a computer that is connected to one.
const welcome = (giftBox: string | null, startsAtLogin: boolean | null, hasServer: boolean): string[] => {
    const steps = (where: string, isClosed: string, start: string) => [
        `1. Choose Sign in next to your stores ${where}, and tick "Remember me" if it's there. This app, Lootnap, never sees your password.`,
        `2. That's all. Lootnap claims free games by itself, also with this ${isClosed} closed. ${start}`,
    ];
    const server = "It runs whenever your server does.";
    if (giftBox === null) return steps("on this page", "page", server);
    const start = hasServer ? server : startsAtLogin ? "It starts when you log in, which you can turn off below." : "Turn on Start at login below, or it stops when your computer restarts.";
    return [...steps("below", "window", start), `To open it again, click ${giftBox}.`];
};

const fabCheck = (giftBox: string | null, button: string): string => {
    const open = giftBox === null ? "Press Open next to Fab on this page" : `Click ${giftBox} and choose Open store, then Fab`;
    return `Fab checks some browsers before it answers. ${open}. Let the check finish in the window that opens, then press "${button}".`;
};

const fabTerms = (button: string): string =>
    `Fab wants you to accept its license agreement first. Press "Open fab.com", add one free asset to your library in the window that opens, accept the agreement Fab shows, then press ${button}.`;

const texts = (giftBox: string | null, startsAtLogin: boolean | null, hasServer: boolean): Record<string, string> => ({
    accessRequestFailed: "Lootnap could not use $SITE$.",
    autoCheckSwitch: "Check automatically",
    autoClaimSwitch: "Claim automatically",
    claimNowButtonBusy: "Checking…",
    claimedEmpty: "Games claimed for you show up here.",
    claimedOlderNote: "Some games claimed earlier may be missing here.",
    frequencyBrowserStart: "When Lootnap starts",
    gamesEmpty: "Nothing here right now. Free games show up after a check.",
    // Most runs only look and claim nothing. Once one claims, "Claiming 1 of 5" takes its place.
    headerClaimingStatus: "Checking…",
    healthActionHelp:
        "$STORE$ wants you to do something on a game's page first, such as confirm your age or pass a security check. Press \"Try again\" and do it in the window that opens; the claim then finishes by itself.",
    healthActionHelpListOnly:
        "$STORE$ wants you to do something on a game's page first, such as confirm your age or pass a security check. Press Claim on the game's card and do it in the window that opens; the claim then finishes by itself.",
    healthCaptchaHelp:
        "$STORE$ wants a captcha solved. Press \"Try again\" and solve it in the window that opens; the claim then finishes by itself.",
    healthChangedHelp:
        "$STORE$ answered in a way Lootnap doesn't recognise, so the store has probably changed. Lootnap needs an update: please report it.",
    healthEpicCaptcha: "Epic wants a captcha solved to finish a claim",
    healthEpicOrderUnchecked: "Lootnap couldn't check the price in Epic's checkout, so no order was placed; it's retried tomorrow",
    healthFabActionHelp: fabCheck(giftBox, "Claim now"),
    healthFabActionHelpListOnly: fabCheck(giftBox, "Check now"),
    // The button opens Lootnap's own window, whose session the claims use.
    healthFabTermsHelp: fabTerms("\"Claim now\""),
    healthFabTermsHelpListOnly: fabTerms("Claim on the asset's card"),
    healthNetworkHelp:
        "Lootnap couldn't connect to $STORE$, even after retrying. This often clears up by itself. If it keeps happening, check that $STORE$ opens in your browser, and whether a VPN, DNS filter or ad blocker is blocking it.",
    // The page opens in the user's own browser.
    healthPrimeLinkHelp:
        "Amazon wants the game's store account linked first. Open the game's page, sign in with the Amazon account you use in Lootnap, and link the store account there. Then press \"Claim now\".",
    // Its detail says when, which is not always the next run.
    healthUnfinishedHelp: "A claim on $STORE$ stopped before the game was added. Lootnap tries again by itself. Press \"Try again\" to do it now.",
    healthNotFreeHelp:
        "$STORE$'s checkout showed a price for a game listed as free, so Lootnap placed no order. It tries that game again later.",
    listOnlySwitch: "Only list free games, don't claim them",
    // The gift box's menu says "Sign in" too.
    loginLogIn: "Sign in",
    loginLoggedIn: "Signed in",
    loginLoggedInTooltip: "Signed in when Lootnap last asked the store. It asks again when you open this window, and every few minutes while it's open.",
    loginSignedOutTooltip: "Not signed in when Lootnap last asked the store, so free games can't be claimed. Click to sign in.",
    loginUncheckedTooltip: "Not checked yet. Click to sign in. Already done? Lootnap sees it at its next check.",
    // Shown above the list, which may well have free games in it.
    newGamesNone: "no new games",
    nextCheckBrowserStart: "next when Lootnap starts",
    // The one way it fails (page/window-browser.ts).
    notificationsRequestFailed: "Your system doesn't let Lootnap show notifications. Allow them in its settings, then turn this on.",
    // As in the gift box's menu.
    pendingTitle: "Codes to redeem yourself",
    primeClaimOffersFor:
        "Needs Amazon Prime. For Epic's games, Amazon has to know your Epic account; Lootnap asks you to link it once. Claim offers for:",
    // The button in the footer.
    reportProblemFooter: "Report a bug",
    scheduleHourTooltip: "The day's check waits for this hour; if Lootnap isn't running then, it runs when Lootnap next starts that day.",
    signedOutNotice: "$STORE$: you're not signed in, so Lootnap can't claim its free games.",
    sponsorPillTooltip: "Support Lootnap's development",
    // The card has no Claim now of its own here (window.css).
    welcomeAutoClaimOff: "Claim automatically is off. Turn it on in Settings, or press Claim now there.",
    // Also shown during the look-up right after the install, which claims nothing.
    welcomeFirstClaimRunning: "Lootnap is checking the stores…",
    // window.css keeps the line breaks. Short, so that both stores' Sign in show under it without scrolling.
    welcomeText: welcome(giftBox, startsAtLogin, hasServer).join("\n"),
    welcomeTitle: "First, sign in to your stores",
    // Upstream's has the extension's version, which is not Lootnap's.
    whatsNewTitle: "What's new",
});

export function withWindowTexts(
    catalog: Record<string, Entry>, giftBox: string | null, startsAtLogin: boolean | null, hasServer: boolean,
): Record<string, Entry> {
    const changed = Object.entries(texts(giftBox, startsAtLogin, hasServer)).map(([key, message]) => {
        if (!catalog[key]) throw new Error(`upstream has no text ${key} any more`);
        return [key, { ...catalog[key], message }];
    });
    return { ...catalog, ...Object.fromEntries(changed) };
}
