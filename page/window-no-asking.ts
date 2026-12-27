// Lootnap never asks for a donation; the header's Donate button is enough. Upstream's card for it counts as answered, in
// the page only. A module of its own, so that it runs before upstream's first render.
// The same for "What's new" as long as no run has been: the first one marks it as seen, since to a new user nothing is new.
import { SPONSOR_PROMPT_KEY } from "@/entrypoints/utils/sponsorPrompt.ts";
import { WHATS_NEW_SEEN_KEY, WHATS_NEW_VERSION } from "@/entrypoints/utils/whatsNew.ts";
import { storageChanged } from "./window-storage";

// From Rust, like the page's first values.
declare const __lootnapIsNew: boolean;

if (__lootnapIsNew) storageChanged({ [`local:${WHATS_NEW_SEEN_KEY}`]: WHATS_NEW_VERSION });
storageChanged({ [`local:${SPONSOR_PROMPT_KEY}`]: "dismissed" });
