// As long as no run has been, upstream's "What's new" counts as seen, in the page only. The first run marks it so, since to a new user
// nothing is new. A module of its own, so that it runs before upstream's first render.
import { WHATS_NEW_SEEN_KEY, WHATS_NEW_VERSION } from "@/entrypoints/utils/whatsNew.ts";
import { storageChanged } from "./window-storage";

// From Rust, like the page's first values.
declare const __lootnapIsNew: boolean;

if (__lootnapIsNew) storageChanged({ [`local:${WHATS_NEW_SEEN_KEY}`]: WHATS_NEW_VERSION });
