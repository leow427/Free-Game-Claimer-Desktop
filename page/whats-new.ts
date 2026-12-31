// In place of upstream's whatsNew.ts, in the window and in the background: its "What's new" card has Lootnap's own news first. It shows once to
// everyone who updates. A new user starts with it seen.
import { setStorageItem } from "@/entrypoints/hooks/useStorage.ts";
import { t } from "@/entrypoints/utils/i18n.ts";
import * as upstream from "@/entrypoints/utils/whatsNew.ts";

// Changes with each release (docs/releasing.md). A few short lines on what its users notice.
const RELEASE = "0.4.3";
const NEWS = [
    'A captcha during a check? Press "Try again" in its warning, and you can solve it right away.',
    '"Could not check GOG" only shows when GOG really didn\'t answer.',
    'At Epic, use your email and password, and tick "Remember me" if you see it. A sign-in with Google ends after 8 hours.',
    "Epic no longer sends you one code after the other when you sign in with Google.",
    "On Linux, Lootnap's windows come up in front of the others, also after you minimized them.",
    "On Windows, a Lootnap window no longer freezes or stays white when Alt is pressed.",
];

// The page's first values, from Rust.
declare const __lootnapStorage: Record<string, unknown>;

export const { WHATS_NEW_SEEN_KEY } = upstream;
// With upstream's in it, so that news of theirs shows too, whichever comes first.
export const WHATS_NEW_VERSION = `${upstream.WHATS_NEW_VERSION}, Lootnap ${RELEASE}`;
export const WHATS_NEW_URL = `https://github.com/leow427/Lootnap/releases/tag/v${RELEASE}`;

export const shouldShowWhatsNew = (seen: unknown): boolean => seen !== WHATS_NEW_VERSION;
export const markWhatsNewSeen = (): Promise<void> => setStorageItem(WHATS_NEW_SEEN_KEY, WHATS_NEW_VERSION);
export const whatsNewTitle = (): string => t("whatsNewTitle", RELEASE);

export function whatsNewLines(): string[] {
    const [seen] = String(__lootnapStorage[`local:${WHATS_NEW_SEEN_KEY}`]).split(",");
    return seen === upstream.WHATS_NEW_VERSION ? NEWS : [...NEWS, ...upstream.whatsNewLines()];
}
