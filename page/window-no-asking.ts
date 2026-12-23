// FGCD never asks for a donation; the header's Donate button is enough. Upstream's card for it counts as answered, in
// the page only. A module of its own, so that it runs before upstream's first render.
import { SPONSOR_PROMPT_KEY } from "@/entrypoints/utils/sponsorPrompt.ts";
import { storageChanged } from "./window-storage";

storageChanged({ [`local:${SPONSOR_PROMPT_KEY}`]: "dismissed" });
