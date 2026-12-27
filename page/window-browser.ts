// Stands in for `wxt/browser` in the main window: the part of the extension API upstream's popup uses.
import catalog from "@/public/_locales/en/messages.json";
import { withoutPendingRedemption } from "@/entrypoints/utils/pendingRedemptions.ts";
import { call } from "./host";
import { createI18n } from "./i18n";
import { openLink } from "./window-links";
import { withWindowTexts } from "./window-texts";

// From Rust, like the page's first values.
declare const __lootnapGiftBox: string | null;
declare const __lootnapStartsAtLogin: boolean | null;
declare const __lootnapClock: string | null;

const hourCycle = __lootnapClock ?? new Intl.DateTimeFormat(undefined, { hour: "numeric" }).resolvedOptions().hourCycle;

type Message = { action: string; data?: any };

// Access to the stores' sites is fixed. For notifications the user may change the system's setting, and then comes back here.
const never = { addListener: () => undefined, removeListener: () => undefined };
const onReturn = {
    addListener: (listener: () => void) => window.addEventListener("focus", listener),
    removeListener: (listener: () => void) => window.removeEventListener("focus", listener),
};

type Permissions = { permissions?: string[] };
const isGranted = async ({ permissions }: Permissions): Promise<boolean> =>
    !permissions?.includes("notifications") || call("mayNotify");

// The system asks the user only once. Upstream says nothing after a plain no, but shows a text after a failure.
async function request(permissions: Permissions): Promise<boolean> {
    if (await isGranted(permissions)) return true;
    throw new Error("the user turned notifications off in the system's settings");
}

// Clicks on a card's Claim. Upstream's background never answers one that worked, and a message that failed frees the card's button.
// So the button stays as clicked until no run is going any more; a card that was claimed has none by then.
const claims: (() => void)[] = [];
// Called by Rust.
export const runEnded = (): void => claims.splice(0).forEach((free) => free());

// The messages the popup sends its background. None runs in this window: Rust has the tray start a claim run where upstream
// would start one. A claim run that is going on has a background of its own, which hears none of them.
async function sendMessage({ action, data }: Message): Promise<unknown> {
    switch (action) {
        case "claim":
        case "retryEpicClaim":
            return call(action);
        case "claimListedGame":
            return Promise.all([
                call(action, { platform: data.platform, link: data.link }),
                new Promise((_, free) => claims.push(() => free(new Error("the run is over")))),
            ]);
        case "updateFrequency":
        case "updateActive": {
            // Upstream's own alarm rules, loaded only here: they come with all of background.ts.
            const schedule = "/schedule.js";
            await (await import(schedule)).initializeAlarms();
            return call(action);
        }
        case "pendingRedemption": {
            // A claim run may add a code between the two calls. The second then changes nothing, and it starts anew.
            const key = "local:pendingRedemptions";
            for (;;) {
                const old = await call("storageGet", { key });
                if (await call("storageSwap", { key, old, new: withoutPendingRedemption(old ?? [], data.remove) })) return true;
            }
        }
        // It would need a page of each store, so a webview per store each time the window opens. The sign-in window
        // and every claim run record the sign-ins, and a claim run whether the account has Prime.
        case "recheckLogins":
            return undefined;
        default:
            throw new Error(`Lootnap does not know the popup's message ${action}`);
    }
}

export const browser = {
    action: { setBadgeText: ({ text }: { text: string }) => call("badge", { text }) },
    alarms: { get: async (name: string) => (await call("alarmGet", { name })) ?? undefined },
    // English, with the 12 or 24 hours of the user's system.
    i18n: { ...createI18n(withWindowTexts(catalog, __lootnapGiftBox, __lootnapStartsAtLogin)), getUILanguage: () => `en-u-hc-${hourCycle}` },
    // Upstream asks only for its own stores' sites, which Lootnap all has, and for notifications.
    permissions: { contains: isGranted, request, onAdded: onReturn, onRemoved: never },
    runtime: {
        // No web store's, so upstream never asks for a review there.
        id: "lootnap",
        getManifest: () => ({ version: import.meta.env.UPSTREAM_VERSION }),
        sendMessage,
    },
    tabs: { create: ({ url }: { url: string }) => openLink(url) },
};
