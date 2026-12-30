// As long as no run has been, upstream's "What's new" counts as seen, in the page only. The first run marks it so, since to a new user
// nothing is new. A module of its own, so that it runs before upstream's first render.
import type { Platforms } from "@/entrypoints/enums/platforms.ts";
import { LOGIN_STATE_KEYS } from "@/entrypoints/utils/loginState.ts";
import { PLATFORM_FLAG_KEYS, switchedOnStores } from "@/entrypoints/utils/platformToggles.ts";
import { WHATS_NEW_SEEN_KEY, WHATS_NEW_VERSION } from "@/entrypoints/utils/whatsNew.ts";
import { storage, storageChanged } from "./window-storage";

// From Rust, like the page's first values.
declare const __lootnapIsNew: boolean;

if (__lootnapIsNew) storageChanged({ [`local:${WHATS_NEW_SEEN_KEY}`]: WHATS_NEW_VERSION });

// The welcome card has its "Claim now" (page/window.css) once the user is signed in to a store that is on: before that it finds nothing and
// closes the card for good.
const watched = [...PLATFORM_FLAG_KEYS, ...Object.values(LOGIN_STATE_KEYS)];

async function noteSignIns(): Promise<void> {
    const values = Object.fromEntries((await storage.getItems(watched.map((key) => `local:${key}`))).map(({ key, value }) => [key.replace("local:", ""), value]));
    const isOn = switchedOnStores(values);
    const canClaim = (Object.keys(isOn) as Platforms[]).some((store) => isOn[store] && values[LOGIN_STATE_KEYS[store]] === true);
    document.documentElement.classList.toggle("can-claim", canClaim);
}

void noteSignIns();
for (const key of watched) storage.watch(`local:${key}`, () => void noteSignIns());
