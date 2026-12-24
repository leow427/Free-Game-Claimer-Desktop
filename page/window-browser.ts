// Stands in for `wxt/browser` in the main window: the part of the extension API upstream's popup uses.
import catalog from "@/public/_locales/en/messages.json";
import { withoutPendingRedemption } from "@/entrypoints/utils/pendingRedemptions.ts";
import { call } from "./host";
import { createI18n } from "./i18n";
import { withWindowTexts } from "./window-texts";
import { storage } from "./window-storage";

// From Rust, like the page's first values.
declare const __fgcdGiftBox: string;
declare const __fgcdStartsAtLogin: boolean;
declare const __fgcdClock: string | null;

const hourCycle = __fgcdClock ?? new Intl.DateTimeFormat(undefined, { hour: "numeric" }).resolvedOptions().hourCycle;

type Message = { action: string; data?: any };

// What FGCD grants is fixed, so these never fire.
const never = { addListener: () => undefined, removeListener: () => undefined };

// The messages the popup sends its background. No background runs while the window is open: Rust has the tray start a
// claim run where upstream would start one.
async function sendMessage({ action, data }: Message): Promise<unknown> {
    switch (action) {
        case "claim":
        case "retryEpicClaim":
            return call(action);
        case "claimListedGame":
            return call(action, { platform: data.platform, link: data.link });
        case "updateFrequency":
        case "updateActive": {
            // Upstream's own alarm rules, loaded only here: they come with all of background.ts.
            const schedule = "/schedule.js";
            await (await import(schedule)).initializeAlarms();
            return call(action);
        }
        case "pendingRedemption": {
            // Read afresh: a claim run may just have added a code, which must not be lost.
            const key = "local:pendingRedemptions";
            await storage.setItem(key, withoutPendingRedemption((await call("storageGet", { key })) ?? [], data.remove));
            return true;
        }
        // It would need a page of each store, so a webview per store each time the window opens. The sign-in window
        // and every claim run record the same.
        case "recheckLogins":
            return undefined;
        default:
            throw new Error(`FGCD does not know the popup's message ${action}`);
    }
}

export const browser = {
    action: { setBadgeText: ({ text }: { text: string }) => call("badge", { text }) },
    alarms: { get: async (name: string) => (await call("alarmGet", { name })) ?? undefined },
    // English, with the 12 or 24 hours of the user's system.
    i18n: { ...createI18n(withWindowTexts(catalog, __fgcdGiftBox, __fgcdStartsAtLogin)), getUILanguage: () => `en-u-hc-${hourCycle}` },
    // Upstream asks only for its own stores' sites and for notifications, which FGCD all has.
    permissions: { contains: async () => true, request: async () => true, onAdded: never, onRemoved: never },
    runtime: {
        // No web store's, so upstream never asks for a review there.
        id: "fgcd",
        getManifest: () => ({ version: import.meta.env.UPSTREAM_VERSION }),
        sendMessage,
    },
    tabs: { create: ({ url }: { url: string }) => call("open", { url }) },
};
